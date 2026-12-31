use std::collections::BTreeMap;

use filljournal_calc::{CalculationOutput, Side};
use serde::{Deserialize, Serialize};

use crate::datetime::{DstFoldChoice, DstResolutionChoice, DstTransitionOption, TimezoneCandidate};
use crate::mapping::{CsvFormatConfig, RowMode};

/// Default number of sample data rows returned by CSV source inspection.
pub const DEFAULT_INSPECT_SAMPLE_ROWS: usize = 5;

/// Maximum number of sample data rows that may be requested during CSV source
/// inspection.
pub const MAX_INSPECT_SAMPLE_ROWS: usize = 20;

/// Options controlling read-only CSV header and sample row inspection.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CsvInspectOptions {
    #[serde(default)]
    pub csv: CsvFormatConfig,
    #[serde(default)]
    pub max_sample_rows: Option<usize>,
    #[serde(default)]
    pub max_file_bytes: Option<u64>,
}

/// A single parsed sample data row returned by CSV source inspection together
/// with its exact 1-based physical CSV line number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CsvSampleRow {
    pub line_number: u64,
    pub values: Vec<String>,
}

/// Read-only inspection summary of CSV columns and sample rows used by the
/// column-mapping UI before previewing or saving a mapping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CsvInspectResult {
    pub source_label: String,
    pub file_size_bytes: u64,
    pub max_file_bytes: u64,
    pub delimiter: String,
    pub has_header: bool,
    pub header_line_number: Option<u64>,
    pub headers: Vec<String>,
    pub duplicate_headers: Vec<String>,
    pub column_count: usize,
    pub sample_rows: Vec<CsvSampleRow>,
    pub sample_issues: Vec<RowIssue>,
    pub detected_delimiter_hint: Option<String>,
}

fn default_true() -> bool {
    true
}

/// Interactive preview options and user answers to timezone / DST transition
/// questions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreviewOptions {
    /// Fallback account ID used when the CSV omits an account column or leaves
    /// an account cell empty.
    #[serde(default)]
    pub default_account_id: Option<String>,
    /// Fallback contract symbol used when the CSV omits a contract column or
    /// leaves a contract cell empty.
    #[serde(default)]
    pub default_contract: Option<String>,
    /// Explicit IANA timezone (e.g. `"America/New_York"`, `"UTC"`) or fixed
    /// numeric offset (e.g. `"+02:00"`) answering a missing-timezone prompt or
    /// overriding naive timestamp interpretation.
    #[serde(default)]
    pub timezone_override: Option<String>,
    /// User answers mapping uppercase ambiguous timezone abbreviations (for
    /// example `"CST"`, `"EST"`, `"IST"`) to an explicit IANA timezone or fixed
    /// numeric offset.
    #[serde(default)]
    pub abbreviation_resolutions: BTreeMap<String, String>,
    /// Per-question user answers for DST fall-back fold and spring-forward gap
    /// transitions, keyed by `ImportQuestion` `question_id`.
    #[serde(default)]
    pub dst_resolutions: BTreeMap<String, DstResolutionChoice>,
    /// Optional bulk answer explicitly chosen by the user for all DST fall-back
    /// folds in this preview.
    #[serde(default)]
    pub default_dst_fold_choice: Option<DstFoldChoice>,
    /// Optional CSV file size limit override in bytes (defaults to
    /// [`crate::DEFAULT_MAX_CSV_BYTES`], bounded by
    /// [`crate::MAX_CONFIGURABLE_CSV_BYTES`]).
    #[serde(default)]
    pub max_file_bytes: Option<u64>,
    /// Whether to run an in-memory read-only `filljournal-calc` simulation over
    /// existing + candidate fills when contract specifications are available.
    #[serde(default = "default_true")]
    pub include_calc_simulation: bool,
}

impl Default for ImportPreviewOptions {
    fn default() -> Self {
        Self {
            default_account_id: None,
            default_contract: None,
            timezone_override: None,
            abbreviation_resolutions: BTreeMap::new(),
            dst_resolutions: BTreeMap::new(),
            default_dst_fold_choice: None,
            max_file_bytes: None,
            include_calc_simulation: true,
        }
    }
}

/// Classification of a single generated execution with respect to duplicate
/// detection per `(account_id, contract, fill_id)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum DuplicateStatus {
    /// Execution does not exist in the database for this account/contract and
    /// has not appeared earlier in this CSV file.
    New,
    /// Execution identifier already exists in the database for the same
    /// `(account_id, contract, fill_id)`.
    ExistingInDatabase,
    /// Execution identifier appeared earlier in this same CSV file for the same
    /// `(account_id, contract, fill_id)`.
    #[serde(rename_all = "camelCase")]
    DuplicateInFile { first_line_number: u64 },
}

impl DuplicateStatus {
    pub const fn is_new(&self) -> bool {
        matches!(self, Self::New)
    }

    pub const fn is_existing_in_database(&self) -> bool {
        matches!(self, Self::ExistingInDatabase)
    }

    pub const fn is_duplicate_in_file(&self) -> bool {
        matches!(self, Self::DuplicateInFile { .. })
    }
}

/// Origin of a normalized execution preview row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExecutionOrigin {
    /// Direct execution fill row.
    Execution,
    /// Opening leg synthesized from a completed trade row.
    TradeEntry,
    /// Closing leg synthesized from a completed trade row.
    TradeExit,
}

/// A single normalized execution fill produced during CSV import preview.
///
/// All numeric fields (`quantity`, `price`, `commission`, `fee`) remain exact
/// base-10 decimal strings (`TEXT`), never floating-point numbers. Missing
/// commissions or fees remain `None` (never coerced to zero).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewExecution {
    pub source_line_number: u64,
    pub origin: ExecutionOrigin,
    pub fill_id: String,
    pub order_id: Option<String>,
    pub sequence: Option<u64>,
    pub timestamp_utc: String,
    pub account_id: String,
    pub contract: String,
    pub side: Side,
    pub quantity: String,
    pub price: String,
    pub commission: Option<String>,
    pub fee: Option<String>,
    pub duplicate_status: DuplicateStatus,
}

/// Field-level validation error reported on an invalid CSV row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowIssue {
    pub line_number: u64,
    pub field: String,
    pub raw_value: Option<String>,
    pub message: String,
}

/// Overall preview classification for a single physical CSV data row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PreviewRowStatus {
    /// Row parsed cleanly and every generated execution is new.
    New,
    /// Row parsed cleanly and every generated execution is a duplicate.
    Duplicate,
    /// Completed trade row where one generated leg is new and the other is a duplicate.
    PartialDuplicate,
    /// Row failed validation or CSV decoding; see `issues` with `line_number`.
    Invalid,
    /// Row requires user input for an ambiguous timezone or DST transition.
    NeedsUserInput,
}

/// Row-by-row preview item preserving the exact 1-based physical line number
/// in the CSV file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewRow {
    pub line_number: u64,
    pub status: PreviewRowStatus,
    pub executions: Vec<PreviewExecution>,
    pub issues: Vec<RowIssue>,
    pub question_ids: Vec<String>,
}

/// Structured question asking the user to resolve an ambiguous timezone or
/// daylight-saving transition before import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ImportQuestion {
    /// One or more CSV rows contain naive timestamps without an explicit offset
    /// or configured timezone.
    #[serde(rename_all = "camelCase")]
    MissingTimezone {
        question_id: String,
        affected_line_numbers: Vec<u64>,
        sample_values: Vec<String>,
        prompt: String,
        suggested_timezones: Vec<TimezoneCandidate>,
    },
    /// One or more CSV rows contain an ambiguous timezone abbreviation such as
    /// `"CST"`, `"EST"`, or `"IST"`.
    #[serde(rename_all = "camelCase")]
    AmbiguousTimezoneAbbreviation {
        question_id: String,
        abbreviation: String,
        affected_line_numbers: Vec<u64>,
        sample_values: Vec<String>,
        prompt: String,
        candidates: Vec<TimezoneCandidate>,
    },
    /// A row's local timestamp falls inside a DST fall-back fold (occurred twice).
    #[serde(rename_all = "camelCase")]
    AmbiguousDstTransition {
        question_id: String,
        line_number: u64,
        field: String,
        timezone: String,
        raw_value: String,
        prompt: String,
        options: Vec<DstTransitionOption>,
    },
    /// A row's local timestamp falls inside a DST spring-forward gap (never existed).
    #[serde(rename_all = "camelCase")]
    NonExistentDstTransition {
        question_id: String,
        line_number: u64,
        field: String,
        timezone: String,
        raw_value: String,
        prompt: String,
        options: Vec<DstTransitionOption>,
    },
}

impl ImportQuestion {
    pub fn question_id(&self) -> &str {
        match self {
            Self::MissingTimezone { question_id, .. }
            | Self::AmbiguousTimezoneAbbreviation { question_id, .. }
            | Self::AmbiguousDstTransition { question_id, .. }
            | Self::NonExistentDstTransition { question_id, .. } => question_id,
        }
    }
}

/// Per-account preview counters computed strictly in Rust.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountPreviewSummary {
    pub account_id: String,
    pub exists_in_database: bool,
    pub new_executions: usize,
    pub duplicate_in_database_executions: usize,
    pub duplicate_in_file_executions: usize,
    pub contracts: Vec<String>,
}

/// Aggregate preview counters computed strictly in Rust so the UI never runs a
/// parallel calculation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreviewSummary {
    pub total_data_rows: usize,
    pub new_rows: usize,
    pub duplicate_rows: usize,
    pub partial_duplicate_rows: usize,
    pub invalid_rows: usize,
    pub needs_user_input_rows: usize,
    pub total_generated_executions: usize,
    pub new_executions: usize,
    pub duplicate_in_database_executions: usize,
    pub duplicate_in_file_executions: usize,
    pub pending_question_count: usize,
    pub missing_accounts: Vec<String>,
    pub missing_instruments: Vec<String>,
}

/// Read-only simulated post-import calculation outcome produced strictly by
/// `filljournal-calc` in memory (never written to SQLite).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum PreviewSimulation {
    /// Simulation ran in memory over existing account fills + new candidate fills.
    #[serde(rename_all = "camelCase")]
    Calculated {
        affected_accounts: Vec<String>,
        existing_fill_count: usize,
        new_fill_count: usize,
        output: Box<CalculationOutput>,
    },
    /// Simulation was skipped (for example disabled, no new fills, or
    /// unregistered contract specifications).
    #[serde(rename_all = "camelCase")]
    Skipped {
        reason: String,
        missing_instruments: Vec<String>,
    },
    /// Simulation could not complete due to a `filljournal-calc` validation
    /// error (for example conflicting sort keys).
    #[serde(rename_all = "camelCase")]
    Failed { error: String },
}

/// Complete deterministic output of a read-only CSV import preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreviewResult {
    pub importer_id: String,
    pub mapping_id: String,
    pub mapping_name: String,
    pub row_mode: RowMode,
    pub source_label: String,
    /// Deterministic SHA-256 hex digest of the exact bounded raw CSV bytes read
    /// during preview.
    pub source_sha256: String,
    /// Deterministic SHA-256 hex digest of the persisted database state seen
    /// inside the read-only preview snapshot (`Some` when backed by SQLite,
    /// `None` for standalone in-memory previews).
    #[serde(default)]
    pub database_state_fingerprint: Option<String>,
    /// Deterministic SHA-256 hex digest binding the mapping profile, raw CSV
    /// input, database state fingerprint, summary, pending questions, row
    /// classifications, and candidate executions produced by this preview.
    pub decision_fingerprint: String,
    pub file_size_bytes: u64,
    pub max_file_bytes: u64,
    pub headers: Vec<String>,
    pub warnings: Vec<String>,
    /// True when there are zero pending user questions, zero invalid rows,
    /// zero missing accounts or instruments, no calculation simulation failure,
    /// and at least one new execution ready to import.
    pub ready_to_import: bool,
    pub summary: ImportPreviewSummary,
    pub account_summaries: Vec<AccountPreviewSummary>,
    pub questions: Vec<ImportQuestion>,
    pub rows: Vec<PreviewRow>,
    pub candidate_fills: Vec<PreviewExecution>,
    pub simulation: PreviewSimulation,
}
