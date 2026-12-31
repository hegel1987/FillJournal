use std::fmt;

use filljournal_calc::{DecimalParseError, LedgerError, TimestampError};
use filljournal_import::ImportError;

use crate::models::TradeIdentity;

/// Errors returned by [`crate::JournalStore`] and schema migration routines.
#[derive(Debug)]
pub enum StorageError {
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
    UnsupportedNewerSchemaVersion {
        found: u64,
        max_supported: u32,
    },
    UnrecognizedDatabase {
        reason: String,
    },
    CorruptMigrationState {
        detail: String,
    },
    MigrationChecksumMismatch {
        version: u32,
        expected: String,
        actual: String,
    },
    MigrationFailed {
        version: u32,
        name: String,
        source: rusqlite::Error,
    },
    InvalidMigrationDefinition {
        detail: String,
    },
    PragmaVerificationFailed {
        pragma: &'static str,
        expected: String,
        actual: String,
    },
    IntegrityCheckFailed {
        detail: String,
    },
    Validation {
        field: &'static str,
        detail: String,
    },
    DecimalParse {
        field: &'static str,
        source: DecimalParseError,
    },
    TimestampParse {
        field: &'static str,
        source: TimestampError,
    },
    DuplicateAccount {
        account_id: String,
    },
    AccountNotFound {
        account_id: String,
    },
    AccountHasFills {
        account_id: String,
    },
    DuplicateInstrument {
        symbol: String,
    },
    InstrumentNotFound {
        symbol: String,
    },
    InstrumentHasFills {
        symbol: String,
    },
    InstrumentCurrencyConflict {
        symbol: String,
        existing_currency: String,
        requested_currency: String,
        conflicting_risk_count: u64,
    },
    DuplicateFill {
        account_id: String,
        contract: String,
        fill_id: String,
    },
    FillNotFound {
        fill_row_id: i64,
    },
    TradeNotFound {
        trade_id: String,
        account_id: String,
    },
    TradeIdentityMismatch {
        expected: Box<TradeIdentity>,
        actual: Box<TradeIdentity>,
    },
    TradeAccountMismatch {
        trade_id: String,
        expected_account_id: String,
        actual_account_id: String,
    },
    TradeRiskNotFound {
        trade_id: String,
    },
    DuplicateTag {
        name: String,
    },
    TagNotFound {
        tag_id: i64,
    },
    TradeNoteNotFound {
        trade_id: String,
    },
    ImportMappingNotFound {
        mapping_id: String,
    },
    BuiltinImportMappingImmutable {
        mapping_id: String,
    },
    DatabaseStateChanged {
        expected: String,
        actual: String,
    },
    ImportInputChanged {
        expected: String,
        actual: String,
    },
    PreviewDecisionMismatch {
        expected: String,
        actual: String,
    },
    ImportBlockedByPendingQuestions {
        count: usize,
    },
    ImportBlockedByInvalidRows {
        count: usize,
        first_line_number: u64,
    },
    ImportBlockedByMissingAccounts {
        accounts: Vec<String>,
    },
    ImportBlockedByMissingInstruments {
        instruments: Vec<String>,
    },
    ImportBatchNotFound {
        batch_id: String,
    },
    ImportBatchAlreadyUndone {
        batch_id: String,
    },
    Import(ImportError),
    BackupFileTooLarge {
        actual_bytes: u64,
        max_bytes: u64,
    },
    BackupDestinationExists {
        path: String,
    },
    InvalidBackupSizeLimit {
        detail: String,
    },
    InvalidBackupFile {
        reason: String,
    },
    BackupSchemaMismatch {
        detail: String,
    },
    BackupNotFound {
        backup_id: String,
    },
    InvalidBackupId {
        backup_id: String,
        detail: String,
    },
    ReadOnlyDatabase {
        operation: &'static str,
    },
    CsvExportTooLarge {
        actual_bytes: u64,
        max_bytes: u64,
    },
    ForeignKeyViolation {
        detail: String,
    },
    Calculation(LedgerError),
    CorruptData {
        context: &'static str,
        detail: String,
    },
}

impl StorageError {
    /// Returns a stable machine-readable error code suitable for versioned IPC.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io(_) => "IO_ERROR",
            Self::Sqlite(_) => "SQLITE_ERROR",
            Self::UnsupportedNewerSchemaVersion { .. } => "UNSUPPORTED_NEWER_SCHEMA_VERSION",
            Self::UnrecognizedDatabase { .. } => "UNRECOGNIZED_DATABASE",
            Self::CorruptMigrationState { .. } => "CORRUPT_MIGRATION_STATE",
            Self::MigrationChecksumMismatch { .. } => "MIGRATION_CHECKSUM_MISMATCH",
            Self::MigrationFailed { .. } => "MIGRATION_FAILED",
            Self::InvalidMigrationDefinition { .. } => "INVALID_MIGRATION_DEFINITION",
            Self::PragmaVerificationFailed { .. } => "PRAGMA_VERIFICATION_FAILED",
            Self::IntegrityCheckFailed { .. } => "INTEGRITY_CHECK_FAILED",
            Self::Validation { .. } => "VALIDATION_ERROR",
            Self::DecimalParse { .. } => "DECIMAL_PARSE_ERROR",
            Self::TimestampParse { .. } => "TIMESTAMP_PARSE_ERROR",
            Self::DuplicateAccount { .. } => "DUPLICATE_ACCOUNT",
            Self::AccountNotFound { .. } => "ACCOUNT_NOT_FOUND",
            Self::AccountHasFills { .. } => "ACCOUNT_HAS_FILLS",
            Self::DuplicateInstrument { .. } => "DUPLICATE_INSTRUMENT",
            Self::InstrumentNotFound { .. } => "INSTRUMENT_NOT_FOUND",
            Self::InstrumentHasFills { .. } => "INSTRUMENT_HAS_FILLS",
            Self::InstrumentCurrencyConflict { .. } => "INSTRUMENT_CURRENCY_CONFLICT",
            Self::DuplicateFill { .. } => "DUPLICATE_FILL",
            Self::FillNotFound { .. } => "FILL_NOT_FOUND",
            Self::TradeNotFound { .. } => "TRADE_NOT_FOUND",
            Self::TradeIdentityMismatch { .. } => "TRADE_IDENTITY_MISMATCH",
            Self::TradeAccountMismatch { .. } => "TRADE_ACCOUNT_MISMATCH",
            Self::TradeRiskNotFound { .. } => "TRADE_RISK_NOT_FOUND",
            Self::DuplicateTag { .. } => "DUPLICATE_TAG",
            Self::TagNotFound { .. } => "TAG_NOT_FOUND",
            Self::TradeNoteNotFound { .. } => "TRADE_NOTE_NOT_FOUND",
            Self::ImportMappingNotFound { .. } => "IMPORT_MAPPING_NOT_FOUND",
            Self::BuiltinImportMappingImmutable { .. } => "BUILTIN_IMPORT_MAPPING_IMMUTABLE",
            Self::DatabaseStateChanged { .. } => "DATABASE_STATE_CHANGED",
            Self::ImportInputChanged { .. } => "IMPORT_INPUT_CHANGED",
            Self::PreviewDecisionMismatch { .. } => "PREVIEW_DECISION_MISMATCH",
            Self::ImportBlockedByPendingQuestions { .. } => "IMPORT_BLOCKED_BY_PENDING_QUESTIONS",
            Self::ImportBlockedByInvalidRows { .. } => "IMPORT_BLOCKED_BY_INVALID_ROWS",
            Self::ImportBlockedByMissingAccounts { .. } => "IMPORT_BLOCKED_BY_MISSING_ACCOUNTS",
            Self::ImportBlockedByMissingInstruments { .. } => {
                "IMPORT_BLOCKED_BY_MISSING_INSTRUMENTS"
            }
            Self::ImportBatchNotFound { .. } => "IMPORT_BATCH_NOT_FOUND",
            Self::ImportBatchAlreadyUndone { .. } => "IMPORT_BATCH_ALREADY_UNDONE",
            Self::Import(err) => err.code(),
            Self::BackupFileTooLarge { .. } => "BACKUP_FILE_TOO_LARGE",
            Self::BackupDestinationExists { .. } => "BACKUP_DESTINATION_EXISTS",
            Self::InvalidBackupSizeLimit { .. } => "INVALID_BACKUP_SIZE_LIMIT",
            Self::InvalidBackupFile { .. } => "INVALID_BACKUP_FILE",
            Self::BackupSchemaMismatch { .. } => "BACKUP_SCHEMA_MISMATCH",
            Self::BackupNotFound { .. } => "BACKUP_NOT_FOUND",
            Self::InvalidBackupId { .. } => "INVALID_BACKUP_ID",
            Self::ReadOnlyDatabase { .. } => "READ_ONLY_DATABASE",
            Self::CsvExportTooLarge { .. } => "CSV_EXPORT_TOO_LARGE",
            Self::ForeignKeyViolation { .. } => "FOREIGN_KEY_VIOLATION",
            Self::Calculation(_) => "CALCULATION_ERROR",
            Self::CorruptData { .. } => "CORRUPT_DATA",
        }
    }
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "filesystem I/O error: {err}"),
            Self::Sqlite(err) => write!(f, "SQLite error: {err}"),
            Self::UnsupportedNewerSchemaVersion {
                found,
                max_supported,
            } => write!(
                f,
                "database schema version {found} is newer than this application supports (max v{max_supported}); refusing to open or overwrite"
            ),
            Self::UnrecognizedDatabase { reason } => {
                write!(f, "unrecognized SQLite database: {reason}")
            }
            Self::CorruptMigrationState { detail } => {
                write!(f, "inconsistent schema migration state: {detail}")
            }
            Self::MigrationChecksumMismatch {
                version,
                expected,
                actual,
            } => write!(
                f,
                "schema migration v{version} checksum mismatch (expected {expected}, found {actual})"
            ),
            Self::MigrationFailed {
                version,
                name,
                source,
            } => write!(
                f,
                "schema migration v{version} ('{name}') failed and was rolled back: {source}"
            ),
            Self::InvalidMigrationDefinition { detail } => {
                write!(f, "invalid migration definition: {detail}")
            }
            Self::PragmaVerificationFailed {
                pragma,
                expected,
                actual,
            } => write!(
                f,
                "SQLite PRAGMA {pragma} verification failed (expected '{expected}', got '{actual}')"
            ),
            Self::IntegrityCheckFailed { detail } => {
                write!(f, "SQLite integrity check failed: {detail}")
            }
            Self::Validation { field, detail } => {
                write!(f, "validation error on '{field}': {detail}")
            }
            Self::DecimalParse { field, source } => {
                write!(f, "invalid decimal on '{field}': {source}")
            }
            Self::TimestampParse { field, source } => {
                write!(f, "invalid UTC timestamp on '{field}': {source}")
            }
            Self::DuplicateAccount { account_id } => {
                write!(f, "account '{account_id}' already exists")
            }
            Self::AccountNotFound { account_id } => {
                write!(f, "account '{account_id}' was not found")
            }
            Self::AccountHasFills { account_id } => {
                write!(
                    f,
                    "cannot delete account '{account_id}' because fills reference it"
                )
            }
            Self::DuplicateInstrument { symbol } => {
                write!(f, "instrument '{symbol}' already exists")
            }
            Self::InstrumentNotFound { symbol } => {
                write!(f, "instrument '{symbol}' was not found")
            }
            Self::InstrumentHasFills { symbol } => {
                write!(
                    f,
                    "cannot delete instrument '{symbol}' because fills reference it"
                )
            }
            Self::InstrumentCurrencyConflict {
                symbol,
                existing_currency,
                requested_currency,
                conflicting_risk_count,
            } => write!(
                f,
                "cannot change instrument '{symbol}' currency from '{existing_currency}' to '{requested_currency}' while {conflicting_risk_count} stored trade risk(s) use a different currency"
            ),
            Self::DuplicateFill {
                account_id,
                contract,
                fill_id,
            } => write!(
                f,
                "fill '{fill_id}' already exists for ({account_id}, {contract})"
            ),
            Self::FillNotFound { fill_row_id } => {
                write!(f, "fill row {fill_row_id} was not found")
            }
            Self::TradeNotFound {
                trade_id,
                account_id,
            } => {
                if account_id.is_empty() {
                    write!(f, "trade '{trade_id}' was not found")
                } else {
                    write!(
                        f,
                        "trade '{trade_id}' was not found for account '{account_id}'"
                    )
                }
            }
            Self::TradeIdentityMismatch { expected, actual } => write!(
                f,
                "trade opening identity changed: expected {expected}, found {actual}"
            ),
            Self::TradeAccountMismatch {
                trade_id,
                expected_account_id,
                actual_account_id,
            } => write!(
                f,
                "trade '{trade_id}' belongs to account '{expected_account_id}', not '{actual_account_id}'"
            ),
            Self::TradeRiskNotFound { trade_id } => {
                write!(f, "trade risk for trade '{trade_id}' was not found")
            }
            Self::DuplicateTag { name } => {
                write!(f, "tag '{name}' already exists")
            }
            Self::TagNotFound { tag_id } => {
                write!(f, "tag {tag_id} was not found")
            }
            Self::TradeNoteNotFound { trade_id } => {
                write!(f, "trade note for trade '{trade_id}' was not found")
            }
            Self::ImportMappingNotFound { mapping_id } => {
                write!(f, "import mapping '{mapping_id}' was not found")
            }
            Self::BuiltinImportMappingImmutable { mapping_id } => {
                write!(
                    f,
                    "built-in import mapping '{mapping_id}' cannot be overwritten or deleted; save a copy under a new mappingId"
                )
            }
            Self::DatabaseStateChanged { expected, actual } => {
                write!(
                    f,
                    "database changed between preview and confirmation (expected fingerprint {expected}, found {actual}); re-run preview before confirming"
                )
            }
            Self::ImportInputChanged { expected, actual } => {
                write!(
                    f,
                    "CSV input changed between preview and confirmation (expected SHA-256 {expected}, found {actual}); re-run preview before confirming"
                )
            }
            Self::PreviewDecisionMismatch { expected, actual } => {
                write!(
                    f,
                    "import confirmation decision differed from preview (expected decision {expected}, found {actual}); re-run preview before confirming"
                )
            }
            Self::ImportBlockedByPendingQuestions { count } => {
                write!(
                    f,
                    "cannot confirm import while {count} timezone or DST question(s) remain unanswered"
                )
            }
            Self::ImportBlockedByInvalidRows {
                count,
                first_line_number,
            } => {
                write!(
                    f,
                    "cannot confirm import with {count} invalid CSV row(s) (first invalid row on line {first_line_number})"
                )
            }
            Self::ImportBlockedByMissingAccounts { accounts } => {
                write!(
                    f,
                    "cannot confirm import because required account(s) do not exist: {}",
                    accounts.join(", ")
                )
            }
            Self::ImportBlockedByMissingInstruments { instruments } => {
                write!(
                    f,
                    "cannot confirm import because required instrument(s) do not exist: {}",
                    instruments.join(", ")
                )
            }
            Self::ImportBatchNotFound { batch_id } => {
                write!(f, "import batch '{batch_id}' was not found")
            }
            Self::ImportBatchAlreadyUndone { batch_id } => {
                write!(f, "import batch '{batch_id}' has already been undone")
            }
            Self::Import(err) => write!(f, "{err}"),
            Self::BackupFileTooLarge {
                actual_bytes,
                max_bytes,
            } => write!(
                f,
                "backup file size ({actual_bytes} bytes) exceeds maximum allowed limit of {max_bytes} bytes"
            ),
            Self::BackupDestinationExists { path } => write!(
                f,
                "backup destination '{path}' already exists; refusing to delete or overwrite it"
            ),
            Self::InvalidBackupSizeLimit { detail } => {
                write!(f, "invalid backup size limit: {detail}")
            }
            Self::InvalidBackupFile { reason } => {
                write!(f, "invalid or corrupted backup file: {reason}")
            }
            Self::BackupSchemaMismatch { detail } => {
                write!(f, "backup schema validation failed: {detail}")
            }
            Self::BackupNotFound { backup_id } => {
                write!(f, "managed backup '{backup_id}' was not found")
            }
            Self::InvalidBackupId { backup_id, detail } => {
                write!(f, "invalid managed backup identifier '{backup_id}': {detail}")
            }
            Self::ReadOnlyDatabase { operation } => {
                write!(
                    f,
                    "cannot execute '{operation}' because the journal database is open in read-only mode"
                )
            }
            Self::CsvExportTooLarge {
                actual_bytes,
                max_bytes,
            } => write!(
                f,
                "CSV export size ({actual_bytes} bytes) exceeds maximum allowed limit of {max_bytes} bytes"
            ),
            Self::ForeignKeyViolation { detail } => {
                write!(f, "foreign key constraint violated: {detail}")
            }
            Self::Calculation(err) => write!(f, "trade calculation error: {err}"),
            Self::CorruptData { context, detail } => {
                write!(f, "corrupt stored data in {context}: {detail}")
            }
        }
    }
}

impl std::error::Error for StorageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Sqlite(err) => Some(err),
            Self::MigrationFailed { source, .. } => Some(source),
            Self::DecimalParse { source, .. } => Some(source),
            Self::TimestampParse { source, .. } => Some(source),
            Self::Import(err) => Some(err),
            Self::Calculation(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for StorageError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<rusqlite::Error> for StorageError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Sqlite(value)
    }
}

impl From<LedgerError> for StorageError {
    fn from(value: LedgerError) -> Self {
        Self::Calculation(value)
    }
}

impl From<ImportError> for StorageError {
    fn from(value: ImportError) -> Self {
        Self::Import(value)
    }
}
