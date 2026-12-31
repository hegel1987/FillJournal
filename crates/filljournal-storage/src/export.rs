use std::borrow::Cow;
use std::collections::BTreeMap;

use csv::{Terminator, WriterBuilder};
use filljournal_calc::{MonetaryAmount, PositionSide, RMultiple, Side, TradeStatus};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::error::StorageError;
use crate::migrations::{current_utc_timestamp_string, sha256_hex};
use crate::models::{
    canonical_decimal_string, SortDirection, TagFilterMode, TagSummary, TradeSortField,
};
use crate::store::{
    compare_trade_log_rows, read_fill_row, read_trade_log_row, trade_matches_tag_filter,
    validate_trade_filter,
};

/// Maximum UTF-8 byte size allowed for a single in-memory CSV export payload (`50 MiB`).
pub const MAX_CSV_EXPORT_BYTES: u64 = 50 * 1024 * 1024;

/// Dataset exported by [`crate::JournalStore::export_csv`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CsvExportDataset {
    #[default]
    Trades,
    Fills,
}

impl CsvExportDataset {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trades => "trades",
            Self::Fills => "fills",
        }
    }
}

/// Filter and dataset parameters for safe CSV export.
///
/// Shares the exact same filter fields (`account_id`, `instrument`, `status`,
/// `date_from`, `date_to`, `tag_ids`, `tag_match_mode`) and sort fields as
/// [`crate::TradeLogQuery`] so trade CSV exports match the active Trade Log view.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CsvExportQuery {
    #[serde(default)]
    pub dataset: CsvExportDataset,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub instrument: Option<String>,
    #[serde(default)]
    pub status: Option<TradeStatus>,
    #[serde(default)]
    pub date_from: Option<String>,
    #[serde(default)]
    pub date_to: Option<String>,
    #[serde(default)]
    pub tag_ids: Vec<i64>,
    #[serde(default)]
    pub tag_match_mode: TagFilterMode,
    #[serde(default)]
    pub sort_by: TradeSortField,
    #[serde(default)]
    pub sort_direction: SortDirection,
}

/// Safe CSV export payload returned to callers and IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CsvExportResult {
    pub dataset: CsvExportDataset,
    pub suggested_file_name: String,
    pub schema_version: u32,
    pub row_count: u64,
    pub sanitized_cell_count: u64,
    pub size_bytes: u64,
    pub sha256: String,
    pub csv_content: String,
}

/// Returns `true` if `value` could trigger spreadsheet formula execution in
/// Excel, LibreOffice Calc, or Google Sheets (OWASP CSV Injection defense).
///
/// Triggers on:
/// - Leading `=`, `+`, `-`, `@`, `\t`, `\r`, or `\n`.
/// - Leading whitespace, control characters, Unicode BOM (`\u{FEFF}`), or
///   zero-width formatting characters followed by `=`, `+`, `-`, or `@`.
pub fn needs_formula_neutralization(value: &str) -> bool {
    let Some(first) = value.chars().next() else {
        return false;
    };
    if matches!(first, '=' | '+' | '-' | '@' | '\t' | '\r' | '\n') {
        return true;
    }
    let trimmed = value.trim_start_matches(|c: char| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, '\u{FEFF}' | '\u{200B}' | '\u{200C}' | '\u{200D}')
    });
    matches!(trimmed.chars().next(), Some('=' | '+' | '-' | '@'))
}

/// Neutralizes a text CSV cell so spreadsheet applications treat it strictly as
/// literal text and never evaluate it as a formula.
///
/// Returns `(sanitized_value, was_sanitized)`.
pub fn sanitize_csv_text_cell(value: &str) -> (Cow<'_, str>, bool) {
    if needs_formula_neutralization(value) {
        let mut out = String::with_capacity(value.len() + 1);
        out.push('\'');
        out.push_str(value);
        (Cow::Owned(out), true)
    } else {
        (Cow::Borrowed(value), false)
    }
}

/// Returns `true` if and only if `value` is a strict finite canonical base-10
/// signed decimal literal (`^-?[0-9]+(\.[0-9]+)?$`) with no whitespace,
/// operators, letters, or formula syntax.
pub fn is_strict_signed_decimal(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let start = if bytes[0] == b'-' { 1 } else { 0 };
    if start >= bytes.len() {
        return false;
    }
    let mut seen_dot = false;
    let mut digits_before_dot = 0usize;
    let mut digits_after_dot = 0usize;
    for &b in &bytes[start..] {
        if b.is_ascii_digit() {
            if seen_dot {
                digits_after_dot += 1;
            } else {
                digits_before_dot += 1;
            }
        } else if b == b'.' && !seen_dot {
            seen_dot = true;
        } else {
            return false;
        }
    }
    digits_before_dot > 0 && (!seen_dot || digits_after_dot > 0)
}

/// Sanitizes a numeric CSV cell. Exact finite signed base-10 decimal literals
/// (such as `-43.25` or `4200.25`) cannot execute as formulas and are preserved
/// verbatim as exact base-10 strings; any other value falls back to strict
/// text-cell formula neutralization.
pub fn sanitize_csv_numeric_cell(value: &str) -> (Cow<'_, str>, bool) {
    if is_strict_signed_decimal(value) {
        (Cow::Borrowed(value), false)
    } else {
        sanitize_csv_text_cell(value)
    }
}

fn format_monetary_for_csv(amount: MonetaryAmount) -> String {
    match amount {
        MonetaryAmount::Known(val) => canonical_decimal_string(val),
        MonetaryAmount::Unknown => "Unknown".to_string(),
    }
}

fn format_r_multiple_for_csv(value: RMultiple) -> String {
    match value {
        RMultiple::Calculated(val) => canonical_decimal_string(val),
        RMultiple::Unknown => "Unknown".to_string(),
        RMultiple::NotCalculable => "NotCalculable".to_string(),
    }
}

fn position_side_label(side: PositionSide) -> &'static str {
    match side {
        PositionSide::Long => "long",
        PositionSide::Short => "short",
    }
}

fn trade_status_label(status: TradeStatus) -> &'static str {
    match status {
        TradeStatus::Open => "open",
        TradeStatus::Closed => "closed",
    }
}

fn side_label(side: Side) -> &'static str {
    match side {
        Side::Buy => "buy",
        Side::Sell => "sell",
    }
}

fn compact_utc_for_filename(rfc3339: &str) -> String {
    let base = rfc3339
        .split('.')
        .next()
        .unwrap_or(rfc3339)
        .trim_end_matches('Z');
    let mut out = String::with_capacity(16);
    for ch in base.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        }
    }
    out.push('Z');
    out
}

fn push_text_cell(row: &mut Vec<String>, sanitized_count: &mut u64, value: &str) {
    let (cell, sanitized) = sanitize_csv_text_cell(value);
    if sanitized {
        *sanitized_count += 1;
    }
    row.push(cell.into_owned());
}

fn push_numeric_cell(row: &mut Vec<String>, sanitized_count: &mut u64, value: &str) {
    let (cell, sanitized) = sanitize_csv_numeric_cell(value);
    if sanitized {
        *sanitized_count += 1;
    }
    row.push(cell.into_owned());
}

fn check_export_size_bound(current_len: usize) -> Result<(), StorageError> {
    let actual_bytes = u64::try_from(current_len).unwrap_or(u64::MAX);
    if actual_bytes > MAX_CSV_EXPORT_BYTES {
        return Err(StorageError::CsvExportTooLarge {
            actual_bytes,
            max_bytes: MAX_CSV_EXPORT_BYTES,
        });
    }
    Ok(())
}

/// Exports filtered trades or execution fills into an RFC 4180 UTF-8 CSV
/// string with spreadsheet formula-injection neutralization and exact `TEXT`
/// decimal representation. Must be invoked inside a read-only snapshot.
pub(crate) fn export_csv_in_readonly_snapshot(
    conn: &Connection,
    schema_version: u32,
    query: &CsvExportQuery,
    mut tags_by_anchor: BTreeMap<(String, String, String), Vec<TagSummary>>,
) -> Result<CsvExportResult, StorageError> {
    let filter = validate_trade_filter(
        query.account_id.as_deref(),
        query.instrument.as_deref(),
        query.status,
        query.date_from.as_deref(),
        query.date_to.as_deref(),
        &query.tag_ids,
        query.tag_match_mode,
    )?;

    let mut writer = WriterBuilder::new()
        .terminator(Terminator::Any(b'\n'))
        .from_writer(Vec::new());
    let mut row_count: u64 = 0;
    let mut sanitized_cell_count: u64 = 0;

    match query.dataset {
        CsvExportDataset::Trades => {
            writer
                .write_record([
                    "trade_id",
                    "account_id",
                    "contract",
                    "instrument",
                    "currency",
                    "contract_multiplier",
                    "side",
                    "status",
                    "opened_at_utc",
                    "closed_at_utc",
                    "opening_fill_id",
                    "execution_count",
                    "entry_quantity",
                    "exit_quantity",
                    "open_quantity",
                    "max_quantity",
                    "average_entry_price",
                    "open_average_entry_price",
                    "average_exit_price",
                    "entry_notional",
                    "exit_notional",
                    "realized_gross_pnl",
                    "realized_commission",
                    "realized_fee",
                    "realized_cost",
                    "realized_net_pnl",
                    "open_commission",
                    "open_fee",
                    "open_cost",
                    "initial_risk",
                    "r_multiple",
                    "has_missing_fee",
                    "has_missing_cost",
                    "tags",
                    "note",
                ])
                .map_err(|err| StorageError::Io(std::io::Error::other(err.to_string())))?;

            let mut notes_by_anchor: BTreeMap<(String, String, String), String> = BTreeMap::new();
            if schema_version >= 4 {
                let mut note_stmt = conn.prepare(
                    "SELECT tn.account_id, tn.contract, tn.opening_fill_id, tn.body
                     FROM trade_notes tn
                     INNER JOIN trades t
                       ON t.account_id = tn.account_id
                      AND t.contract = tn.contract
                      AND t.opening_fill_id = tn.opening_fill_id;",
                )?;
                let note_rows = note_stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                })?;
                for row in note_rows {
                    let (acc, contract, opening_fill_id, body) = row?;
                    notes_by_anchor.insert((acc, contract, opening_fill_id), body);
                }
            }

            let mut stmt = conn.prepare(
                "SELECT t.trade_id, t.account_id, t.contract, t.instrument, t.currency,
                        t.contract_multiplier, t.side, t.status, t.opened_at_utc, t.closed_at_utc,
                        t.entry_quantity, t.exit_quantity, t.open_quantity, t.max_quantity,
                        t.average_entry_price, t.open_average_entry_price, t.average_exit_price,
                        t.entry_notional, t.exit_notional, t.realized_gross_pnl,
                        t.realized_commission_state, t.realized_commission,
                        t.realized_fee_state, t.realized_fee,
                        t.realized_cost_state, t.realized_cost,
                        t.realized_net_pnl_state, t.realized_net_pnl,
                        t.open_commission_state, t.open_commission,
                        t.open_fee_state, t.open_fee,
                        t.open_cost_state, t.open_cost,
                        t.initial_risk, t.r_multiple_state, t.r_multiple,
                        t.has_missing_fee, t.has_missing_cost,
                        t.opening_sequence, t.opening_fill_id,
                        (SELECT COUNT(*) FROM trade_legs tl WHERE tl.trade_id = t.trade_id),
                        ol.role, ol.quantity
                 FROM trades t
                 LEFT JOIN trade_legs ol ON ol.trade_id = t.trade_id AND ol.leg_index = 0
                 WHERE (?1 IS NULL OR t.account_id = ?1)
                   AND (?2 IS NULL OR t.contract = ?2 OR t.instrument = ?2)
                   AND (?3 IS NULL OR t.status = ?3)
                   AND (?4 IS NULL OR t.opened_at_secs > ?4
                        OR (t.opened_at_secs = ?4 AND t.opened_at_subsec_nanos >= ?5))
                   AND (?6 IS NULL OR t.opened_at_secs < ?6
                        OR (t.opened_at_secs = ?6 AND t.opened_at_subsec_nanos <= ?7));",
            )?;

            let rows = stmt.query_map(
                params![
                    filter.account_id,
                    filter.instrument,
                    filter.status_str,
                    filter.from_secs,
                    filter.from_nanos,
                    filter.to_secs,
                    filter.to_nanos,
                ],
                read_trade_log_row,
            )?;

            let mut sortable_rows = Vec::new();
            for row in rows {
                let mut item = row??;
                let anchor_key = (
                    item.entry.account_id.clone(),
                    item.entry.contract.clone(),
                    item.entry.opening_fill_id.clone(),
                );
                let trade_tags = tags_by_anchor.remove(&anchor_key).unwrap_or_default();
                if !trade_matches_tag_filter(&trade_tags, &filter.tag_ids, filter.tag_match_mode) {
                    continue;
                }
                item.entry.tags = trade_tags;
                item.entry.has_note = notes_by_anchor.contains_key(&anchor_key);
                sortable_rows.push(item);
            }

            sortable_rows.sort_by(|lhs, rhs| {
                compare_trade_log_rows(lhs, rhs, query.sort_by, query.sort_direction)
            });

            let mut cells = Vec::with_capacity(35);
            for item in sortable_rows {
                let t = item.entry;
                let anchor_key = (
                    t.account_id.clone(),
                    t.contract.clone(),
                    t.opening_fill_id.clone(),
                );
                let tags_joined = t
                    .tags
                    .iter()
                    .map(|tag| tag.name.as_str())
                    .collect::<Vec<_>>()
                    .join("; ");
                let note_text = notes_by_anchor
                    .get(&anchor_key)
                    .map(String::as_str)
                    .unwrap_or("");

                cells.clear();
                push_text_cell(&mut cells, &mut sanitized_cell_count, &t.trade_id);
                push_text_cell(&mut cells, &mut sanitized_cell_count, &t.account_id);
                push_text_cell(&mut cells, &mut sanitized_cell_count, &t.contract);
                push_text_cell(&mut cells, &mut sanitized_cell_count, &t.instrument);
                push_text_cell(&mut cells, &mut sanitized_cell_count, &t.currency);
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &canonical_decimal_string(t.contract_multiplier),
                );
                push_text_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    position_side_label(t.side),
                );
                push_text_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    trade_status_label(t.status),
                );
                push_text_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &t.opened_at.to_string(),
                );
                push_text_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &t.closed_at.map(|ts| ts.to_string()).unwrap_or_default(),
                );
                push_text_cell(&mut cells, &mut sanitized_cell_count, &t.opening_fill_id);
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &t.execution_count.to_string(),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &canonical_decimal_string(t.entry_quantity),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &canonical_decimal_string(t.exit_quantity),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &canonical_decimal_string(t.open_quantity),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &canonical_decimal_string(t.max_quantity),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &canonical_decimal_string(t.average_entry_price),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &t.open_average_entry_price
                        .map(canonical_decimal_string)
                        .unwrap_or_default(),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &t.average_exit_price
                        .map(canonical_decimal_string)
                        .unwrap_or_default(),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &canonical_decimal_string(t.entry_notional),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &canonical_decimal_string(t.exit_notional),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &canonical_decimal_string(t.realized_gross_pnl),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &format_monetary_for_csv(t.realized_commission),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &format_monetary_for_csv(t.realized_fee),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &format_monetary_for_csv(t.realized_cost),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &format_monetary_for_csv(t.realized_net_pnl),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &format_monetary_for_csv(t.open_commission),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &format_monetary_for_csv(t.open_fee),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &format_monetary_for_csv(t.open_cost),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &t.initial_risk
                        .map(canonical_decimal_string)
                        .unwrap_or_default(),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &format_r_multiple_for_csv(t.r_multiple),
                );
                push_text_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    if t.has_missing_fee { "true" } else { "false" },
                );
                push_text_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    if t.has_missing_cost { "true" } else { "false" },
                );
                push_text_cell(&mut cells, &mut sanitized_cell_count, &tags_joined);
                push_text_cell(&mut cells, &mut sanitized_cell_count, note_text);

                writer
                    .write_record(&cells)
                    .map_err(|err| StorageError::Io(std::io::Error::other(err.to_string())))?;
                writer
                    .flush()
                    .map_err(|err| StorageError::Io(std::io::Error::other(err.to_string())))?;
                check_export_size_bound(writer.get_ref().len())?;
                row_count += 1;
            }
        }
        CsvExportDataset::Fills => {
            writer
                .write_record([
                    "fill_id",
                    "order_id",
                    "sequence",
                    "timestamp_utc",
                    "account_id",
                    "contract",
                    "side",
                    "quantity",
                    "price",
                    "commission",
                    "fee",
                    "import_batch_id",
                ])
                .map_err(|err| StorageError::Io(std::io::Error::other(err.to_string())))?;

            let fills_sql = if schema_version >= 3 {
                "SELECT f.id, f.fill_id, f.order_id, f.sequence, f.timestamp_utc,
                        f.account_id, f.contract, f.side, f.quantity, f.price,
                        f.commission, f.fee, f.import_batch_id, f.created_at_utc
                 FROM fills f
                 INNER JOIN instruments i ON i.symbol = f.contract
                 WHERE (?1 IS NULL OR f.account_id = ?1)
                   AND (?2 IS NULL OR f.contract = ?2 OR i.root_symbol = ?2)
                   AND (?3 IS NULL OR f.timestamp_secs > ?3
                        OR (f.timestamp_secs = ?3 AND f.timestamp_subsec_nanos >= ?4))
                   AND (?5 IS NULL OR f.timestamp_secs < ?5
                        OR (f.timestamp_secs = ?5 AND f.timestamp_subsec_nanos <= ?6))
                 ORDER BY f.timestamp_secs ASC,
                          f.timestamp_subsec_nanos ASC,
                          f.account_id ASC,
                          f.contract ASC,
                          CASE WHEN f.sequence IS NULL THEN 1 ELSE 0 END ASC,
                          f.sequence ASC,
                          f.fill_id ASC;"
            } else {
                "SELECT f.id, f.fill_id, f.order_id, f.sequence, f.timestamp_utc,
                        f.account_id, f.contract, f.side, f.quantity, f.price,
                        f.commission, f.fee, NULL AS import_batch_id, f.created_at_utc
                 FROM fills f
                 INNER JOIN instruments i ON i.symbol = f.contract
                 WHERE (?1 IS NULL OR f.account_id = ?1)
                   AND (?2 IS NULL OR f.contract = ?2 OR i.root_symbol = ?2)
                   AND (?3 IS NULL OR f.timestamp_secs > ?3
                        OR (f.timestamp_secs = ?3 AND f.timestamp_subsec_nanos >= ?4))
                   AND (?5 IS NULL OR f.timestamp_secs < ?5
                        OR (f.timestamp_secs = ?5 AND f.timestamp_subsec_nanos <= ?6))
                 ORDER BY f.timestamp_secs ASC,
                          f.timestamp_subsec_nanos ASC,
                          f.account_id ASC,
                          f.contract ASC,
                          CASE WHEN f.sequence IS NULL THEN 1 ELSE 0 END ASC,
                          f.sequence ASC,
                          f.fill_id ASC;"
            };

            let mut stmt = conn.prepare(fills_sql)?;
            let rows = stmt.query_map(
                params![
                    filter.account_id,
                    filter.instrument,
                    filter.from_secs,
                    filter.from_nanos,
                    filter.to_secs,
                    filter.to_nanos,
                ],
                read_fill_row,
            )?;

            let mut cells = Vec::with_capacity(12);
            for row in rows {
                let fill = row??;
                cells.clear();
                push_text_cell(&mut cells, &mut sanitized_cell_count, &fill.fill_id);
                push_text_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    fill.order_id.as_deref().unwrap_or(""),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    &fill.sequence.map(|s| s.to_string()).unwrap_or_default(),
                );
                push_text_cell(&mut cells, &mut sanitized_cell_count, &fill.timestamp_utc);
                push_text_cell(&mut cells, &mut sanitized_cell_count, &fill.account_id);
                push_text_cell(&mut cells, &mut sanitized_cell_count, &fill.contract);
                push_text_cell(&mut cells, &mut sanitized_cell_count, side_label(fill.side));
                push_numeric_cell(&mut cells, &mut sanitized_cell_count, &fill.quantity);
                push_numeric_cell(&mut cells, &mut sanitized_cell_count, &fill.price);
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    fill.commission.as_deref().unwrap_or(""),
                );
                push_numeric_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    fill.fee.as_deref().unwrap_or(""),
                );
                push_text_cell(
                    &mut cells,
                    &mut sanitized_cell_count,
                    fill.import_batch_id.as_deref().unwrap_or(""),
                );

                writer
                    .write_record(&cells)
                    .map_err(|err| StorageError::Io(std::io::Error::other(err.to_string())))?;
                writer
                    .flush()
                    .map_err(|err| StorageError::Io(std::io::Error::other(err.to_string())))?;
                check_export_size_bound(writer.get_ref().len())?;
                row_count += 1;
            }
        }
    }

    let bytes = writer
        .into_inner()
        .map_err(|err| StorageError::Io(std::io::Error::other(err.to_string())))?;
    check_export_size_bound(bytes.len())?;

    let size_bytes = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let sha256 = sha256_hex(&bytes);
    let csv_content = String::from_utf8(bytes).map_err(|err| StorageError::CorruptData {
        context: "csv_export",
        detail: format!("exported CSV is not valid UTF-8: {err}"),
    })?;

    let ts = compact_utc_for_filename(&current_utc_timestamp_string());
    let suggested_file_name = format!(
        "filljournal-{}-v{schema_version}-{ts}.csv",
        query.dataset.as_str()
    );

    Ok(CsvExportResult {
        dataset: query.dataset,
        suggested_file_name,
        schema_version,
        row_count,
        sanitized_cell_count,
        size_bytes,
        sha256,
        csv_content,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formula_neutralization_catches_all_spreadsheet_triggers() {
        let dangerous = [
            "=SUM(A1:A2)",
            "=cmd|'/C calc'!A0",
            "+1+1",
            "-2+3+cmd|'/C calc'!A0",
            "@SUM(1+1)*cmd|'/C calc'!A0",
            "\t=1+1",
            "\r=1+1",
            "\n=1+1",
            "   =HYPERLINK(\"https://example.test\",\"click\")",
            "\u{FEFF}=1+1",
            "\u{200B}+1+1",
            "-100",
        ];
        for payload in dangerous {
            assert!(
                needs_formula_neutralization(payload),
                "expected neutralization for {payload:?}"
            );
            let (sanitized, changed) = sanitize_csv_text_cell(payload);
            assert!(changed, "expected changed=true for {payload:?}");
            assert!(
                sanitized.starts_with('\''),
                "expected leading quote for {payload:?}, got {sanitized:?}"
            );
            assert_eq!(&sanitized[1..], payload);
        }

        let safe = [
            "",
            "Breakout trade",
            "DEMO-A",
            "4200.25",
            "2026-01-05T14:30:00Z",
            "Note with = inside middle",
            "A + B - C @ home",
        ];
        for text in safe {
            assert!(
                !needs_formula_neutralization(text),
                "expected safe text for {text:?}"
            );
            let (sanitized, changed) = sanitize_csv_text_cell(text);
            assert!(!changed);
            assert_eq!(sanitized.as_ref(), text);
        }
    }

    #[test]
    fn numeric_cell_preserves_strict_negative_decimals_but_neutralizes_formulas() {
        for exact in ["0", "42.5", "-43.25", "-0.000125", "1000000"] {
            assert!(is_strict_signed_decimal(exact));
            let (cell, changed) = sanitize_csv_numeric_cell(exact);
            assert!(!changed);
            assert_eq!(cell.as_ref(), exact);
        }
        for formula in ["-2+3", "-1e5", "=1+1", "+5", "- 43.25", "-43.25+cmd|..."] {
            assert!(!is_strict_signed_decimal(formula));
            let (cell, changed) = sanitize_csv_numeric_cell(formula);
            assert!(changed);
            assert!(cell.starts_with('\''));
        }
    }
}
