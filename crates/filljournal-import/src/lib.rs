//! Common Rust importer interface, declarative JSON column mappings, and
//! read-only CSV import preview for FillJournal (Phase 8).
//!
//! Design invariants:
//! - Preview NEVER writes to the database.
//! - Every numeric value is parsed directly into exact base-10 [`filljournal_calc::Decimal`]
//!   and represented as an exact base-10 string (`TEXT`), never `f32`/`f64`/`REAL`.
//! - Invalid rows are always reported with their exact 1-based physical CSV line number.
//! - Ambiguous time zones (missing timezone on naive timestamps or ambiguous
//!   abbreviations such as `CST`, `EST`, `IST`) and daylight-saving transitions
//!   (fall-back folds and spring-forward gaps) are explicitly asked from the user.
//! - Duplicate detection is strictly scoped per account `(account_id, contract, fill_id)`:
//!   the same identifier on two different accounts is never treated as a duplicate.
//! - File size limits are enforced before loading unbounded bytes into memory.
//! - Optional trade/position/P&L preview simulation delegates strictly to
//!   [`filljournal_calc`] with zero parallel calculation in the UI.

mod csv_importer;
mod datetime;
mod decimal;
mod error;
mod mapping;
mod preview;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use filljournal_calc::{ContractSpec, Fill};

pub use csv_importer::{inspect_csv_source, CsvImporter};
pub use datetime::{
    common_timezone_candidates, lookup_ambiguous_abbreviation, parse_fixed_utc_offset,
    parse_unambiguous_timezone, DstFoldChoice, DstResolutionChoice, DstTransitionOption,
    TimezoneCandidate,
};
pub use decimal::{
    canonical_decimal_string, normalized_decimal_identity_string, parse_localized_decimal,
    split_completed_trade_cost, DecimalFieldKind,
};
pub use error::ImportError;
pub use mapping::{
    builtin_csv_mappings, builtin_mapping_descriptors, get_builtin_csv_mapping,
    is_builtin_mapping_id, ColumnRef, CompletedTradeColumns, CompletedTradeCostAllocation,
    CostSignConvention, CsvFormatConfig, CsvMappingProfile, DecimalSeparator,
    DirectionValuesConfig, ExecutionColumns, MappingDefaults, MappingDescriptor,
    NumberFormatConfig, RowMappingSpec, RowMode, SideValuesConfig, ThousandsSeparator,
    TimestampConfig, TimezoneConfig, MAPPING_SCHEMA_VERSION, MAX_MAPPING_ID_LEN,
};
pub use preview::{
    AccountPreviewSummary, CsvInspectOptions, CsvInspectResult, CsvSampleRow, DuplicateStatus,
    ExecutionOrigin, ImportPreviewOptions, ImportPreviewResult, ImportPreviewSummary,
    ImportQuestion, PreviewExecution, PreviewRow, PreviewRowStatus, PreviewSimulation, RowIssue,
    DEFAULT_INSPECT_SAMPLE_ROWS, MAX_INSPECT_SAMPLE_ROWS,
};

/// Default CSV file size limit (`10 MiB`).
pub const DEFAULT_MAX_CSV_BYTES: u64 = 10 * 1024 * 1024;

/// Maximum configurable CSV file size limit (`100 MiB`).
pub const MAX_CONFIGURABLE_CSV_BYTES: u64 = 100 * 1024 * 1024;

/// Maximum execution sequence number supported across SQLite and JavaScript IPC
/// (`2^53 - 1`, IEEE-754 `Number.MAX_SAFE_INTEGER`).
pub const MAX_SAFE_SEQUENCE: u64 = (1_u64 << 53) - 1;

/// Input source supplied to an [`Importer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportInput<'a> {
    /// Local file path read with bounded size-limit enforcement before allocation.
    FilePath(&'a Path),
    /// In-memory bytes (for example pasted CSV text or uploaded file bytes),
    /// still strictly subject to the size limit.
    Bytes { label: &'a str, bytes: &'a [u8] },
}

/// Read-only journal lookup contract used during import preview for per-account
/// duplicate detection and optional in-memory `filljournal-calc` simulation.
///
/// Implementations must never write to or mutate persisted storage.
pub trait JournalLookup {
    /// Returns true if a fill with `(account_id, contract, fill_id)` already
    /// exists in the journal.
    fn fill_exists(
        &self,
        account_id: &str,
        contract: &str,
        fill_id: &str,
    ) -> Result<bool, ImportError>;

    /// Returns true if `account_id` exists in the journal.
    fn account_exists(&self, account_id: &str) -> Result<bool, ImportError> {
        let _ = account_id;
        Ok(false)
    }

    /// Returns the stored [`ContractSpec`] for `symbol`, if registered.
    fn contract_spec(&self, symbol: &str) -> Result<Option<ContractSpec>, ImportError> {
        let _ = symbol;
        Ok(None)
    }

    /// Loads existing fills for `account_id` in read-only mode so preview can
    /// optionally simulate post-import trades/positions via `filljournal-calc`.
    fn existing_fills_for_account(&self, account_id: &str) -> Result<Vec<Fill>, ImportError> {
        let _ = account_id;
        Ok(Vec::new())
    }

    /// Returns a deterministic SHA-256 fingerprint of the current persisted
    /// database state observed in the active read snapshot, if backed by
    /// storage. Used by import confirmation to verify that the database has
    /// not changed between preview and confirmation.
    fn database_state_fingerprint(&self) -> Result<Option<String>, ImportError> {
        Ok(None)
    }
}

/// Common Rust interface implemented by FillJournal importers.
///
/// Phase 8 provides strictly read-only preview inspection showing what an
/// import would do without writing to the database.
pub trait Importer {
    /// Declarative importer configuration / mapping profile.
    type Config;

    /// Stable machine-readable importer identifier (for example `"csv"`).
    fn importer_id(&self) -> &'static str;

    /// Human-readable importer display name.
    fn display_name(&self) -> &'static str;

    /// Reads and validates `input` using `config` and `options`, checks
    /// duplicates per account against `lookup`, and returns a deterministic
    /// preview result without mutating persisted state.
    fn preview(
        &self,
        input: ImportInput<'_>,
        config: &Self::Config,
        options: &ImportPreviewOptions,
        lookup: &dyn JournalLookup,
    ) -> Result<ImportPreviewResult, ImportError>;
}

/// Standalone in-memory [`JournalLookup`] implementation for unit tests and
/// headless previews without SQLite.
#[derive(Debug, Default, Clone)]
pub struct InMemoryLookup {
    pub accounts: BTreeSet<String>,
    pub contracts: BTreeMap<String, ContractSpec>,
    pub existing_fills: BTreeSet<(String, String, String)>,
    pub fills_by_account: BTreeMap<String, Vec<Fill>>,
}

impl InMemoryLookup {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_account(&mut self, account_id: impl Into<String>) {
        self.accounts.insert(account_id.into());
    }

    pub fn add_contract(&mut self, spec: ContractSpec) {
        self.contracts.insert(spec.contract.clone(), spec);
    }

    pub fn add_existing_fill_key(
        &mut self,
        account_id: impl Into<String>,
        contract: impl Into<String>,
        fill_id: impl Into<String>,
    ) {
        self.existing_fills
            .insert((account_id.into(), contract.into(), fill_id.into()));
    }

    pub fn add_existing_fill(&mut self, fill: Fill) {
        self.existing_fills.insert((
            fill.account_id.clone(),
            fill.contract.clone(),
            fill.fill_id.clone(),
        ));
        self.fills_by_account
            .entry(fill.account_id.clone())
            .or_default()
            .push(fill);
    }
}

impl JournalLookup for InMemoryLookup {
    fn fill_exists(
        &self,
        account_id: &str,
        contract: &str,
        fill_id: &str,
    ) -> Result<bool, ImportError> {
        Ok(self.existing_fills.contains(&(
            account_id.to_string(),
            contract.to_string(),
            fill_id.to_string(),
        )))
    }

    fn account_exists(&self, account_id: &str) -> Result<bool, ImportError> {
        Ok(self.accounts.contains(account_id))
    }

    fn contract_spec(&self, symbol: &str) -> Result<Option<ContractSpec>, ImportError> {
        Ok(self.contracts.get(symbol).cloned())
    }

    fn existing_fills_for_account(&self, account_id: &str) -> Result<Vec<Fill>, ImportError> {
        Ok(self
            .fills_by_account
            .get(account_id)
            .cloned()
            .unwrap_or_default())
    }
}
