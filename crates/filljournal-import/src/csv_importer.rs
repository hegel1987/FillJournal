use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use csv::{ByteRecord, ReaderBuilder};
use filljournal_calc::{
    calculate_positions_and_trades, parse_fill_cost, parse_fill_price, parse_fill_quantity,
    ContractSpec, Decimal, Fill, Side, UtcTimestamp,
};

use crate::datetime::{
    common_timezone_candidates, parse_option_timezones, resolve_timestamp, TimestampOutcome,
    TimestampResolverContext,
};
use crate::decimal::{
    canonical_decimal_string, normalized_decimal_identity_string, parse_localized_decimal,
    split_completed_trade_cost, DecimalFieldKind,
};
use crate::error::ImportError;
use crate::mapping::{
    validate_mapping_identifier, ColumnRef, CompletedTradeColumns, CompletedTradeCostAllocation,
    CsvFormatConfig, CsvMappingProfile, DirectionValuesConfig, ExecutionColumns, RowMappingSpec,
    SideValuesConfig,
};
use crate::preview::{
    AccountPreviewSummary, CsvInspectOptions, CsvInspectResult, CsvSampleRow, DuplicateStatus,
    ExecutionOrigin, ImportPreviewOptions, ImportPreviewResult, ImportPreviewSummary,
    ImportQuestion, PreviewExecution, PreviewRow, PreviewRowStatus, PreviewSimulation, RowIssue,
    DEFAULT_INSPECT_SAMPLE_ROWS, MAX_INSPECT_SAMPLE_ROWS,
};
use crate::{
    ImportInput, Importer, JournalLookup, DEFAULT_MAX_CSV_BYTES, MAX_CONFIGURABLE_CSV_BYTES,
    MAX_SAFE_SEQUENCE,
};

/// General CSV importer implementing [`Importer`] using declarative JSON
/// [`CsvMappingProfile`] definitions.
#[derive(Debug, Default, Clone, Copy)]
pub struct CsvImporter;

impl CsvImporter {
    pub const ID: &'static str = "csv";
    pub const DISPLAY_NAME: &'static str = "General CSV Importer";

    pub const fn new() -> Self {
        Self
    }
}

impl Importer for CsvImporter {
    type Config = CsvMappingProfile;

    fn importer_id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> &'static str {
        Self::DISPLAY_NAME
    }

    fn preview(
        &self,
        input: ImportInput<'_>,
        config: &Self::Config,
        options: &ImportPreviewOptions,
        lookup: &dyn JournalLookup,
    ) -> Result<ImportPreviewResult, ImportError> {
        config.validate()?;
        let max_file_bytes = resolve_size_limit(options.max_file_bytes)?;

        if let Some(acc) = options.default_account_id.as_deref() {
            if !acc.is_empty() {
                validate_mapping_identifier("defaultAccountId", acc).map_err(|err| {
                    ImportError::InvalidOption {
                        field: "defaultAccountId",
                        detail: err.to_string(),
                    }
                })?;
            }
        }
        if let Some(contract) = options.default_contract.as_deref() {
            if !contract.is_empty() {
                validate_mapping_identifier("defaultContract", contract).map_err(|err| {
                    ImportError::InvalidOption {
                        field: "defaultContract",
                        detail: err.to_string(),
                    }
                })?;
            }
        }

        let (timezone_override, abbreviation_resolutions) = parse_option_timezones(
            options.timezone_override.as_deref(),
            &options.abbreviation_resolutions,
        )?;
        validate_dst_resolution_options(&options.dst_resolutions)?;

        let (source_label, raw_bytes, file_size_bytes) = read_bounded_input(input, max_file_bytes)?;
        if file_size_bytes == 0 {
            return Err(ImportError::EmptyInput);
        }
        let source_sha256 = sha256_hex(&raw_bytes);
        let database_state_fingerprint = lookup.database_state_fingerprint()?;

        // Strip UTF-8 BOM if present so first column headers match cleanly.
        let payload = raw_bytes
            .strip_prefix(&[0xEF, 0xBB, 0xBF])
            .unwrap_or(&raw_bytes);
        let line_index = LineIndex::new(payload);

        let delim_byte = config.csv.delimiter_byte()?;
        let quote_byte = config.csv.quote_byte()?;

        let mut reader = ReaderBuilder::new()
            .delimiter(delim_byte)
            .quote(quote_byte)
            .has_headers(false)
            .flexible(true)
            .from_reader(payload);

        let mut byte_record = ByteRecord::new();
        let mut skipped = 0usize;
        while skipped < config.csv.skip_rows {
            match reader.read_byte_record(&mut byte_record) {
                Ok(true) => skipped += 1,
                Ok(false) => break,
                Err(err) => {
                    return Err(ImportError::CsvHeaderError {
                        detail: format!(
                            "failed while skipping preamble row {}: {err}",
                            skipped + 1
                        ),
                    });
                }
            }
        }

        let mut headers: Vec<String> = Vec::new();

        if config.csv.has_header {
            loop {
                match reader.read_byte_record(&mut byte_record) {
                    Ok(true) => {
                        let line_number = line_index.record_line_number(byte_record.position());
                        let raw_slice = line_index
                            .raw_record_slice(byte_record.position(), reader.position().byte());
                        let fields = decode_utf8_record(&byte_record, config.csv.trim_fields)
                            .map_err(|detail| ImportError::CsvHeaderError {
                                detail: format!("line {line_number}: {detail}"),
                            })?;
                        if should_skip_record(&fields, config) {
                            continue;
                        }
                        validate_rfc4180_record_quoting(raw_slice, delim_byte, quote_byte)
                            .map_err(|detail| ImportError::CsvHeaderError {
                                detail: format!("line {line_number}: {detail}"),
                            })?;
                        headers = fields;
                        break;
                    }
                    Ok(false) => {
                        return Err(ImportError::CsvHeaderError {
                            detail: "CSV file ended before header row was found".to_string(),
                        });
                    }
                    Err(err) => {
                        let line = line_index.record_line_number(err.position());
                        return Err(ImportError::CsvHeaderError {
                            detail: format!("malformed CSV header on line {line}: {err}"),
                        });
                    }
                }
            }
        }

        let default_account = options
            .default_account_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(config.defaults.account_id.as_deref());
        let default_contract = options
            .default_contract
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(config.defaults.contract.as_deref());

        let mut warnings: Vec<String> = Vec::new();
        let resolved_plan = resolve_column_plan(
            config,
            &headers,
            default_account.is_some(),
            default_contract.is_some(),
            &mut warnings,
        )?;

        let ts_ctx = TimestampResolverContext {
            config: &config.timestamp,
            timezone_override,
            abbreviation_resolutions: &abbreviation_resolutions,
            dst_resolutions: &options.dst_resolutions,
            default_dst_fold_choice: options.default_dst_fold_choice,
        };

        let mut rows: Vec<PreviewRow> = Vec::new();
        let mut candidate_fills: Vec<PreviewExecution> = Vec::new();
        let mut seen_in_file: BTreeMap<(String, String, String), u64> = BTreeMap::new();
        let mut account_stats: BTreeMap<String, AccountAccumulator> = BTreeMap::new();
        let mut valid_contracts: BTreeSet<String> = BTreeSet::new();

        let mut missing_tz_lines: Vec<u64> = Vec::new();
        let mut missing_tz_samples: Vec<String> = Vec::new();
        let mut abbrev_questions: BTreeMap<String, AbbrevAccumulator> = BTreeMap::new();
        let mut dst_questions: Vec<ImportQuestion> = Vec::new();

        let mut state = ProcessingState {
            config,
            expected_column_count: config.csv.has_header.then_some(headers.len()),
            default_account,
            default_contract,
            ts_ctx: &ts_ctx,
            lookup,
            seen_in_file: &mut seen_in_file,
            account_stats: &mut account_stats,
            valid_contracts: &mut valid_contracts,
            missing_tz_lines: &mut missing_tz_lines,
            missing_tz_samples: &mut missing_tz_samples,
            abbrev_questions: &mut abbrev_questions,
            dst_questions: &mut dst_questions,
            candidate_fills: &mut candidate_fills,
        };

        loop {
            match reader.read_byte_record(&mut byte_record) {
                Ok(true) => {
                    let line_number = line_index.record_line_number(byte_record.position());
                    let raw_slice = line_index
                        .raw_record_slice(byte_record.position(), reader.position().byte());
                    if let Err(detail) =
                        validate_rfc4180_record_quoting(raw_slice, delim_byte, quote_byte)
                    {
                        rows.push(PreviewRow {
                            line_number,
                            status: PreviewRowStatus::Invalid,
                            executions: Vec::new(),
                            issues: vec![RowIssue {
                                line_number,
                                field: "row".to_string(),
                                raw_value: None,
                                message: detail,
                            }],
                            question_ids: Vec::new(),
                        });
                        continue;
                    }
                    match decode_utf8_record(&byte_record, config.csv.trim_fields) {
                        Ok(fields) => {
                            if should_skip_record(&fields, config) {
                                continue;
                            }
                            let row =
                                process_data_row(line_number, &fields, &resolved_plan, &mut state)?;
                            rows.push(row);
                        }
                        Err(detail) => {
                            rows.push(PreviewRow {
                                line_number,
                                status: PreviewRowStatus::Invalid,
                                executions: Vec::new(),
                                issues: vec![RowIssue {
                                    line_number,
                                    field: "row".to_string(),
                                    raw_value: None,
                                    message: detail,
                                }],
                                question_ids: Vec::new(),
                            });
                        }
                    }
                }
                Ok(false) => break,
                Err(err) => {
                    let line_number = line_index.record_line_number(err.position());
                    rows.push(PreviewRow {
                        line_number,
                        status: PreviewRowStatus::Invalid,
                        executions: Vec::new(),
                        issues: vec![RowIssue {
                            line_number,
                            field: "row".to_string(),
                            raw_value: None,
                            message: format!("CSV syntax error: {err}"),
                        }],
                        question_ids: Vec::new(),
                    });
                    // Stop after a low-level CSV reader error to avoid infinite loops.
                    break;
                }
            }
        }

        // Assemble deterministic question list:
        // 1. Missing timezone (grouped once for all affected lines)
        // 2. Ambiguous timezone abbreviations (grouped once per abbreviation)
        // 3. Per-row DST fall-back fold & spring-forward gap questions (in line order)
        let mut questions: Vec<ImportQuestion> = Vec::new();
        if !missing_tz_lines.is_empty() {
            missing_tz_lines.sort_unstable();
            missing_tz_lines.dedup();
            questions.push(ImportQuestion::MissingTimezone {
                question_id: "timezone:missing".to_string(),
                affected_line_numbers: missing_tz_lines,
                sample_values: missing_tz_samples,
                prompt: "CSV contains naive timestamps without a timezone offset. Choose the IANA timezone (e.g. 'UTC', 'America/New_York', 'Europe/Helsinki') or fixed offset (e.g. '+02:00') for these timestamps.".to_string(),
                suggested_timezones: common_timezone_candidates(),
            });
        }
        for (abbr, mut acc) in abbrev_questions {
            acc.affected_lines.sort_unstable();
            acc.affected_lines.dedup();
            questions.push(ImportQuestion::AmbiguousTimezoneAbbreviation {
                question_id: format!("timezone:abbr:{abbr}"),
                abbreviation: abbr.clone(),
                affected_line_numbers: acc.affected_lines,
                sample_values: acc.sample_values,
                prompt: format!(
                    "Timezone abbreviation '{abbr}' is ambiguous or unrecognized. Select or enter the intended IANA timezone or fixed UTC offset."
                ),
                candidates: acc.candidates,
            });
        }
        questions.extend(dst_questions);

        // Compute per-account summaries and missing account/instrument checks read-only.
        let mut account_summaries = Vec::with_capacity(account_stats.len());
        let mut missing_accounts = Vec::new();
        for (account_id, acc) in &account_stats {
            let exists_in_database = lookup.account_exists(account_id)?;
            if !exists_in_database {
                missing_accounts.push(account_id.clone());
            }
            account_summaries.push(AccountPreviewSummary {
                account_id: account_id.clone(),
                exists_in_database,
                new_executions: acc.new_executions,
                duplicate_in_database_executions: acc.duplicate_in_database_executions,
                duplicate_in_file_executions: acc.duplicate_in_file_executions,
                contracts: acc.contracts.iter().cloned().collect(),
            });
        }

        let mut contract_specs_map: BTreeMap<String, ContractSpec> = BTreeMap::new();
        let mut missing_instruments = Vec::new();
        for symbol in &valid_contracts {
            match lookup.contract_spec(symbol)? {
                Some(spec) => {
                    contract_specs_map.insert(symbol.clone(), spec);
                }
                None => {
                    missing_instruments.push(symbol.clone());
                }
            }
        }

        let mut new_rows = 0usize;
        let mut duplicate_rows = 0usize;
        let mut partial_duplicate_rows = 0usize;
        let mut invalid_rows = 0usize;
        let mut needs_user_input_rows = 0usize;
        let mut total_generated_executions = 0usize;
        let mut new_executions = 0usize;
        let mut duplicate_in_database_executions = 0usize;
        let mut duplicate_in_file_executions = 0usize;

        for row in &rows {
            match row.status {
                PreviewRowStatus::New => new_rows += 1,
                PreviewRowStatus::Duplicate => duplicate_rows += 1,
                PreviewRowStatus::PartialDuplicate => partial_duplicate_rows += 1,
                PreviewRowStatus::Invalid => invalid_rows += 1,
                PreviewRowStatus::NeedsUserInput => needs_user_input_rows += 1,
            }
            total_generated_executions += row.executions.len();
            for exec in &row.executions {
                match exec.duplicate_status {
                    DuplicateStatus::New => new_executions += 1,
                    DuplicateStatus::ExistingInDatabase => duplicate_in_database_executions += 1,
                    DuplicateStatus::DuplicateInFile { .. } => duplicate_in_file_executions += 1,
                }
            }
        }

        let simulation = if !options.include_calc_simulation {
            PreviewSimulation::Skipped {
                reason: "calculation simulation disabled by preview option".to_string(),
                missing_instruments: missing_instruments.clone(),
            }
        } else if candidate_fills.is_empty() {
            PreviewSimulation::Skipped {
                reason: "no new candidate executions to simulate".to_string(),
                missing_instruments: missing_instruments.clone(),
            }
        } else {
            run_readonly_calc_simulation(
                &candidate_fills,
                &mut contract_specs_map,
                &missing_instruments,
                lookup,
            )?
        };

        let pending_question_count = questions.len();
        let ready_to_import = pending_question_count == 0
            && invalid_rows == 0
            && new_executions > 0
            && missing_accounts.is_empty()
            && missing_instruments.is_empty()
            && !matches!(simulation, PreviewSimulation::Failed { .. });

        let summary = ImportPreviewSummary {
            total_data_rows: rows.len(),
            new_rows,
            duplicate_rows,
            partial_duplicate_rows,
            invalid_rows,
            needs_user_input_rows,
            total_generated_executions,
            new_executions,
            duplicate_in_database_executions,
            duplicate_in_file_executions,
            pending_question_count,
            missing_accounts,
            missing_instruments,
        };

        let decision_fingerprint = compute_preview_decision_fingerprint(
            self.importer_id(),
            config,
            &source_label,
            &source_sha256,
            database_state_fingerprint.as_deref(),
            &summary,
            &account_summaries,
            &questions,
            &rows,
            &candidate_fills,
        )?;

        Ok(ImportPreviewResult {
            importer_id: self.importer_id().to_string(),
            mapping_id: config.mapping_id.clone(),
            mapping_name: config.name.clone(),
            row_mode: config.row_mode(),
            source_label,
            source_sha256,
            database_state_fingerprint,
            decision_fingerprint,
            file_size_bytes,
            max_file_bytes,
            headers,
            warnings,
            ready_to_import,
            summary,
            account_summaries,
            questions,
            rows,
            candidate_fills,
            simulation,
        })
    }
}

fn run_readonly_calc_simulation(
    candidate_fills: &[PreviewExecution],
    contract_specs_map: &mut BTreeMap<String, ContractSpec>,
    initial_missing_instruments: &[String],
    lookup: &dyn JournalLookup,
) -> Result<PreviewSimulation, ImportError> {
    let mut affected_accounts: BTreeSet<String> = BTreeSet::new();
    for fill in candidate_fills {
        affected_accounts.insert(fill.account_id.clone());
    }

    let mut combined_fills: Vec<Fill> = Vec::new();
    let mut existing_fill_count = 0usize;
    let mut missing_set: BTreeSet<String> = initial_missing_instruments.iter().cloned().collect();

    for account_id in &affected_accounts {
        let existing = lookup.existing_fills_for_account(account_id)?;
        existing_fill_count += existing.len();
        for fill in &existing {
            if !contract_specs_map.contains_key(&fill.contract) {
                match lookup.contract_spec(&fill.contract)? {
                    Some(spec) => {
                        contract_specs_map.insert(fill.contract.clone(), spec);
                    }
                    None => {
                        missing_set.insert(fill.contract.clone());
                    }
                }
            }
        }
        combined_fills.extend(existing);
    }

    if !missing_set.is_empty() {
        return Ok(PreviewSimulation::Skipped {
            reason: "some referenced contracts are not yet registered in instruments".to_string(),
            missing_instruments: missing_set.into_iter().collect(),
        });
    }

    for preview_exec in candidate_fills {
        let calc_fill = preview_execution_to_calc_fill(preview_exec).map_err(|detail| {
            ImportError::LookupError {
                detail: format!("failed to prepare preview fill for calculation: {detail}"),
            }
        })?;
        combined_fills.push(calc_fill);
    }

    let specs: Vec<ContractSpec> = contract_specs_map.values().cloned().collect();
    match calculate_positions_and_trades(&combined_fills, &specs) {
        Ok(output) => Ok(PreviewSimulation::Calculated {
            affected_accounts: affected_accounts.into_iter().collect(),
            existing_fill_count,
            new_fill_count: candidate_fills.len(),
            output: Box::new(output),
        }),
        Err(err) => Ok(PreviewSimulation::Failed {
            error: err.to_string(),
        }),
    }
}

fn preview_execution_to_calc_fill(exec: &PreviewExecution) -> Result<Fill, String> {
    let timestamp_utc =
        UtcTimestamp::parse_rfc3339_utc(&exec.timestamp_utc).map_err(|e| e.to_string())?;
    let quantity = parse_fill_quantity(&exec.quantity).map_err(|e| e.to_string())?;
    let price = parse_fill_price(&exec.price).map_err(|e| e.to_string())?;
    let commission = match &exec.commission {
        None => None,
        Some(raw) => Some(parse_fill_cost(raw).map_err(|e| e.to_string())?),
    };
    let fee = match &exec.fee {
        None => None,
        Some(raw) => Some(parse_fill_cost(raw).map_err(|e| e.to_string())?),
    };
    Ok(Fill {
        fill_id: exec.fill_id.clone(),
        order_id: exec.order_id.clone(),
        sequence: exec.sequence,
        timestamp_utc,
        account_id: exec.account_id.clone(),
        contract: exec.contract.clone(),
        side: exec.side,
        quantity,
        price,
        commission,
        fee,
    })
}

fn resolve_size_limit(override_limit: Option<u64>) -> Result<u64, ImportError> {
    let limit = override_limit.unwrap_or(DEFAULT_MAX_CSV_BYTES);
    if limit == 0 || limit > MAX_CONFIGURABLE_CSV_BYTES {
        return Err(ImportError::InvalidSizeLimit {
            detail: format!(
                "maxFileBytes ({limit}) must be between 1 and {MAX_CONFIGURABLE_CSV_BYTES} bytes"
            ),
        });
    }
    Ok(limit)
}

fn validate_dst_resolution_options(
    resolutions: &BTreeMap<String, crate::datetime::DstResolutionChoice>,
) -> Result<(), ImportError> {
    use crate::datetime::DstResolutionChoice;

    for (question_id, choice) in resolutions {
        if question_id.starts_with("dst-fold:")
            && matches!(
                choice,
                DstResolutionChoice::PreTransitionOffset
                    | DstResolutionChoice::PostTransitionOffset
            )
        {
            return Err(ImportError::InvalidOption {
                field: "dstResolutions",
                detail: format!(
                    "question '{question_id}' is a DST fall-back fold and requires 'earlier', 'later', or 'rejectRow'"
                ),
            });
        } else if question_id.starts_with("dst-gap:")
            && matches!(
                choice,
                DstResolutionChoice::Earlier | DstResolutionChoice::Later
            )
        {
            return Err(ImportError::InvalidOption {
                field: "dstResolutions",
                detail: format!(
                    "question '{question_id}' is a DST spring-forward gap and requires 'preTransitionOffset', 'postTransitionOffset', or 'rejectRow'"
                ),
            });
        }
    }
    Ok(())
}

fn read_bounded_input(
    input: ImportInput<'_>,
    max_file_bytes: u64,
) -> Result<(String, Vec<u8>, u64), ImportError> {
    match input {
        ImportInput::Bytes { label, bytes } => {
            let actual_bytes = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
            if actual_bytes > max_file_bytes {
                return Err(ImportError::FileTooLarge {
                    actual_bytes,
                    max_bytes: max_file_bytes,
                });
            }
            Ok((label.to_string(), bytes.to_vec(), actual_bytes))
        }
        ImportInput::FilePath(path) => read_bounded_file(path, max_file_bytes),
    }
}

fn read_bounded_file(
    path: &Path,
    max_file_bytes: u64,
) -> Result<(String, Vec<u8>, u64), ImportError> {
    let meta = std::fs::metadata(path)?;
    if meta.is_dir() {
        return Err(ImportError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "CSV path points to a directory",
        )));
    }
    if meta.len() > max_file_bytes {
        return Err(ImportError::FileTooLarge {
            actual_bytes: meta.len(),
            max_bytes: max_file_bytes,
        });
    }

    // Read at most `max_file_bytes + 1` bytes even if the file grows after metadata().
    let file = File::open(path)?;
    let read_cap = max_file_bytes.saturating_add(1);
    let mut buffer = Vec::with_capacity(usize::try_from(meta.len().min(65_536)).unwrap_or(65_536));
    file.take(read_cap).read_to_end(&mut buffer)?;

    let actual_bytes = u64::try_from(buffer.len()).unwrap_or(u64::MAX);
    if actual_bytes > max_file_bytes {
        return Err(ImportError::FileTooLarge {
            actual_bytes,
            max_bytes: max_file_bytes,
        });
    }

    let label = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| path.display().to_string());
    Ok((label, buffer, actual_bytes))
}

/// Byte-offset index mapping any record start offset in a CSV buffer to its
/// exact 1-based physical line number across LF (`\n`), CRLF (`\r\n`), bare
/// CR (`\r`), blank lines, and multiline quoted records.
struct LineIndex<'a> {
    payload: &'a [u8],
    line_starts: Vec<usize>,
}

impl<'a> LineIndex<'a> {
    fn new(payload: &'a [u8]) -> Self {
        let mut line_starts = vec![0usize];
        let mut i = 0usize;
        while i < payload.len() {
            match payload[i] {
                b'\r' => {
                    if i + 1 < payload.len() && payload[i + 1] == b'\n' {
                        i += 2;
                    } else {
                        i += 1;
                    }
                    line_starts.push(i);
                }
                b'\n' => {
                    i += 1;
                    line_starts.push(i);
                }
                _ => {
                    i += 1;
                }
            }
        }
        Self {
            payload,
            line_starts,
        }
    }

    fn record_start_byte(&self, position: Option<&csv::Position>) -> usize {
        let Some(pos) = position else {
            return 0;
        };
        let mut offset = usize::try_from(pos.byte()).unwrap_or(self.payload.len());
        if offset > self.payload.len() {
            offset = self.payload.len();
        }
        // Advance past any deferred `\n` from a previous `\r\n` terminator and
        // any blank lines that `csv_core` skipped while scanning to this record.
        while offset < self.payload.len()
            && (self.payload[offset] == b'\r' || self.payload[offset] == b'\n')
        {
            offset += 1;
        }
        offset
    }

    fn record_line_number(&self, position: Option<&csv::Position>) -> u64 {
        if position.is_none() {
            return 1;
        }
        let offset = self.record_start_byte(position);
        let line_idx = self.line_starts.partition_point(|&start| start <= offset);
        u64::try_from(line_idx.max(1)).unwrap_or(u64::MAX)
    }

    fn raw_record_slice(&self, start_position: Option<&csv::Position>, end_byte: u64) -> &'a [u8] {
        let start = self.record_start_byte(start_position);
        let end = usize::try_from(end_byte)
            .unwrap_or(self.payload.len())
            .min(self.payload.len());
        if start <= end {
            &self.payload[start..end]
        } else {
            &[]
        }
    }
}

/// Strictly validates RFC 4180 quoting on a single raw CSV record slice so
/// unterminated quoted fields (which `csv_core` otherwise accepts at EOF) and
/// stray quotes inside or after fields are reported as invalid rows with their
/// exact physical line number.
fn validate_rfc4180_record_quoting(
    raw: &[u8],
    delim_byte: u8,
    quote_byte: u8,
) -> Result<(), String> {
    let mut i = 0usize;
    let mut in_quote = false;
    let mut at_field_start = true;

    while i < raw.len() {
        let b = raw[i];
        if in_quote {
            if b == quote_byte {
                if i + 1 < raw.len() && raw[i + 1] == quote_byte {
                    // Escaped doubled quote inside quoted field.
                    i += 2;
                    continue;
                }
                in_quote = false;
                i += 1;
                if i < raw.len() {
                    let next = raw[i];
                    if next != delim_byte && next != b'\r' && next != b'\n' {
                        let shown = if next.is_ascii_graphic() {
                            format!("'{}'", char::from(next))
                        } else {
                            format!("byte 0x{next:02X}")
                        };
                        return Err(format!(
                            "malformed quoted field: unexpected {shown} after closing quote"
                        ));
                    }
                }
                continue;
            }
            i += 1;
        } else {
            if at_field_start && b == quote_byte {
                in_quote = true;
                at_field_start = false;
                i += 1;
                continue;
            }
            if b == delim_byte {
                at_field_start = true;
                i += 1;
                continue;
            }
            if b == b'\r' || b == b'\n' {
                break;
            }
            if b == quote_byte {
                return Err(
                    "malformed unquoted field: unexpected quote character inside unquoted value"
                        .to_string(),
                );
            }
            at_field_start = false;
            i += 1;
        }
    }

    if in_quote {
        return Err("unterminated quoted field".to_string());
    }
    Ok(())
}

fn decode_utf8_record(record: &ByteRecord, trim_fields: bool) -> Result<Vec<String>, String> {
    let mut out = Vec::with_capacity(record.len());
    for (idx, field) in record.iter().enumerate() {
        let text = std::str::from_utf8(field)
            .map_err(|err| format!("column {} contains invalid UTF-8: {err}", idx + 1))?;
        if trim_fields {
            out.push(text.trim().to_string());
        } else {
            out.push(text.to_string());
        }
    }
    Ok(out)
}

/// Inspects CSV headers and up to `max_sample_rows` data rows strictly in
/// memory without touching the database.
///
/// Uses the exact same bounded size checks, BOM stripping, `LineIndex` line
/// tracking, RFC 4180 quoting validation, and UTF-8 validation as
/// [`CsvImporter::preview`].
pub fn inspect_csv_source(
    input: ImportInput<'_>,
    options: &CsvInspectOptions,
) -> Result<CsvInspectResult, ImportError> {
    let max_file_bytes = resolve_size_limit(options.max_file_bytes)?;
    let max_sample_rows = options
        .max_sample_rows
        .unwrap_or(DEFAULT_INSPECT_SAMPLE_ROWS);
    if max_sample_rows == 0 || max_sample_rows > MAX_INSPECT_SAMPLE_ROWS {
        return Err(ImportError::InvalidOption {
            field: "maxSampleRows",
            detail: format!(
                "maxSampleRows ({max_sample_rows}) must be between 1 and {MAX_INSPECT_SAMPLE_ROWS}"
            ),
        });
    }

    let delim_byte = options.csv.delimiter_byte()?;
    let quote_byte = options.csv.quote_byte()?;
    if delim_byte == quote_byte {
        return Err(ImportError::InvalidMapping {
            field: "csv.quoteChar",
            detail: "quoteChar must differ from delimiter".to_string(),
        });
    }
    if let Some(prefix) = &options.csv.comment_prefix {
        if prefix.is_empty() {
            return Err(ImportError::InvalidMapping {
                field: "csv.commentPrefix",
                detail: "commentPrefix must be null or non-empty".to_string(),
            });
        }
    }

    let (source_label, raw_bytes, file_size_bytes) = read_bounded_input(input, max_file_bytes)?;
    if file_size_bytes == 0 {
        return Err(ImportError::EmptyInput);
    }

    let payload = raw_bytes
        .strip_prefix(&[0xEF, 0xBB, 0xBF])
        .unwrap_or(&raw_bytes);
    let line_index = LineIndex::new(payload);

    let mut reader = ReaderBuilder::new()
        .delimiter(delim_byte)
        .quote(quote_byte)
        .has_headers(false)
        .flexible(true)
        .from_reader(payload);

    let mut byte_record = ByteRecord::new();
    let mut skipped = 0usize;
    while skipped < options.csv.skip_rows {
        match reader.read_byte_record(&mut byte_record) {
            Ok(true) => skipped += 1,
            Ok(false) => break,
            Err(err) => {
                return Err(ImportError::CsvHeaderError {
                    detail: format!("failed while skipping preamble row {}: {err}", skipped + 1),
                });
            }
        }
    }

    let mut headers: Vec<String> = Vec::new();
    let mut header_line_number: Option<u64> = None;

    if options.csv.has_header {
        loop {
            match reader.read_byte_record(&mut byte_record) {
                Ok(true) => {
                    let line_number = line_index.record_line_number(byte_record.position());
                    let raw_slice = line_index
                        .raw_record_slice(byte_record.position(), reader.position().byte());
                    let fields = decode_utf8_record(&byte_record, options.csv.trim_fields)
                        .map_err(|detail| ImportError::CsvHeaderError {
                            detail: format!("line {line_number}: {detail}"),
                        })?;
                    if should_skip_csv_record(&fields, &options.csv) {
                        continue;
                    }
                    validate_rfc4180_record_quoting(raw_slice, delim_byte, quote_byte).map_err(
                        |detail| ImportError::CsvHeaderError {
                            detail: format!("line {line_number}: {detail}"),
                        },
                    )?;
                    headers = fields;
                    header_line_number = Some(line_number);
                    break;
                }
                Ok(false) => {
                    return Err(ImportError::CsvHeaderError {
                        detail: "CSV file ended before header row was found".to_string(),
                    });
                }
                Err(err) => {
                    let line = line_index.record_line_number(err.position());
                    return Err(ImportError::CsvHeaderError {
                        detail: format!("malformed CSV header on line {line}: {err}"),
                    });
                }
            }
        }
    }

    let duplicate_headers = collect_duplicate_headers(&headers);

    let mut sample_rows: Vec<CsvSampleRow> = Vec::new();
    let mut sample_issues: Vec<RowIssue> = Vec::new();

    while sample_rows.len() + sample_issues.len() < max_sample_rows {
        match reader.read_byte_record(&mut byte_record) {
            Ok(true) => {
                let line_number = line_index.record_line_number(byte_record.position());
                let raw_slice =
                    line_index.raw_record_slice(byte_record.position(), reader.position().byte());
                if let Err(detail) =
                    validate_rfc4180_record_quoting(raw_slice, delim_byte, quote_byte)
                {
                    sample_issues.push(RowIssue {
                        line_number,
                        field: "row".to_string(),
                        raw_value: None,
                        message: detail,
                    });
                    continue;
                }
                match decode_utf8_record(&byte_record, options.csv.trim_fields) {
                    Ok(fields) => {
                        if should_skip_csv_record(&fields, &options.csv) {
                            continue;
                        }
                        sample_rows.push(CsvSampleRow {
                            line_number,
                            values: fields,
                        });
                    }
                    Err(detail) => {
                        sample_issues.push(RowIssue {
                            line_number,
                            field: "row".to_string(),
                            raw_value: None,
                            message: detail,
                        });
                    }
                }
            }
            Ok(false) => break,
            Err(err) => {
                let line_number = line_index.record_line_number(err.position());
                sample_issues.push(RowIssue {
                    line_number,
                    field: "row".to_string(),
                    raw_value: None,
                    message: format!("CSV syntax error: {err}"),
                });
                break;
            }
        }
    }

    let column_count = if options.csv.has_header {
        headers.len()
    } else {
        sample_rows
            .iter()
            .map(|r| r.values.len())
            .max()
            .unwrap_or(0)
    };

    let detected_delimiter_hint = if options.csv.has_header && headers.len() == 1 {
        detect_delimiter_hint(&headers[0], delim_byte, quote_byte)
    } else if !options.csv.has_header && column_count == 1 {
        sample_rows
            .first()
            .and_then(|row| row.values.first())
            .and_then(|cell| detect_delimiter_hint(cell, delim_byte, quote_byte))
    } else {
        None
    };

    Ok(CsvInspectResult {
        source_label,
        file_size_bytes,
        max_file_bytes,
        delimiter: options.csv.delimiter.clone(),
        has_header: options.csv.has_header,
        header_line_number,
        headers,
        duplicate_headers,
        column_count,
        sample_rows,
        sample_issues,
        detected_delimiter_hint,
    })
}

fn collect_duplicate_headers(headers: &[String]) -> Vec<String> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for header in headers {
        let key = header.trim().to_ascii_lowercase();
        if !key.is_empty() {
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut duplicates = Vec::new();
    for header in headers {
        let trimmed = header.trim();
        let key = trimmed.to_ascii_lowercase();
        if counts.get(&key).copied().unwrap_or(0) > 1 && seen.insert(key) {
            duplicates.push(trimmed.to_string());
        }
    }
    duplicates
}

fn detect_delimiter_hint(
    single_column_line: &str,
    current_delim: u8,
    quote_byte: u8,
) -> Option<String> {
    const CANDIDATES: [u8; 4] = *b";\t|,";
    let mut best: Option<(u8, usize)> = None;
    for candidate in CANDIDATES {
        if candidate == current_delim || candidate == quote_byte {
            continue;
        }
        let count = count_unquoted_byte(single_column_line.as_bytes(), candidate, quote_byte);
        if count >= 2 && best.is_none_or(|(_, best_count)| count > best_count) {
            best = Some((candidate, count));
        }
    }
    best.map(|(byte, _)| char::from(byte).to_string())
}

fn count_unquoted_byte(raw: &[u8], needle: u8, quote_byte: u8) -> usize {
    let mut in_quote = false;
    let mut count = 0usize;
    let mut i = 0usize;
    while i < raw.len() {
        let b = raw[i];
        if b == quote_byte {
            if in_quote && i + 1 < raw.len() && raw[i + 1] == quote_byte {
                i += 2;
                continue;
            }
            in_quote = !in_quote;
        } else if !in_quote && b == needle {
            count += 1;
        }
        i += 1;
    }
    count
}

fn should_skip_record(fields: &[String], config: &CsvMappingProfile) -> bool {
    should_skip_csv_record(fields, &config.csv)
}

fn should_skip_csv_record(fields: &[String], csv: &CsvFormatConfig) -> bool {
    if csv.ignore_empty_rows && fields.iter().all(|f| f.trim().is_empty()) {
        return true;
    }
    if let Some(prefix) = csv.comment_prefix.as_deref() {
        if let Some(first) = fields.first() {
            if first.trim_start().starts_with(prefix) {
                return true;
            }
        }
    }
    false
}

#[derive(Default)]
struct AccountAccumulator {
    new_executions: usize,
    duplicate_in_database_executions: usize,
    duplicate_in_file_executions: usize,
    contracts: BTreeSet<String>,
}

struct AbbrevAccumulator {
    affected_lines: Vec<u64>,
    sample_values: Vec<String>,
    candidates: Vec<crate::datetime::TimezoneCandidate>,
}

enum ResolvedColumnPlan<'a> {
    Execution {
        side_values: &'a SideValuesConfig,
        fill_id: Option<usize>,
        order_id: Option<usize>,
        sequence: Option<usize>,
        timestamp: ResolvedTimestampCols,
        timezone: Option<usize>,
        account_id: Option<usize>,
        contract: Option<usize>,
        side: usize,
        quantity: usize,
        price: usize,
        commission: Option<usize>,
        fee: Option<usize>,
    },
    CompletedTrade {
        direction_values: &'a DirectionValuesConfig,
        cost_allocation: CompletedTradeCostAllocation,
        trade_id: Option<usize>,
        entry_fill_id: Option<usize>,
        exit_fill_id: Option<usize>,
        entry_order_id: Option<usize>,
        exit_order_id: Option<usize>,
        account_id: Option<usize>,
        contract: Option<usize>,
        direction: usize,
        quantity: usize,
        entry_timestamp: ResolvedTimestampCols,
        exit_timestamp: ResolvedTimestampCols,
        timezone: Option<usize>,
        entry_price: usize,
        exit_price: usize,
        commission: Option<usize>,
        entry_commission: Option<usize>,
        exit_commission: Option<usize>,
        fee: Option<usize>,
        entry_fee: Option<usize>,
        exit_fee: Option<usize>,
    },
}

enum ResolvedTimestampCols {
    Combined(usize),
    Separate { date: usize, time: usize },
}

fn resolve_column_plan<'a>(
    config: &'a CsvMappingProfile,
    headers: &[String],
    has_default_account: bool,
    has_default_contract: bool,
    warnings: &mut Vec<String>,
) -> Result<ResolvedColumnPlan<'a>, ImportError> {
    let has_header = config.csv.has_header;

    match &config.row_spec {
        RowMappingSpec::Execution {
            side_values,
            columns,
        } => resolve_execution_plan(
            side_values,
            columns,
            headers,
            has_header,
            has_default_account,
            has_default_contract,
            warnings,
        ),
        RowMappingSpec::CompletedTrade {
            direction_values,
            cost_allocation,
            columns,
        } => resolve_completed_trade_plan(
            direction_values,
            *cost_allocation,
            columns,
            headers,
            has_header,
            has_default_account,
            has_default_contract,
            warnings,
        ),
    }
}

fn resolve_execution_plan<'a>(
    side_values: &'a SideValuesConfig,
    columns: &ExecutionColumns,
    headers: &[String],
    has_header: bool,
    has_default_account: bool,
    has_default_contract: bool,
    warnings: &mut Vec<String>,
) -> Result<ResolvedColumnPlan<'a>, ImportError> {
    let timestamp = resolve_ts_cols(
        "timestamp",
        &columns.timestamp,
        &columns.date,
        &columns.time,
        headers,
        has_header,
    )?;

    let account_id = resolve_account_or_contract_col(
        "accountId",
        &columns.account_id,
        headers,
        has_header,
        has_default_account,
        warnings,
    )?;
    let contract = resolve_account_or_contract_col(
        "contract",
        &columns.contract,
        headers,
        has_header,
        has_default_contract,
        warnings,
    )?;

    Ok(ResolvedColumnPlan::Execution {
        side_values,
        fill_id: resolve_opt_col("fillId", &columns.fill_id, headers, has_header, warnings)?,
        order_id: resolve_opt_col("orderId", &columns.order_id, headers, has_header, warnings)?,
        sequence: resolve_opt_col("sequence", &columns.sequence, headers, has_header, warnings)?,
        timestamp,
        timezone: resolve_opt_col("timezone", &columns.timezone, headers, has_header, warnings)?,
        account_id,
        contract,
        side: resolve_req_col("side", &columns.side, headers, has_header)?,
        quantity: resolve_req_col("quantity", &columns.quantity, headers, has_header)?,
        price: resolve_req_col("price", &columns.price, headers, has_header)?,
        commission: resolve_opt_col(
            "commission",
            &columns.commission,
            headers,
            has_header,
            warnings,
        )?,
        fee: resolve_opt_col("fee", &columns.fee, headers, has_header, warnings)?,
    })
}

#[allow(clippy::too_many_arguments)]
fn resolve_completed_trade_plan<'a>(
    direction_values: &'a DirectionValuesConfig,
    cost_allocation: CompletedTradeCostAllocation,
    columns: &CompletedTradeColumns,
    headers: &[String],
    has_header: bool,
    has_default_account: bool,
    has_default_contract: bool,
    warnings: &mut Vec<String>,
) -> Result<ResolvedColumnPlan<'a>, ImportError> {
    let entry_timestamp = resolve_ts_cols(
        "entryTimestamp",
        &columns.entry_timestamp,
        &columns.entry_date,
        &columns.entry_time,
        headers,
        has_header,
    )?;
    let exit_timestamp = resolve_ts_cols(
        "exitTimestamp",
        &columns.exit_timestamp,
        &columns.exit_date,
        &columns.exit_time,
        headers,
        has_header,
    )?;

    let account_id = resolve_account_or_contract_col(
        "accountId",
        &columns.account_id,
        headers,
        has_header,
        has_default_account,
        warnings,
    )?;
    let contract = resolve_account_or_contract_col(
        "contract",
        &columns.contract,
        headers,
        has_header,
        has_default_contract,
        warnings,
    )?;

    Ok(ResolvedColumnPlan::CompletedTrade {
        direction_values,
        cost_allocation,
        trade_id: resolve_opt_col("tradeId", &columns.trade_id, headers, has_header, warnings)?,
        entry_fill_id: resolve_opt_col(
            "entryFillId",
            &columns.entry_fill_id,
            headers,
            has_header,
            warnings,
        )?,
        exit_fill_id: resolve_opt_col(
            "exitFillId",
            &columns.exit_fill_id,
            headers,
            has_header,
            warnings,
        )?,
        entry_order_id: resolve_opt_col(
            "entryOrderId",
            &columns.entry_order_id,
            headers,
            has_header,
            warnings,
        )?,
        exit_order_id: resolve_opt_col(
            "exitOrderId",
            &columns.exit_order_id,
            headers,
            has_header,
            warnings,
        )?,
        account_id,
        contract,
        direction: resolve_req_col("direction", &columns.direction, headers, has_header)?,
        quantity: resolve_req_col("quantity", &columns.quantity, headers, has_header)?,
        entry_timestamp,
        exit_timestamp,
        timezone: resolve_opt_col("timezone", &columns.timezone, headers, has_header, warnings)?,
        entry_price: resolve_req_col("entryPrice", &columns.entry_price, headers, has_header)?,
        exit_price: resolve_req_col("exitPrice", &columns.exit_price, headers, has_header)?,
        commission: resolve_opt_col(
            "commission",
            &columns.commission,
            headers,
            has_header,
            warnings,
        )?,
        entry_commission: resolve_opt_col(
            "entryCommission",
            &columns.entry_commission,
            headers,
            has_header,
            warnings,
        )?,
        exit_commission: resolve_opt_col(
            "exitCommission",
            &columns.exit_commission,
            headers,
            has_header,
            warnings,
        )?,
        fee: resolve_opt_col("fee", &columns.fee, headers, has_header, warnings)?,
        entry_fee: resolve_opt_col(
            "entryFee",
            &columns.entry_fee,
            headers,
            has_header,
            warnings,
        )?,
        exit_fee: resolve_opt_col("exitFee", &columns.exit_fee, headers, has_header, warnings)?,
    })
}

fn resolve_ts_cols(
    label: &str,
    combined: &Option<ColumnRef>,
    date: &Option<ColumnRef>,
    time: &Option<ColumnRef>,
    headers: &[String],
    has_header: bool,
) -> Result<ResolvedTimestampCols, ImportError> {
    if let Some(col) = combined {
        let idx = resolve_req_col(label, col, headers, has_header)?;
        Ok(ResolvedTimestampCols::Combined(idx))
    } else {
        let date_col = date.as_ref().ok_or_else(|| ImportError::InvalidMapping {
            field: "columns",
            detail: format!("missing date column for '{label}'"),
        })?;
        let time_col = time.as_ref().ok_or_else(|| ImportError::InvalidMapping {
            field: "columns",
            detail: format!("missing time column for '{label}'"),
        })?;
        let date_idx = resolve_req_col("date", date_col, headers, has_header)?;
        let time_idx = resolve_req_col("time", time_col, headers, has_header)?;
        Ok(ResolvedTimestampCols::Separate {
            date: date_idx,
            time: time_idx,
        })
    }
}

fn resolve_account_or_contract_col(
    field_name: &str,
    col: &Option<ColumnRef>,
    headers: &[String],
    has_header: bool,
    has_default: bool,
    warnings: &mut Vec<String>,
) -> Result<Option<usize>, ImportError> {
    match col {
        None => {
            if has_default {
                Ok(None)
            } else {
                Err(ImportError::CsvHeaderError {
                    detail: format!(
                        "mapping does not map '{field_name}' and no default value was provided"
                    ),
                })
            }
        }
        Some(col_ref) => {
            if has_default {
                resolve_opt_col(field_name, col, headers, has_header, warnings)
            } else {
                resolve_req_col(field_name, col_ref, headers, has_header).map(Some)
            }
        }
    }
}

fn resolve_req_col(
    field_name: &str,
    col: &ColumnRef,
    headers: &[String],
    has_header: bool,
) -> Result<usize, ImportError> {
    match col {
        ColumnRef::Index(idx) => {
            if has_header && *idx >= headers.len() {
                return Err(ImportError::CsvHeaderError {
                    detail: format!(
                        "required column '{field_name}' references index {idx}, but header only has {} column(s)",
                        headers.len()
                    ),
                });
            }
            Ok(*idx)
        }
        ColumnRef::Header(name) => find_header_index(field_name, name, headers)?.ok_or_else(|| {
            ImportError::CsvHeaderError {
                detail: format!(
                    "required column '{field_name}' mapped to header '{name}' was not found in CSV headers {headers:?}"
                ),
            }
        }),
    }
}

fn resolve_opt_col(
    field_name: &str,
    col: &Option<ColumnRef>,
    headers: &[String],
    has_header: bool,
    warnings: &mut Vec<String>,
) -> Result<Option<usize>, ImportError> {
    let Some(col_ref) = col else {
        return Ok(None);
    };
    match col_ref {
        ColumnRef::Index(idx) => {
            if has_header && *idx >= headers.len() {
                warnings.push(format!(
                    "Optional column '{field_name}' (index {idx}) exceeds header width ({}); values treated as omitted.",
                    headers.len()
                ));
                return Ok(None);
            }
            Ok(Some(*idx))
        }
        ColumnRef::Header(name) => match find_header_index(field_name, name, headers)? {
            Some(idx) => Ok(Some(idx)),
            None => {
                warnings.push(format!(
                    "Optional column '{field_name}' (header '{name}') was not found in CSV header; values treated as omitted."
                ));
                Ok(None)
            }
        },
    }
}

fn find_header_index(
    field_name: &str,
    target: &str,
    headers: &[String],
) -> Result<Option<usize>, ImportError> {
    let trimmed_target = target.trim();
    let exact: Vec<usize> = headers
        .iter()
        .enumerate()
        .filter_map(|(i, h)| (h.trim() == trimmed_target).then_some(i))
        .collect();
    if exact.len() == 1 {
        return Ok(Some(exact[0]));
    }
    if exact.len() > 1 {
        return Err(ImportError::CsvHeaderError {
            detail: format!(
                "column '{field_name}' matches duplicate header '{trimmed_target}' at indices {exact:?}; use {{\"index\": N}}"
            ),
        });
    }

    let ci: Vec<usize> = headers
        .iter()
        .enumerate()
        .filter_map(|(i, h)| h.trim().eq_ignore_ascii_case(trimmed_target).then_some(i))
        .collect();
    if ci.len() == 1 {
        return Ok(Some(ci[0]));
    }
    if ci.len() > 1 {
        return Err(ImportError::CsvHeaderError {
            detail: format!(
                "column '{field_name}' matches multiple headers case-insensitively for '{trimmed_target}' at indices {ci:?}; use {{\"index\": N}}"
            ),
        });
    }
    Ok(None)
}

struct ProcessingState<'a> {
    config: &'a CsvMappingProfile,
    expected_column_count: Option<usize>,
    default_account: Option<&'a str>,
    default_contract: Option<&'a str>,
    ts_ctx: &'a TimestampResolverContext<'a>,
    lookup: &'a dyn JournalLookup,
    seen_in_file: &'a mut BTreeMap<(String, String, String), u64>,
    account_stats: &'a mut BTreeMap<String, AccountAccumulator>,
    valid_contracts: &'a mut BTreeSet<String>,
    missing_tz_lines: &'a mut Vec<u64>,
    missing_tz_samples: &'a mut Vec<String>,
    abbrev_questions: &'a mut BTreeMap<String, AbbrevAccumulator>,
    dst_questions: &'a mut Vec<ImportQuestion>,
    candidate_fills: &'a mut Vec<PreviewExecution>,
}

fn process_data_row(
    line_number: u64,
    fields: &[String],
    plan: &ResolvedColumnPlan<'_>,
    state: &mut ProcessingState<'_>,
) -> Result<PreviewRow, ImportError> {
    if let Some(expected_cols) = state.expected_column_count {
        if fields.len() != expected_cols {
            return Ok(PreviewRow {
                line_number,
                status: PreviewRowStatus::Invalid,
                executions: Vec::new(),
                issues: vec![RowIssue {
                    line_number,
                    field: "row".to_string(),
                    raw_value: None,
                    message: format!(
                        "expected {expected_cols} column(s) matching header, found {}",
                        fields.len()
                    ),
                }],
                question_ids: Vec::new(),
            });
        }
    }

    match plan {
        ResolvedColumnPlan::Execution {
            side_values,
            fill_id,
            order_id,
            sequence,
            timestamp,
            timezone,
            account_id,
            contract,
            side,
            quantity,
            price,
            commission,
            fee,
        } => {
            let mut issues = Vec::new();
            let mut question_ids = Vec::new();

            let parsed_account = extract_required_identifier(
                fields,
                *account_id,
                state.default_account,
                "accountId",
                line_number,
                &mut issues,
            );
            let parsed_contract = extract_required_identifier(
                fields,
                *contract,
                state.default_contract,
                "contract",
                line_number,
                &mut issues,
            );
            let parsed_side = extract_side(fields, *side, side_values, line_number, &mut issues);
            let parsed_qty = extract_required_decimal(
                fields,
                *quantity,
                "quantity",
                DecimalFieldKind::Quantity,
                &state.config.number_format,
                line_number,
                &mut issues,
            );
            let parsed_price = extract_required_decimal(
                fields,
                *price,
                "price",
                DecimalFieldKind::Price,
                &state.config.number_format,
                line_number,
                &mut issues,
            );
            let parsed_commission = extract_optional_decimal(
                fields,
                *commission,
                "commission",
                &state.config.number_format,
                line_number,
                &mut issues,
            );
            let parsed_fee = extract_optional_decimal(
                fields,
                *fee,
                "fee",
                &state.config.number_format,
                line_number,
                &mut issues,
            );
            let parsed_order_id =
                extract_optional_identifier(fields, *order_id, "orderId", line_number, &mut issues);
            let parsed_fill_id =
                extract_optional_identifier(fields, *fill_id, "fillId", line_number, &mut issues);
            let parsed_sequence =
                extract_optional_sequence(fields, *sequence, line_number, &mut issues);

            let row_tz = timezone.and_then(|idx| fields.get(idx).map(String::as_str));
            let parsed_ts = extract_and_resolve_timestamp(
                fields,
                timestamp,
                row_tz,
                line_number,
                "timestamp",
                state,
                &mut issues,
                &mut question_ids,
            );

            if !issues.is_empty() {
                return Ok(PreviewRow {
                    line_number,
                    status: PreviewRowStatus::Invalid,
                    executions: Vec::new(),
                    issues,
                    question_ids,
                });
            }

            if !question_ids.is_empty() {
                return Ok(PreviewRow {
                    line_number,
                    status: PreviewRowStatus::NeedsUserInput,
                    executions: Vec::new(),
                    issues,
                    question_ids,
                });
            }

            let account_id_val = parsed_account.expect("validated");
            let contract_val = parsed_contract.expect("validated");
            let side_val = parsed_side.expect("validated");
            let qty_dec = parsed_qty.expect("validated");
            let price_dec = parsed_price.expect("validated");
            let qty_val = canonical_decimal_string(qty_dec);
            let price_val = canonical_decimal_string(price_dec);
            let comm_val = parsed_commission.map(canonical_decimal_string);
            let fee_val = parsed_fee.map(canonical_decimal_string);
            let ts_val = parsed_ts.expect("resolved").to_string();

            let fill_id_val = parsed_fill_id.unwrap_or_else(|| {
                let qty_norm = normalized_decimal_identity_string(qty_dec);
                let price_norm = normalized_decimal_identity_string(price_dec);
                let comm_norm = parsed_commission.map(normalized_decimal_identity_string);
                let fee_norm = parsed_fee.map(normalized_decimal_identity_string);
                synthetic_execution_fill_id(
                    &contract_val,
                    &ts_val,
                    side_val,
                    &qty_norm,
                    &price_norm,
                    parsed_order_id.as_deref(),
                    parsed_sequence,
                    comm_norm.as_deref(),
                    fee_norm.as_deref(),
                )
            });

            let dup_status = check_and_record_duplicate(
                &account_id_val,
                &contract_val,
                &fill_id_val,
                line_number,
                state.lookup,
                state.seen_in_file,
            )?;

            let exec = PreviewExecution {
                source_line_number: line_number,
                origin: ExecutionOrigin::Execution,
                fill_id: fill_id_val,
                order_id: parsed_order_id,
                sequence: parsed_sequence,
                timestamp_utc: ts_val,
                account_id: account_id_val.clone(),
                contract: contract_val.clone(),
                side: side_val,
                quantity: qty_val,
                price: price_val,
                commission: comm_val,
                fee: fee_val,
                duplicate_status: dup_status.clone(),
            };

            record_execution_stats(&exec, state.account_stats, state.valid_contracts);
            if exec.duplicate_status.is_new() {
                state.candidate_fills.push(exec.clone());
            }

            let status = if dup_status.is_new() {
                PreviewRowStatus::New
            } else {
                PreviewRowStatus::Duplicate
            };

            Ok(PreviewRow {
                line_number,
                status,
                executions: vec![exec],
                issues,
                question_ids,
            })
        }
        ResolvedColumnPlan::CompletedTrade {
            direction_values,
            cost_allocation,
            trade_id,
            entry_fill_id,
            exit_fill_id,
            entry_order_id,
            exit_order_id,
            account_id,
            contract,
            direction,
            quantity,
            entry_timestamp,
            exit_timestamp,
            timezone,
            entry_price,
            exit_price,
            commission,
            entry_commission,
            exit_commission,
            fee,
            entry_fee,
            exit_fee,
        } => {
            let mut issues = Vec::new();
            let mut question_ids = Vec::new();

            let parsed_account = extract_required_identifier(
                fields,
                *account_id,
                state.default_account,
                "accountId",
                line_number,
                &mut issues,
            );
            let parsed_contract = extract_required_identifier(
                fields,
                *contract,
                state.default_contract,
                "contract",
                line_number,
                &mut issues,
            );
            let parsed_direction = extract_direction(
                fields,
                *direction,
                direction_values,
                line_number,
                &mut issues,
            );
            let parsed_qty = extract_required_decimal(
                fields,
                *quantity,
                "quantity",
                DecimalFieldKind::Quantity,
                &state.config.number_format,
                line_number,
                &mut issues,
            );
            let parsed_entry_price = extract_required_decimal(
                fields,
                *entry_price,
                "entryPrice",
                DecimalFieldKind::Price,
                &state.config.number_format,
                line_number,
                &mut issues,
            );
            let parsed_exit_price = extract_required_decimal(
                fields,
                *exit_price,
                "exitPrice",
                DecimalFieldKind::Price,
                &state.config.number_format,
                line_number,
                &mut issues,
            );

            let parsed_trade_id =
                extract_optional_identifier(fields, *trade_id, "tradeId", line_number, &mut issues);
            let parsed_entry_fill_id = extract_optional_identifier(
                fields,
                *entry_fill_id,
                "entryFillId",
                line_number,
                &mut issues,
            );
            let parsed_exit_fill_id = extract_optional_identifier(
                fields,
                *exit_fill_id,
                "exitFillId",
                line_number,
                &mut issues,
            );
            let parsed_entry_order_id = extract_optional_identifier(
                fields,
                *entry_order_id,
                "entryOrderId",
                line_number,
                &mut issues,
            );
            let parsed_exit_order_id = extract_optional_identifier(
                fields,
                *exit_order_id,
                "exitOrderId",
                line_number,
                &mut issues,
            );

            let (entry_comm_dec, exit_comm_dec) = if commission.is_some() {
                match extract_optional_decimal(
                    fields,
                    *commission,
                    "commission",
                    &state.config.number_format,
                    line_number,
                    &mut issues,
                ) {
                    Some(total) => {
                        let (e, x) = split_completed_trade_cost(total, *cost_allocation);
                        (Some(e), Some(x))
                    }
                    None => (None, None),
                }
            } else {
                let ec = extract_optional_decimal(
                    fields,
                    *entry_commission,
                    "entryCommission",
                    &state.config.number_format,
                    line_number,
                    &mut issues,
                );
                let xc = extract_optional_decimal(
                    fields,
                    *exit_commission,
                    "exitCommission",
                    &state.config.number_format,
                    line_number,
                    &mut issues,
                );
                (ec, xc)
            };

            let (entry_fee_dec, exit_fee_dec) = if fee.is_some() {
                match extract_optional_decimal(
                    fields,
                    *fee,
                    "fee",
                    &state.config.number_format,
                    line_number,
                    &mut issues,
                ) {
                    Some(total) => {
                        let (e, x) = split_completed_trade_cost(total, *cost_allocation);
                        (Some(e), Some(x))
                    }
                    None => (None, None),
                }
            } else {
                let ef = extract_optional_decimal(
                    fields,
                    *entry_fee,
                    "entryFee",
                    &state.config.number_format,
                    line_number,
                    &mut issues,
                );
                let xf = extract_optional_decimal(
                    fields,
                    *exit_fee,
                    "exitFee",
                    &state.config.number_format,
                    line_number,
                    &mut issues,
                );
                (ef, xf)
            };

            let row_tz = timezone.and_then(|idx| fields.get(idx).map(String::as_str));
            let parsed_entry_ts = extract_and_resolve_timestamp(
                fields,
                entry_timestamp,
                row_tz,
                line_number,
                "entryTimestamp",
                state,
                &mut issues,
                &mut question_ids,
            );
            let parsed_exit_ts = extract_and_resolve_timestamp(
                fields,
                exit_timestamp,
                row_tz,
                line_number,
                "exitTimestamp",
                state,
                &mut issues,
                &mut question_ids,
            );

            if let (Some(entry_ts), Some(exit_ts)) = (parsed_entry_ts, parsed_exit_ts) {
                if exit_ts < entry_ts {
                    issues.push(RowIssue {
                        line_number,
                        field: "exitTimestamp".to_string(),
                        raw_value: Some(exit_ts.to_string()),
                        message: format!(
                            "exitTimestamp ({exit_ts}) cannot precede entryTimestamp ({entry_ts})"
                        ),
                    });
                }
            }

            if !issues.is_empty() {
                return Ok(PreviewRow {
                    line_number,
                    status: PreviewRowStatus::Invalid,
                    executions: Vec::new(),
                    issues,
                    question_ids,
                });
            }

            if !question_ids.is_empty() {
                return Ok(PreviewRow {
                    line_number,
                    status: PreviewRowStatus::NeedsUserInput,
                    executions: Vec::new(),
                    issues,
                    question_ids,
                });
            }

            let account_id_val = parsed_account.expect("validated");
            let contract_val = parsed_contract.expect("validated");
            let (entry_side, exit_side) = parsed_direction.expect("validated");
            let qty_dec = parsed_qty.expect("validated");
            let entry_price_dec = parsed_entry_price.expect("validated");
            let exit_price_dec = parsed_exit_price.expect("validated");
            let qty_val = canonical_decimal_string(qty_dec);
            let entry_price_val = canonical_decimal_string(entry_price_dec);
            let exit_price_val = canonical_decimal_string(exit_price_dec);
            let entry_ts = parsed_entry_ts.expect("resolved");
            let exit_ts = parsed_exit_ts.expect("resolved");
            let entry_ts_val = entry_ts.to_string();
            let exit_ts_val = exit_ts.to_string();
            let entry_comm_val = entry_comm_dec.map(canonical_decimal_string);
            let exit_comm_val = exit_comm_dec.map(canonical_decimal_string);
            let entry_fee_val = entry_fee_dec.map(canonical_decimal_string);
            let exit_fee_val = exit_fee_dec.map(canonical_decimal_string);

            let base_id = parsed_trade_id.unwrap_or_else(|| {
                let qty_norm = normalized_decimal_identity_string(qty_dec);
                let entry_price_norm = normalized_decimal_identity_string(entry_price_dec);
                let exit_price_norm = normalized_decimal_identity_string(exit_price_dec);
                let entry_comm_norm = entry_comm_dec.map(normalized_decimal_identity_string);
                let exit_comm_norm = exit_comm_dec.map(normalized_decimal_identity_string);
                let entry_fee_norm = entry_fee_dec.map(normalized_decimal_identity_string);
                let exit_fee_norm = exit_fee_dec.map(normalized_decimal_identity_string);
                synthetic_completed_trade_base_id(
                    &contract_val,
                    entry_side,
                    &qty_norm,
                    &entry_ts_val,
                    &entry_price_norm,
                    &exit_ts_val,
                    &exit_price_norm,
                    parsed_entry_order_id.as_deref(),
                    parsed_exit_order_id.as_deref(),
                    parsed_entry_fill_id.as_deref(),
                    parsed_exit_fill_id.as_deref(),
                    entry_comm_norm.as_deref(),
                    exit_comm_norm.as_deref(),
                    entry_fee_norm.as_deref(),
                    exit_fee_norm.as_deref(),
                )
            });

            let resolved_entry_fill_id =
                parsed_entry_fill_id.unwrap_or_else(|| format!("{base_id}:entry"));
            let resolved_exit_fill_id =
                parsed_exit_fill_id.unwrap_or_else(|| format!("{base_id}:exit"));

            if resolved_entry_fill_id == resolved_exit_fill_id {
                issues.push(RowIssue {
                    line_number,
                    field: "exitFillId".to_string(),
                    raw_value: Some(resolved_exit_fill_id),
                    message: "completed trade entry and exit fills must have distinct fill_ids"
                        .to_string(),
                });
                return Ok(PreviewRow {
                    line_number,
                    status: PreviewRowStatus::Invalid,
                    executions: Vec::new(),
                    issues,
                    question_ids,
                });
            }

            // Guarantee entry sorts strictly before exit on same-timestamp round trips.
            let (entry_seq, exit_seq) = if entry_ts == exit_ts {
                (Some(1_u64), Some(2_u64))
            } else {
                (None, None)
            };

            let entry_dup = check_and_record_duplicate(
                &account_id_val,
                &contract_val,
                &resolved_entry_fill_id,
                line_number,
                state.lookup,
                state.seen_in_file,
            )?;
            let exit_dup = check_and_record_duplicate(
                &account_id_val,
                &contract_val,
                &resolved_exit_fill_id,
                line_number,
                state.lookup,
                state.seen_in_file,
            )?;

            let entry_exec = PreviewExecution {
                source_line_number: line_number,
                origin: ExecutionOrigin::TradeEntry,
                fill_id: resolved_entry_fill_id,
                order_id: parsed_entry_order_id,
                sequence: entry_seq,
                timestamp_utc: entry_ts_val,
                account_id: account_id_val.clone(),
                contract: contract_val.clone(),
                side: entry_side,
                quantity: qty_val.clone(),
                price: entry_price_val,
                commission: entry_comm_val,
                fee: entry_fee_val,
                duplicate_status: entry_dup.clone(),
            };
            let exit_exec = PreviewExecution {
                source_line_number: line_number,
                origin: ExecutionOrigin::TradeExit,
                fill_id: resolved_exit_fill_id,
                order_id: parsed_exit_order_id,
                sequence: exit_seq,
                timestamp_utc: exit_ts_val,
                account_id: account_id_val,
                contract: contract_val,
                side: exit_side,
                quantity: qty_val,
                price: exit_price_val,
                commission: exit_comm_val,
                fee: exit_fee_val,
                duplicate_status: exit_dup.clone(),
            };

            record_execution_stats(&entry_exec, state.account_stats, state.valid_contracts);
            record_execution_stats(&exit_exec, state.account_stats, state.valid_contracts);

            if entry_exec.duplicate_status.is_new() {
                state.candidate_fills.push(entry_exec.clone());
            }
            if exit_exec.duplicate_status.is_new() {
                state.candidate_fills.push(exit_exec.clone());
            }

            let status = match (entry_dup.is_new(), exit_dup.is_new()) {
                (true, true) => PreviewRowStatus::New,
                (false, false) => PreviewRowStatus::Duplicate,
                _ => PreviewRowStatus::PartialDuplicate,
            };

            Ok(PreviewRow {
                line_number,
                status,
                executions: vec![entry_exec, exit_exec],
                issues,
                question_ids,
            })
        }
    }
}

fn check_and_record_duplicate(
    account_id: &str,
    contract: &str,
    fill_id: &str,
    line_number: u64,
    lookup: &dyn JournalLookup,
    seen_in_file: &mut BTreeMap<(String, String, String), u64>,
) -> Result<DuplicateStatus, ImportError> {
    // Strictly keyed per `(account_id, contract, fill_id)`:
    // the same identifier on two different accounts is NEVER a duplicate.
    if lookup.fill_exists(account_id, contract, fill_id)? {
        return Ok(DuplicateStatus::ExistingInDatabase);
    }
    let key = (
        account_id.to_string(),
        contract.to_string(),
        fill_id.to_string(),
    );
    if let Some(&first_line_number) = seen_in_file.get(&key) {
        return Ok(DuplicateStatus::DuplicateInFile { first_line_number });
    }
    seen_in_file.insert(key, line_number);
    Ok(DuplicateStatus::New)
}

fn record_execution_stats(
    exec: &PreviewExecution,
    account_stats: &mut BTreeMap<String, AccountAccumulator>,
    valid_contracts: &mut BTreeSet<String>,
) {
    valid_contracts.insert(exec.contract.clone());
    let entry = account_stats.entry(exec.account_id.clone()).or_default();
    entry.contracts.insert(exec.contract.clone());
    match exec.duplicate_status {
        DuplicateStatus::New => entry.new_executions += 1,
        DuplicateStatus::ExistingInDatabase => entry.duplicate_in_database_executions += 1,
        DuplicateStatus::DuplicateInFile { .. } => entry.duplicate_in_file_executions += 1,
    }
}

fn extract_cell(fields: &[String], idx: usize) -> Option<&str> {
    fields.get(idx).map(|s| s.trim())
}

fn extract_required_identifier(
    fields: &[String],
    col: Option<usize>,
    default_val: Option<&str>,
    field_name: &'static str,
    line_number: u64,
    issues: &mut Vec<RowIssue>,
) -> Option<String> {
    let raw = col
        .and_then(|idx| extract_cell(fields, idx))
        .filter(|s| !s.is_empty())
        .or(default_val);

    let Some(value) = raw else {
        issues.push(RowIssue {
            line_number,
            field: field_name.to_string(),
            raw_value: None,
            message: format!("missing required value for '{field_name}'"),
        });
        return None;
    };

    if let Err(err) = validate_mapping_identifier(field_name, value) {
        issues.push(RowIssue {
            line_number,
            field: field_name.to_string(),
            raw_value: Some(value.to_string()),
            message: err.to_string(),
        });
        return None;
    }

    Some(value.to_string())
}

fn extract_optional_identifier(
    fields: &[String],
    col: Option<usize>,
    field_name: &'static str,
    line_number: u64,
    issues: &mut Vec<RowIssue>,
) -> Option<String> {
    let idx = col?;
    let value = extract_cell(fields, idx).unwrap_or("");
    if value.is_empty() {
        return None;
    }
    if let Err(err) = validate_mapping_identifier(field_name, value) {
        issues.push(RowIssue {
            line_number,
            field: field_name.to_string(),
            raw_value: Some(value.to_string()),
            message: err.to_string(),
        });
        return None;
    }
    Some(value.to_string())
}

fn extract_optional_sequence(
    fields: &[String],
    col: Option<usize>,
    line_number: u64,
    issues: &mut Vec<RowIssue>,
) -> Option<u64> {
    let idx = col?;
    let value = extract_cell(fields, idx).unwrap_or("");
    if value.is_empty() {
        return None;
    }
    match value.parse::<u64>() {
        Ok(seq) if seq <= MAX_SAFE_SEQUENCE => Some(seq),
        Ok(seq) => {
            issues.push(RowIssue {
                line_number,
                field: "sequence".to_string(),
                raw_value: Some(value.to_string()),
                message: format!(
                    "sequence {seq} exceeds maximum safe IPC integer {MAX_SAFE_SEQUENCE}"
                ),
            });
            None
        }
        Err(_) => {
            issues.push(RowIssue {
                line_number,
                field: "sequence".to_string(),
                raw_value: Some(value.to_string()),
                message: format!("invalid non-negative integer sequence '{value}'"),
            });
            None
        }
    }
}

fn extract_side(
    fields: &[String],
    col: usize,
    side_values: &SideValuesConfig,
    line_number: u64,
    issues: &mut Vec<RowIssue>,
) -> Option<Side> {
    let Some(raw) = extract_cell(fields, col) else {
        issues.push(RowIssue {
            line_number,
            field: "side".to_string(),
            raw_value: None,
            message: format!("row is missing column {} ('side')", col + 1),
        });
        return None;
    };
    if raw.is_empty() {
        issues.push(RowIssue {
            line_number,
            field: "side".to_string(),
            raw_value: Some(String::new()),
            message: "side is empty".to_string(),
        });
        return None;
    }
    let lowered = raw.to_ascii_lowercase();
    if side_values
        .buy
        .iter()
        .any(|token| token.trim().eq_ignore_ascii_case(&lowered))
    {
        return Some(Side::Buy);
    }
    if side_values
        .sell
        .iter()
        .any(|token| token.trim().eq_ignore_ascii_case(&lowered))
    {
        return Some(Side::Sell);
    }
    issues.push(RowIssue {
        line_number,
        field: "side".to_string(),
        raw_value: Some(raw.to_string()),
        message: format!("unrecognized execution side '{raw}'"),
    });
    None
}

fn extract_direction(
    fields: &[String],
    col: usize,
    direction_values: &DirectionValuesConfig,
    line_number: u64,
    issues: &mut Vec<RowIssue>,
) -> Option<(Side, Side)> {
    let Some(raw) = extract_cell(fields, col) else {
        issues.push(RowIssue {
            line_number,
            field: "direction".to_string(),
            raw_value: None,
            message: format!("row is missing column {} ('direction')", col + 1),
        });
        return None;
    };
    if raw.is_empty() {
        issues.push(RowIssue {
            line_number,
            field: "direction".to_string(),
            raw_value: Some(String::new()),
            message: "trade direction is empty".to_string(),
        });
        return None;
    }
    let lowered = raw.to_ascii_lowercase();
    if direction_values
        .long
        .iter()
        .any(|token| token.trim().eq_ignore_ascii_case(&lowered))
    {
        return Some((Side::Buy, Side::Sell));
    }
    if direction_values
        .short
        .iter()
        .any(|token| token.trim().eq_ignore_ascii_case(&lowered))
    {
        return Some((Side::Sell, Side::Buy));
    }
    issues.push(RowIssue {
        line_number,
        field: "direction".to_string(),
        raw_value: Some(raw.to_string()),
        message: format!("unrecognized completed trade direction '{raw}'"),
    });
    None
}

fn extract_required_decimal(
    fields: &[String],
    col: usize,
    field_name: &str,
    kind: DecimalFieldKind,
    format: &crate::mapping::NumberFormatConfig,
    line_number: u64,
    issues: &mut Vec<RowIssue>,
) -> Option<Decimal> {
    let Some(raw) = extract_cell(fields, col) else {
        issues.push(RowIssue {
            line_number,
            field: field_name.to_string(),
            raw_value: None,
            message: format!("row is missing column {} ('{field_name}')", col + 1),
        });
        return None;
    };
    if raw.is_empty() {
        issues.push(RowIssue {
            line_number,
            field: field_name.to_string(),
            raw_value: Some(String::new()),
            message: format!("required numeric field '{field_name}' is empty"),
        });
        return None;
    }
    match parse_localized_decimal(raw, format, kind) {
        Ok(dec) => Some(dec),
        Err(msg) => {
            issues.push(RowIssue {
                line_number,
                field: field_name.to_string(),
                raw_value: Some(raw.to_string()),
                message: msg,
            });
            None
        }
    }
}

fn extract_optional_decimal(
    fields: &[String],
    col: Option<usize>,
    field_name: &str,
    format: &crate::mapping::NumberFormatConfig,
    line_number: u64,
    issues: &mut Vec<RowIssue>,
) -> Option<Decimal> {
    let idx = col?;
    let raw = extract_cell(fields, idx).unwrap_or("");
    if raw.is_empty() {
        // Missing commission or fee remains None (Unknown), never coerced to zero.
        return None;
    }
    match parse_localized_decimal(raw, format, DecimalFieldKind::Cost) {
        Ok(dec) => Some(dec),
        Err(msg) => {
            issues.push(RowIssue {
                line_number,
                field: field_name.to_string(),
                raw_value: Some(raw.to_string()),
                message: msg,
            });
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn extract_and_resolve_timestamp(
    fields: &[String],
    ts_cols: &ResolvedTimestampCols,
    row_tz: Option<&str>,
    line_number: u64,
    field_name: &str,
    state: &mut ProcessingState<'_>,
    issues: &mut Vec<RowIssue>,
    question_ids: &mut Vec<String>,
) -> Option<UtcTimestamp> {
    let combined_raw = match ts_cols {
        ResolvedTimestampCols::Combined(idx) => {
            let Some(val) = extract_cell(fields, *idx) else {
                issues.push(RowIssue {
                    line_number,
                    field: field_name.to_string(),
                    raw_value: None,
                    message: format!("row is missing column {} ('{field_name}')", idx + 1),
                });
                return None;
            };
            val.to_string()
        }
        ResolvedTimestampCols::Separate { date, time } => {
            let date_val = extract_cell(fields, *date).unwrap_or("");
            let time_val = extract_cell(fields, *time).unwrap_or("");
            if date_val.is_empty() || time_val.is_empty() {
                issues.push(RowIssue {
                    line_number,
                    field: field_name.to_string(),
                    raw_value: Some(format!("{date_val} {time_val}").trim().to_string()),
                    message: format!(
                        "both date (col {}) and time (col {}) are required for '{field_name}'",
                        date + 1,
                        time + 1
                    ),
                });
                return None;
            }
            format!("{date_val} {time_val}")
        }
    };

    match resolve_timestamp(&combined_raw, row_tz, line_number, field_name, state.ts_ctx) {
        TimestampOutcome::Resolved(ts) => Some(ts),
        TimestampOutcome::NeedsMissingTimezone { raw_value } => {
            state.missing_tz_lines.push(line_number);
            if state.missing_tz_samples.len() < 3 && !state.missing_tz_samples.contains(&raw_value)
            {
                state.missing_tz_samples.push(raw_value);
            }
            let qid = "timezone:missing".to_string();
            if !question_ids.contains(&qid) {
                question_ids.push(qid);
            }
            None
        }
        TimestampOutcome::NeedsAbbreviation {
            abbreviation,
            candidates,
            raw_value,
        } => {
            let qid = format!("timezone:abbr:{abbreviation}");
            let entry = state
                .abbrev_questions
                .entry(abbreviation)
                .or_insert_with(|| AbbrevAccumulator {
                    affected_lines: Vec::new(),
                    sample_values: Vec::new(),
                    candidates,
                });
            entry.affected_lines.push(line_number);
            if entry.sample_values.len() < 3 && !entry.sample_values.contains(&raw_value) {
                entry.sample_values.push(raw_value);
            }
            if !question_ids.contains(&qid) {
                question_ids.push(qid);
            }
            None
        }
        TimestampOutcome::NeedsDstFold {
            question_id,
            timezone,
            raw_value,
            options,
        } => {
            question_ids.push(question_id.clone());
            state.dst_questions.push(ImportQuestion::AmbiguousDstTransition {
                question_id,
                line_number,
                field: field_name.to_string(),
                prompt: format!(
                    "Line {line_number} ({field_name}): local time '{raw_value}' in '{timezone}' occurred twice during a daylight-saving fall-back transition. Choose which UTC instant applies."
                ),
                timezone,
                raw_value,
                options,
            });
            None
        }
        TimestampOutcome::NeedsDstGap {
            question_id,
            timezone,
            raw_value,
            options,
        } => {
            question_ids.push(question_id.clone());
            state.dst_questions.push(ImportQuestion::NonExistentDstTransition {
                question_id,
                line_number,
                field: field_name.to_string(),
                prompt: format!(
                    "Line {line_number} ({field_name}): local time '{raw_value}' in '{timezone}' does not exist due to a daylight-saving spring-forward gap. Choose how to resolve or reject this row."
                ),
                timezone,
                raw_value,
                options,
            });
            None
        }
        TimestampOutcome::Rejected { raw_value, reason } => {
            issues.push(RowIssue {
                line_number,
                field: field_name.to_string(),
                raw_value: Some(raw_value),
                message: reason,
            });
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn synthetic_execution_fill_id(
    contract: &str,
    timestamp_utc: &str,
    side: Side,
    quantity: &str,
    price: &str,
    order_id: Option<&str>,
    sequence: Option<u64>,
    commission: Option<&str>,
    fee: Option<&str>,
) -> String {
    let mut payload = Vec::new();
    push_len_prefixed(&mut payload, b"exec");
    push_len_prefixed(&mut payload, contract.as_bytes());
    push_len_prefixed(&mut payload, timestamp_utc.as_bytes());
    push_len_prefixed(
        &mut payload,
        match side {
            Side::Buy => b"buy",
            Side::Sell => b"sell",
        },
    );
    push_len_prefixed(&mut payload, quantity.as_bytes());
    push_len_prefixed(&mut payload, price.as_bytes());
    push_opt_len_prefixed(&mut payload, order_id.map(str::as_bytes));
    let seq_str = sequence.map(|s| s.to_string());
    push_opt_len_prefixed(&mut payload, seq_str.as_deref().map(str::as_bytes));
    push_opt_len_prefixed(&mut payload, commission.map(str::as_bytes));
    push_opt_len_prefixed(&mut payload, fee.map(str::as_bytes));

    let digest = sha256_hex(&payload);
    format!("csv:{}", &digest[..16])
}

#[allow(clippy::too_many_arguments)]
fn synthetic_completed_trade_base_id(
    contract: &str,
    entry_side: Side,
    quantity: &str,
    entry_ts: &str,
    entry_price: &str,
    exit_ts: &str,
    exit_price: &str,
    entry_order_id: Option<&str>,
    exit_order_id: Option<&str>,
    entry_fill_id: Option<&str>,
    exit_fill_id: Option<&str>,
    entry_comm: Option<&str>,
    exit_comm: Option<&str>,
    entry_fee: Option<&str>,
    exit_fee: Option<&str>,
) -> String {
    let mut payload = Vec::new();
    push_len_prefixed(&mut payload, b"trade");
    push_len_prefixed(&mut payload, contract.as_bytes());
    push_len_prefixed(
        &mut payload,
        match entry_side {
            Side::Buy => b"long",
            Side::Sell => b"short",
        },
    );
    push_len_prefixed(&mut payload, quantity.as_bytes());
    push_len_prefixed(&mut payload, entry_ts.as_bytes());
    push_len_prefixed(&mut payload, entry_price.as_bytes());
    push_len_prefixed(&mut payload, exit_ts.as_bytes());
    push_len_prefixed(&mut payload, exit_price.as_bytes());
    push_opt_len_prefixed(&mut payload, entry_order_id.map(str::as_bytes));
    push_opt_len_prefixed(&mut payload, exit_order_id.map(str::as_bytes));
    push_opt_len_prefixed(&mut payload, entry_fill_id.map(str::as_bytes));
    push_opt_len_prefixed(&mut payload, exit_fill_id.map(str::as_bytes));
    push_opt_len_prefixed(&mut payload, entry_comm.map(str::as_bytes));
    push_opt_len_prefixed(&mut payload, exit_comm.map(str::as_bytes));
    push_opt_len_prefixed(&mut payload, entry_fee.map(str::as_bytes));
    push_opt_len_prefixed(&mut payload, exit_fee.map(str::as_bytes));

    let digest = sha256_hex(&payload);
    format!("csv-trade:{}", &digest[..16])
}

#[allow(clippy::too_many_arguments)]
fn compute_preview_decision_fingerprint(
    importer_id: &str,
    config: &CsvMappingProfile,
    source_label: &str,
    source_sha256: &str,
    database_state_fingerprint: Option<&str>,
    summary: &ImportPreviewSummary,
    account_summaries: &[AccountPreviewSummary],
    questions: &[ImportQuestion],
    rows: &[PreviewRow],
    candidate_fills: &[PreviewExecution],
) -> Result<String, ImportError> {
    let mapping_json = config.to_json_pretty()?;
    let summary_json = serde_json::to_vec(summary).map_err(|err| ImportError::LookupError {
        detail: format!("failed to serialize preview summary for decision fingerprint: {err}"),
    })?;
    let accounts_json =
        serde_json::to_vec(account_summaries).map_err(|err| ImportError::LookupError {
            detail: format!(
                "failed to serialize preview account summaries for decision fingerprint: {err}"
            ),
        })?;
    let questions_json = serde_json::to_vec(questions).map_err(|err| ImportError::LookupError {
        detail: format!("failed to serialize preview questions for decision fingerprint: {err}"),
    })?;
    let rows_json = serde_json::to_vec(rows).map_err(|err| ImportError::LookupError {
        detail: format!("failed to serialize preview rows for decision fingerprint: {err}"),
    })?;
    let candidates_json =
        serde_json::to_vec(candidate_fills).map_err(|err| ImportError::LookupError {
            detail: format!("failed to serialize candidate fills for decision fingerprint: {err}"),
        })?;

    let mut payload = Vec::with_capacity(
        mapping_json.len()
            + summary_json.len()
            + accounts_json.len()
            + questions_json.len()
            + rows_json.len()
            + candidates_json.len()
            + 256,
    );
    push_len_prefixed(&mut payload, b"filljournal-import-decision-v1");
    push_len_prefixed(&mut payload, importer_id.as_bytes());
    push_len_prefixed(&mut payload, mapping_json.as_bytes());
    push_len_prefixed(&mut payload, source_label.as_bytes());
    push_len_prefixed(&mut payload, source_sha256.as_bytes());
    push_opt_len_prefixed(&mut payload, database_state_fingerprint.map(str::as_bytes));
    push_len_prefixed(&mut payload, &summary_json);
    push_len_prefixed(&mut payload, &accounts_json);
    push_len_prefixed(&mut payload, &questions_json);
    push_len_prefixed(&mut payload, &rows_json);
    push_len_prefixed(&mut payload, &candidates_json);

    Ok(sha256_hex(&payload))
}

fn push_len_prefixed(out: &mut Vec<u8>, bytes: &[u8]) {
    let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(bytes);
}

fn push_opt_len_prefixed(out: &mut Vec<u8>, bytes: Option<&[u8]>) {
    match bytes {
        None => out.push(0),
        Some(slice) => {
            out.push(1);
            push_len_prefixed(out, slice);
        }
    }
}

/// Pure-Rust FIPS 180-4 SHA-256 hex digest for deterministic fallback fill IDs.
fn sha256_hex(input: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(input.len() + 72);
    padded.extend_from_slice(input);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let (chunks, _) = padded.as_chunks::<64>();
    for chunk in chunks {
        let mut w = [0_u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}
