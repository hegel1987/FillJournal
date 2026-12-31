//! Local SQLite storage, versioned migrations, account and instrument
//! management, and trade recalculation for FillJournal.
//!
//! Design invariants:
//! - Reduced SQLite schema using `STRICT` tables, `PRAGMA journal_mode = WAL`,
//!   and `PRAGMA foreign_keys = ON`.
//! - Forward-only versioned migrations executed atomically inside
//!   `BEGIN IMMEDIATE` transactions with SHA-256 checksums and
//!   `PRAGMA user_version` tracking.
//! - Existing databases are inspected in `SQLITE_OPEN_READ_ONLY` mode before
//!   opening read-write so a database created by a newer schema version or an
//!   unrelated application is never overwritten or modified.
//! - Every decimal value (prices, quantities, multipliers, tick sizes, costs,
//!   P&L, risks, R-multiples) is stored as an exact base-10 `TEXT` string,
//!   never as `REAL`.
//! - All trade, position, P&L, cost allocation, R-multiple, and summary
//!   recalculations delegate strictly to [`filljournal_calc`].

mod backup;
mod demo;
mod error;
mod export;
mod migrations;
mod models;
mod store;

pub use backup::{
    resolve_backups_dir, validate_managed_backup_id, BackupExportArtifact, BackupInspection,
    BackupReason, BackupRecord, BackupRestoreOptions, RestoreBackupResult,
    DEFAULT_MAX_BACKUP_BYTES, MANAGED_BACKUPS_DIR_NAME, MAX_CONFIGURABLE_BACKUP_BYTES,
    SQLITE_HEADER_MAGIC,
};
pub use demo::{
    build_demo_import_csv, demo_status_from_open_demo_store, detect_demo_seed, empty_demo_status,
    execute_demo_auxiliary_cleanup, execute_demo_database_cleanup, inspect_inactive_demo_status,
    preflight_remove_demo_workspace, remove_demo_workspace, resolve_demo_db_path, resolve_demo_dir,
    seed_demo_store, verify_demo_workspace_isolated, DemoModeStatus, DemoModeTransitionResult,
    RemoveDemoDataResult, VerifiedDemoCleanupPlan, WorkspaceMode, DEFAULT_DEMO_SEED,
    DEMO_DB_FILENAME, DEMO_WORKSPACE_DIR_NAME,
};
pub use error::StorageError;
pub use export::{
    is_strict_signed_decimal, needs_formula_neutralization, sanitize_csv_numeric_cell,
    sanitize_csv_text_cell, CsvExportDataset, CsvExportQuery, CsvExportResult,
    MAX_CSV_EXPORT_BYTES,
};
pub use migrations::{
    sha256_hex, AppliedMigration, Migration, BUILTIN_MIGRATIONS, CURRENT_SCHEMA_VERSION,
    FILLJOURNAL_APPLICATION_ID,
};
pub use models::{
    AccountKind, AccountRecord, AssetClass, CreateAccountInput, CreateInstrumentInput,
    CreateTagInput, ImportBatchAccountSummary, ImportBatchRecord, ImportBatchStatus,
    ImportCommitResult, ImportCommitStatus, ImportConfirmationExpectation, InstrumentRecord,
    JournalInfo, NewFillInput, RenameTagInput, SaveImportMappingInput, SetTradeNoteInput,
    SortDirection, StoredFill, StoredImportMapping, StoredTradeRisk, TagFilterMode, TagRecord,
    TagSummary, TradeAnnotations, TradeIdentity, TradeLogEntry, TradeLogPage, TradeLogQuery,
    TradeNoteRecord, TradeReportQuery, TradeRiskAnchor, TradeRiskInput, TradeSortField,
    TradeTagMutationInput, UndoImportBatchResult, UpdateAccountInput, UpdateInstrumentInput,
    DEFAULT_TRADE_LOG_PAGE_SIZE, MAX_SAFE_SEQUENCE, MAX_TAG_NAME_CHARS, MAX_TRADE_LOG_PAGE_SIZE,
    MAX_TRADE_NOTE_BYTES,
};
pub use store::JournalStore;
