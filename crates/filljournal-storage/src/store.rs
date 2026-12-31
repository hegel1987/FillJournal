use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use filljournal_calc::{
    calculate_positions_and_trades, calculate_positions_and_trades_with_risks,
    calculate_trade_report, extract_realized_events_from_legs, parse_contract_multiplier,
    parse_fill_cost, parse_fill_price, parse_fill_quantity, parse_initial_risk, CalculationOutput,
    ContractSpec, Decimal, Fill, LegRole, MonetaryAmount, Position, PositionSide, RMultiple,
    ReportLegInput, ReportOptions, ReportTag, ReportTradeInput, Side, Trade, TradeLeg, TradeReport,
    TradeRisk, TradeStatus, UtcTimestamp,
};
use filljournal_import::{
    builtin_csv_mappings, get_builtin_csv_mapping, is_builtin_mapping_id, CsvImporter,
    CsvMappingProfile, ImportError, ImportInput, ImportPreviewOptions, ImportPreviewResult,
    Importer, JournalLookup, PreviewRowStatus, RowMode,
};
use rusqlite::config::DbConfig;
use rusqlite::{
    params, Connection, OpenFlags, OptionalExtension, Row, Transaction, TransactionBehavior,
};

use crate::backup::{
    create_managed_backup_in_dir, create_wal_safe_backup_to_path, list_managed_backups_in_dir,
    managed_backup_size_policy, read_managed_backup_artifact, resolve_backup_size_limit,
    resolve_backups_dir, resolve_managed_backup_path, restore_validated_file_into_live_connection,
    validate_and_inspect_backup_bytes, validate_and_inspect_backup_file_readonly,
    validate_and_inspect_backup_file_readonly_with_policy, validate_sqlite_header_bytes,
    BackupExportArtifact, BackupInspection, BackupReason, BackupRecord, BackupRestoreOptions,
    BackupSizePolicy, RestoreBackupResult, TempStagingDir,
};
use crate::error::StorageError;
use crate::export::{
    export_csv_in_readonly_snapshot, CsvExportDataset, CsvExportQuery, CsvExportResult,
};
use crate::migrations::{
    apply_pending_migrations, build_readonly_immutable_uri, configure_and_verify_pragmas,
    current_utc_timestamp_string, inspect_database_state, probe_active_wal_readonly_if_present,
    probe_existing_database_immutable, sidecar_path, validate_migration_list, AppliedMigration,
    Migration, Sha256Hasher, BUILTIN_MIGRATIONS,
};
use crate::models::{
    canonical_decimal_string, normalize_optional_text, parse_tick_size, parse_trade_id_parts,
    parse_utc_date_bound, validate_currency, validate_identifier, validate_non_empty_text,
    validate_sequence, validate_tag_id, validate_tag_name, validate_trade_note_body, AccountKind,
    AccountRecord, AssetClass, CreateAccountInput, CreateInstrumentInput, CreateTagInput,
    ImportBatchAccountSummary, ImportBatchRecord, ImportBatchStatus, ImportCommitResult,
    ImportCommitStatus, ImportConfirmationExpectation, InstrumentRecord, JournalInfo, NewFillInput,
    RenameTagInput, SaveImportMappingInput, SetTradeNoteInput, SortDirection, StoredFill,
    StoredImportMapping, StoredTradeRisk, TagFilterMode, TagRecord, TagSummary, TradeAnnotations,
    TradeIdentity, TradeLogEntry, TradeLogPage, TradeLogQuery, TradeNoteRecord, TradeReportQuery,
    TradeRiskAnchor, TradeRiskInput, TradeSortField, TradeTagMutationInput, UndoImportBatchResult,
    UpdateAccountInput, UpdateInstrumentInput, MAX_SAFE_SEQUENCE, MAX_TRADE_LOG_PAGE_SIZE,
};

type TradeAnchorKey = (String, String, String);

/// Local SQLite journal store backed by WAL mode, foreign keys, versioned
/// migrations, exact `TEXT` decimal storage, and `filljournal-calc` trade
/// recalculation.
#[derive(Debug)]
pub struct JournalStore {
    conn: Connection,
    db_path: PathBuf,
    backups_dir: PathBuf,
    schema_version: u32,
    read_only: bool,
    last_automatic_backup: Option<BackupRecord>,
}

struct QueryOnlyGuard<'a> {
    conn: &'a Connection,
    restore_writable_on_drop: bool,
}

impl<'a> QueryOnlyGuard<'a> {
    fn enter(conn: &'a Connection, permanently_read_only: bool) -> Result<Self, StorageError> {
        conn.execute_batch("PRAGMA query_only = ON;")?;
        let active: i64 = conn.query_row("PRAGMA query_only;", [], |row| row.get(0))?;
        if active != 1 {
            return Err(StorageError::PragmaVerificationFailed {
                pragma: "query_only",
                expected: "1".to_string(),
                actual: active.to_string(),
            });
        }
        Ok(Self {
            conn,
            restore_writable_on_drop: !permanently_read_only,
        })
    }
}

impl Drop for QueryOnlyGuard<'_> {
    fn drop(&mut self) {
        if self.restore_writable_on_drop {
            let _ = self.conn.execute_batch("PRAGMA query_only = OFF;");
        }
    }
}

/// Pins a consistent read-only SQLite snapshot (`BEGIN DEFERRED` .. `ROLLBACK`)
/// across all lookups and database-state fingerprinting performed during a
/// Phase 8 read-only preview.
struct ReadSnapshotGuard<'a> {
    conn: &'a Connection,
    started_tx: bool,
}

impl<'a> ReadSnapshotGuard<'a> {
    fn enter(conn: &'a Connection) -> Result<Self, StorageError> {
        if conn.is_autocommit() {
            conn.execute_batch("BEGIN DEFERRED;")?;
            Ok(Self {
                conn,
                started_tx: true,
            })
        } else {
            Ok(Self {
                conn,
                started_tx: false,
            })
        }
    }
}

impl Drop for ReadSnapshotGuard<'_> {
    fn drop(&mut self) {
        if self.started_tx && !self.conn.is_autocommit() {
            let _ = self.conn.execute_batch("ROLLBACK;");
        }
    }
}

impl JournalStore {
    /// Opens or creates a FillJournal SQLite database at `path` using the
    /// built-in versioned migrations.
    ///
    /// - If `path` does not exist (or is a 0-byte file), creates parent
    ///   directories if needed and initializes an empty v1 database in WAL mode
    ///   with `PRAGMA foreign_keys = ON`.
    /// - If `path` already exists and is non-empty, inspects it in strictly
    ///   read-only mode first so a newer schema version or unrelated database
    ///   is never modified or overwritten.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        Self::open_with_migrations(path, BUILTIN_MIGRATIONS)
    }

    /// Opens or creates a FillJournal SQLite database at `path` using a custom
    /// migration sequence. Exposed for testing upgrade and failure-rollback
    /// paths against temporary databases.
    pub fn open_with_migrations(
        path: impl AsRef<Path>,
        migrations: &[Migration],
    ) -> Result<Self, StorageError> {
        let max_supported = validate_migration_list(migrations)?;
        let path = path.as_ref();

        let existing_non_empty = match std::fs::metadata(path) {
            Ok(meta) => {
                if meta.is_dir() {
                    return Err(StorageError::Validation {
                        field: "database_path",
                        detail: "database path points to a directory".to_string(),
                    });
                }
                meta.len() > 0
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
            Err(err) => return Err(StorageError::Io(err)),
        };

        if existing_non_empty {
            // Strictly read-only immutable URI identification BEFORE any writable
            // open, WAL switch, or migration so unrelated or newer-version
            // databases are never modified and never get `-wal`/`-shm` sidecars.
            probe_existing_database_immutable(path, migrations)?;
            probe_active_wal_readonly_if_present(path, migrations)?;

            let mut conn = Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            // Prevent close-time WAL checkpointing while re-verifying recovered
            // WAL state so an uncheckpointed newer schema version in `-wal` is
            // rejected without modifying the main database file.
            conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
            let live_probe = inspect_database_state(&conn, migrations, max_supported, false)?;
            conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)?;

            configure_and_verify_pragmas(&conn, true)?;
            let backups_dir = resolve_backups_dir(path);
            let mut last_automatic_backup = None;
            if live_probe.detected_version > 0 && live_probe.detected_version < max_supported {
                let auto_backup = create_managed_backup_in_dir(
                    &conn,
                    live_probe.detected_version,
                    migrations,
                    &backups_dir,
                    BackupReason::PreSchemaUpgrade {
                        from_version: live_probe.detected_version,
                        to_version: max_supported,
                    },
                )?;
                last_automatic_backup = Some(auto_backup);
            }
            let schema_version = apply_pending_migrations(&mut conn, migrations, false)?;
            return Ok(Self {
                conn,
                db_path: path.to_path_buf(),
                backups_dir,
                schema_version,
                read_only: false,
                last_automatic_backup,
            });
        }

        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let mut conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        // Apply initial migrations (setting `PRAGMA application_id` and
        // `PRAGMA user_version`) directly to the main database file BEFORE
        // switching to WAL mode so even an immediate post-init crash preserves
        // FillJournal's application_id durably in page 1.
        configure_and_verify_pragmas(&conn, false)?;
        let schema_version = apply_pending_migrations(&mut conn, migrations, true)?;
        configure_and_verify_pragmas(&conn, true)?;

        Ok(Self {
            conn,
            db_path: path.to_path_buf(),
            backups_dir: resolve_backups_dir(path),
            schema_version,
            read_only: false,
            last_automatic_backup: None,
        })
    }

    /// Opens an existing FillJournal database strictly in read-only mode
    /// (`PRAGMA query_only = ON`) after verifying FillJournal's
    /// `PRAGMA application_id`, schema version, and migration checksums via
    /// the Phase 7 immutable read-only URI probe.
    ///
    /// Never creates files, runs migrations, switches journal modes, or
    /// modifies any database bytes.
    pub fn open_readonly(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let max_supported = validate_migration_list(BUILTIN_MIGRATIONS)?;
        let path = path.as_ref();

        let meta = std::fs::metadata(path)?;
        if meta.is_dir() {
            return Err(StorageError::Validation {
                field: "database_path",
                detail: "database path points to a directory".to_string(),
            });
        }
        if meta.len() == 0 {
            return Err(StorageError::UnrecognizedDatabase {
                reason: "database file is empty (0 bytes)".to_string(),
            });
        }

        // Phase 7 identification gate BEFORE any non-immutable open.
        let immutable_probe = probe_existing_database_immutable(path, BUILTIN_MIGRATIONS)?;

        let wal_path = sidecar_path(path, "-wal");
        let has_wal = std::fs::metadata(&wal_path)
            .map(|m| m.len() > 0)
            .unwrap_or(false);

        let (conn, schema_version) = if has_wal {
            let conn = Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            conn.execute_batch("PRAGMA query_only = ON;")?;
            let live_probe =
                inspect_database_state(&conn, BUILTIN_MIGRATIONS, max_supported, false)?;
            (conn, live_probe.detected_version)
        } else {
            let uri = build_readonly_immutable_uri(path)?;
            let conn = Connection::open_with_flags(
                &uri,
                OpenFlags::SQLITE_OPEN_READ_ONLY
                    | OpenFlags::SQLITE_OPEN_URI
                    | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            conn.execute_batch("PRAGMA query_only = ON;")?;
            (conn, immutable_probe.detected_version)
        };

        let query_only: i64 = conn.query_row("PRAGMA query_only;", [], |row| row.get(0))?;
        if query_only != 1 {
            return Err(StorageError::PragmaVerificationFailed {
                pragma: "query_only",
                expected: "1".to_string(),
                actual: query_only.to_string(),
            });
        }

        Ok(Self {
            conn,
            db_path: path.to_path_buf(),
            backups_dir: resolve_backups_dir(path),
            schema_version,
            read_only: true,
            last_automatic_backup: None,
        })
    }

    /// Returns true if this handle was opened strictly read-only.
    pub const fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Returns SQLite's cumulative connection row-change counter
    /// (`sqlite3_total_changes`), useful for verifying that read-only preview
    /// operations perform zero database writes.
    pub fn total_changes(&self) -> u64 {
        self.conn.total_changes()
    }

    /// Returns the active schema version of this database.
    pub const fn schema_version(&self) -> u32 {
        self.schema_version
    }

    /// Returns the backend-managed backups directory associated with this database.
    pub fn backups_dir(&self) -> &Path {
        &self.backups_dir
    }

    /// Returns metadata for the most recent automatic backup taken during
    /// schema upgrade or before restore on this store handle, if any.
    pub fn last_automatic_backup(&self) -> Option<&BackupRecord> {
        self.last_automatic_backup.as_ref()
    }

    fn db_parent_dir(&self) -> &Path {
        self.db_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
    }

    /// Creates a WAL-compatible standalone SQLite backup of this journal at
    /// `dest_path`, capturing all committed WAL frames and preserving
    /// `PRAGMA application_id` and `PRAGMA user_version` (schema version).
    ///
    /// Fails without modifying `dest_path` if a file or symlink already exists
    /// at that location. Does not impose the external import size ceiling so
    /// large valid journals can always be backed up cleanly.
    pub fn create_backup_to_path(
        &self,
        dest_path: impl AsRef<Path>,
    ) -> Result<BackupRecord, StorageError> {
        create_wal_safe_backup_to_path(
            &self.conn,
            self.schema_version,
            BUILTIN_MIGRATIONS,
            dest_path.as_ref(),
            BackupReason::Manual,
            None,
        )
    }

    /// Creates a WAL-compatible SQLite backup inside the backend-managed
    /// `backups/` directory alongside this database.
    pub fn create_managed_backup(&self) -> Result<BackupRecord, StorageError> {
        create_managed_backup_in_dir(
            &self.conn,
            self.schema_version,
            BUILTIN_MIGRATIONS,
            &self.backups_dir,
            BackupReason::Manual,
        )
    }

    /// Creates a managed WAL-compatible SQLite backup and also returns its
    /// standalone `.sqlite3` bytes (bounded by `max_file_bytes`) for portable
    /// download.
    pub fn create_managed_backup_with_bytes(
        &self,
        max_file_bytes: Option<u64>,
    ) -> Result<BackupExportArtifact, StorageError> {
        let record = self.create_managed_backup()?;
        let mut artifact =
            read_managed_backup_artifact(&self.backups_dir, &record.backup_id, max_file_bytes)?;
        artifact.backup = record;
        Ok(artifact)
    }

    /// Lists valid backups stored in the backend-managed `backups/` directory
    /// ordered newest-first, inspecting every candidate strictly read-only.
    pub fn list_managed_backups(&self) -> Result<Vec<BackupRecord>, StorageError> {
        list_managed_backups_in_dir(&self.backups_dir)
    }

    /// Reads a validated backup from the backend-managed `backups/` directory
    /// by its safe `backup_id` filename (rejecting traversal and symlinks).
    pub fn read_managed_backup_bytes(
        &self,
        backup_id: &str,
        max_file_bytes: Option<u64>,
    ) -> Result<BackupExportArtifact, StorageError> {
        read_managed_backup_artifact(&self.backups_dir, backup_id, max_file_bytes)
    }

    /// Inspects a candidate SQLite backup file strictly in read-only immutable
    /// mode (verifying size limit, SQLite magic header, Phase 7 `application_id`,
    /// schema version, migration checksums, `PRAGMA integrity_check`,
    /// `PRAGMA foreign_key_check`, `STRICT` schema, and exact `TEXT` decimals).
    ///
    /// Never modifies the inspected file or the current database.
    pub fn inspect_backup_file(
        &self,
        path: impl AsRef<Path>,
        options: &BackupRestoreOptions,
    ) -> Result<BackupInspection, StorageError> {
        let path = path.as_ref();
        let label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("backup.sqlite3");
        validate_and_inspect_backup_file_readonly(path, label, options)
    }

    /// Inspects candidate SQLite backup bytes strictly in read-only mode
    /// without modifying the current database.
    pub fn inspect_backup_bytes(
        &self,
        source_label: &str,
        bytes: &[u8],
        options: &BackupRestoreOptions,
    ) -> Result<BackupInspection, StorageError> {
        let staging_parent = if self.read_only {
            std::env::temp_dir()
        } else {
            self.db_parent_dir().to_path_buf()
        };
        validate_and_inspect_backup_bytes(&staging_parent, source_label, bytes, options)
    }

    /// Inspects a backup stored inside the backend-managed `backups/` directory
    /// by its safe `backup_id` filename strictly in read-only mode.
    ///
    /// When `options.max_file_bytes` is `None`, any valid managed backup
    /// created by the app can be inspected regardless of the external import
    /// size ceiling.
    pub fn inspect_managed_backup(
        &self,
        backup_id: &str,
        options: &BackupRestoreOptions,
    ) -> Result<BackupInspection, StorageError> {
        let size_policy = managed_backup_size_policy(options.max_file_bytes)?;
        let path = resolve_managed_backup_path(&self.backups_dir, backup_id)?;
        validate_and_inspect_backup_file_readonly_with_policy(
            &path,
            backup_id,
            options,
            size_policy,
        )
    }

    /// Validates a backup file on disk (never mutating it), takes an automatic
    /// WAL-compatible backup of the current database, and atomically restores
    /// the backup into this journal.
    pub fn restore_from_path(
        &mut self,
        path: impl AsRef<Path>,
        options: &BackupRestoreOptions,
    ) -> Result<RestoreBackupResult, StorageError> {
        if self.read_only {
            return Err(StorageError::ReadOnlyDatabase {
                operation: "restore_from_path",
            });
        }
        let max_bytes = resolve_backup_size_limit(options.max_file_bytes)?;
        let path = path.as_ref();
        let label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("backup.sqlite3");
        let db_parent = self.db_parent_dir().to_path_buf();
        let (result, new_version) = restore_validated_file_into_live_connection(
            &mut self.conn,
            self.schema_version,
            &db_parent,
            &self.backups_dir,
            path,
            label,
            options,
            BackupSizePolicy::EnforceLimit(max_bytes),
        )?;
        self.schema_version = new_version;
        self.last_automatic_backup = Some(result.pre_restore_backup.clone());
        Ok(result)
    }

    /// Validates candidate backup bytes (enforcing size limits before staging),
    /// takes an automatic WAL-compatible backup of the current database, and
    /// atomically restores the backup into this journal.
    pub fn restore_from_bytes(
        &mut self,
        source_label: &str,
        bytes: &[u8],
        options: &BackupRestoreOptions,
    ) -> Result<RestoreBackupResult, StorageError> {
        if self.read_only {
            return Err(StorageError::ReadOnlyDatabase {
                operation: "restore_from_bytes",
            });
        }
        let max_bytes = resolve_backup_size_limit(options.max_file_bytes)?;
        let actual_bytes = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if actual_bytes == 0 {
            return Err(StorageError::InvalidBackupFile {
                reason: "backup file is empty (0 bytes)".to_string(),
            });
        }
        if actual_bytes > max_bytes {
            return Err(StorageError::BackupFileTooLarge {
                actual_bytes,
                max_bytes,
            });
        }
        validate_sqlite_header_bytes(bytes, actual_bytes)?;

        let db_parent = self.db_parent_dir().to_path_buf();
        let staging = TempStagingDir::new_in(&db_parent)?;
        let staged_input_path = staging.path().join("uploaded_backup.sqlite3");
        {
            let mut file = File::create(&staged_input_path)?;
            file.write_all(bytes)?;
            file.sync_all()?;
        }

        let (result, new_version) = restore_validated_file_into_live_connection(
            &mut self.conn,
            self.schema_version,
            &db_parent,
            &self.backups_dir,
            &staged_input_path,
            source_label,
            options,
            BackupSizePolicy::EnforceLimit(max_bytes),
        )?;
        drop(staging);
        self.schema_version = new_version;
        self.last_automatic_backup = Some(result.pre_restore_backup.clone());
        Ok(result)
    }

    /// Validates and restores a backup stored in the backend-managed `backups/`
    /// directory by its safe `backup_id` filename after taking an automatic
    /// pre-restore backup of the current database.
    ///
    /// When `options.max_file_bytes` is `None`, any valid managed backup
    /// created by the app can be restored regardless of the external import
    /// size ceiling.
    pub fn restore_managed_backup(
        &mut self,
        backup_id: &str,
        options: &BackupRestoreOptions,
    ) -> Result<RestoreBackupResult, StorageError> {
        if self.read_only {
            return Err(StorageError::ReadOnlyDatabase {
                operation: "restore_managed_backup",
            });
        }
        let size_policy = managed_backup_size_policy(options.max_file_bytes)?;
        let path = resolve_managed_backup_path(&self.backups_dir, backup_id)?;
        let db_parent = self.db_parent_dir().to_path_buf();
        let (result, new_version) = restore_validated_file_into_live_connection(
            &mut self.conn,
            self.schema_version,
            &db_parent,
            &self.backups_dir,
            &path,
            backup_id,
            options,
            size_policy,
        )?;
        self.schema_version = new_version;
        self.last_automatic_backup = Some(result.pre_restore_backup.clone());
        Ok(result)
    }

    /// Exports filtered trades or execution fills into an RFC 4180 UTF-8 CSV
    /// payload in strictly read-only mode, neutralizing spreadsheet formula
    /// injection payloads and preserving exact `TEXT` decimals.
    pub fn export_csv(&self, query: &CsvExportQuery) -> Result<CsvExportResult, StorageError> {
        let _query_only = QueryOnlyGuard::enter(&self.conn, self.read_only)?;
        let _snapshot = ReadSnapshotGuard::enter(&self.conn)?;
        let tags_by_anchor = if query.dataset == CsvExportDataset::Trades {
            self.load_active_trade_tags()?
        } else {
            BTreeMap::new()
        };
        export_csv_in_readonly_snapshot(&self.conn, self.schema_version, query, tags_by_anchor)
    }

    /// Returns all migration records stored in `schema_migrations` ordered by
    /// version ascending.
    pub fn applied_migrations(&self) -> Result<Vec<AppliedMigration>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT version, name, checksum, applied_at_utc
             FROM schema_migrations
             ORDER BY version ASC;",
        )?;
        let rows = stmt.query_map([], |row| {
            let version_i64: i64 = row.get(0)?;
            Ok((
                version_i64,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;

        let mut result = Vec::new();
        for row in rows {
            let (version_i64, name, checksum, applied_at_utc) = row?;
            let version = u32::try_from(version_i64).map_err(|_| StorageError::CorruptData {
                context: "schema_migrations.version",
                detail: format!("invalid migration version {version_i64}"),
            })?;
            result.push(AppliedMigration {
                version,
                name,
                checksum,
                applied_at_utc,
            });
        }
        Ok(result)
    }

    /// Returns high-level storage diagnostics and row counts for this journal.
    pub fn journal_info(&self) -> Result<JournalInfo, StorageError> {
        let journal_mode: String = self
            .conn
            .query_row("PRAGMA journal_mode;", [], |row| row.get(0))?;
        let fk_raw: i64 = self
            .conn
            .query_row("PRAGMA foreign_keys;", [], |row| row.get(0))?;
        let account_count = count_table(&self.conn, "accounts")?;
        let instrument_count = count_table(&self.conn, "instruments")?;
        let fill_count = count_table(&self.conn, "fills")?;
        let trade_count = count_table(&self.conn, "trades")?;
        let open_position_count = count_table(&self.conn, "positions")?;

        Ok(JournalInfo {
            schema_version: self.schema_version,
            journal_mode: journal_mode.to_ascii_lowercase(),
            foreign_keys_enabled: fk_raw == 1,
            account_count,
            instrument_count,
            fill_count,
            trade_count,
            open_position_count,
        })
    }

    /// Returns `(tag_count, trade_note_count)` inside a strictly read-only
    /// SQLite snapshot.
    pub fn annotation_counts(&self) -> Result<(u64, u64), StorageError> {
        let _query_only = QueryOnlyGuard::enter(&self.conn, self.read_only)?;
        let _snapshot = ReadSnapshotGuard::enter(&self.conn)?;
        let tag_count = count_table(&self.conn, "tags")?;
        let note_count = count_table(&self.conn, "trade_notes")?;
        Ok((tag_count, note_count))
    }

    /// Runs SQLite `PRAGMA integrity_check` and `PRAGMA foreign_key_check`.
    pub fn integrity_check(&self) -> Result<(), StorageError> {
        let mut stmt = self.conn.prepare("PRAGMA integrity_check;")?;
        let mut rows = stmt.query([])?;
        let mut messages = Vec::new();
        while let Some(row) = rows.next()? {
            messages.push(row.get::<_, String>(0)?);
        }
        if messages != ["ok"] {
            return Err(StorageError::IntegrityCheckFailed {
                detail: messages.join("; "),
            });
        }

        let mut fk_stmt = self.conn.prepare("PRAGMA foreign_key_check;")?;
        let mut fk_rows = fk_stmt.query([])?;
        let mut fk_violations = 0_u64;
        while fk_rows.next()?.is_some() {
            fk_violations += 1;
        }
        if fk_violations > 0 {
            return Err(StorageError::ForeignKeyViolation {
                detail: format!("PRAGMA foreign_key_check reported {fk_violations} violation(s)"),
            });
        }

        Ok(())
    }

    /// Creates a new trading account.
    pub fn create_account(
        &mut self,
        input: &CreateAccountInput,
    ) -> Result<AccountRecord, StorageError> {
        validate_identifier("account_id", &input.account_id)?;
        let display_name = validate_non_empty_text("display_name", &input.display_name)?;
        validate_currency("base_currency", &input.base_currency)?;
        let broker = normalize_optional_text(input.broker.as_deref());
        let notes = normalize_optional_text(input.notes.as_deref());
        let now = current_utc_timestamp_string();

        let result = self.conn.execute(
            "INSERT INTO accounts (
                account_id, display_name, account_kind, base_currency,
                broker, is_archived, notes, created_at_utc, updated_at_utc
             ) VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?8);",
            params![
                input.account_id,
                display_name,
                input.account_kind.as_str(),
                input.base_currency,
                broker,
                notes,
                now,
                now,
            ],
        );

        if let Err(err) = result {
            if is_unique_or_pk_violation(&err) {
                return Err(StorageError::DuplicateAccount {
                    account_id: input.account_id.clone(),
                });
            }
            return Err(map_sqlite_error(err));
        }

        Ok(AccountRecord {
            account_id: input.account_id.clone(),
            display_name,
            account_kind: input.account_kind,
            base_currency: input.base_currency.clone(),
            broker,
            is_archived: false,
            notes,
            created_at_utc: now.clone(),
            updated_at_utc: now,
        })
    }

    /// Updates an existing trading account's mutable metadata.
    pub fn update_account(
        &mut self,
        input: &UpdateAccountInput,
    ) -> Result<AccountRecord, StorageError> {
        validate_identifier("account_id", &input.account_id)?;
        let display_name = validate_non_empty_text("display_name", &input.display_name)?;
        validate_currency("base_currency", &input.base_currency)?;
        let broker = normalize_optional_text(input.broker.as_deref());
        let notes = normalize_optional_text(input.notes.as_deref());
        let now = current_utc_timestamp_string();

        let affected = self
            .conn
            .execute(
                "UPDATE accounts
                 SET display_name = ?2,
                     account_kind = ?3,
                     base_currency = ?4,
                     broker = ?5,
                     is_archived = ?6,
                     notes = ?7,
                     updated_at_utc = ?8
                 WHERE account_id = ?1;",
                params![
                    input.account_id,
                    display_name,
                    input.account_kind.as_str(),
                    input.base_currency,
                    broker,
                    i64::from(input.is_archived),
                    notes,
                    now,
                ],
            )
            .map_err(map_sqlite_error)?;

        if affected == 0 {
            return Err(StorageError::AccountNotFound {
                account_id: input.account_id.clone(),
            });
        }

        self.get_account(&input.account_id)?
            .ok_or_else(|| StorageError::AccountNotFound {
                account_id: input.account_id.clone(),
            })
    }

    /// Archives or unarchives an existing trading account.
    pub fn set_account_archived(
        &mut self,
        account_id: &str,
        archived: bool,
    ) -> Result<AccountRecord, StorageError> {
        validate_identifier("account_id", account_id)?;
        let now = current_utc_timestamp_string();
        let affected = self
            .conn
            .execute(
                "UPDATE accounts
                 SET is_archived = ?2, updated_at_utc = ?3
                 WHERE account_id = ?1;",
                params![account_id, i64::from(archived), now],
            )
            .map_err(map_sqlite_error)?;

        if affected == 0 {
            return Err(StorageError::AccountNotFound {
                account_id: account_id.to_string(),
            });
        }

        self.get_account(account_id)?
            .ok_or_else(|| StorageError::AccountNotFound {
                account_id: account_id.to_string(),
            })
    }

    /// Deletes an account if and only if no fills reference it.
    pub fn delete_account(&mut self, account_id: &str) -> Result<bool, StorageError> {
        validate_identifier("account_id", account_id)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE account_id = ?1);",
            params![account_id],
            |row| row.get::<_, i64>(0).map(|v| v != 0),
        )?;
        if !exists {
            return Err(StorageError::AccountNotFound {
                account_id: account_id.to_string(),
            });
        }

        let fill_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM fills WHERE account_id = ?1;",
            params![account_id],
            |row| row.get(0),
        )?;
        if fill_count > 0 {
            return Err(StorageError::AccountHasFills {
                account_id: account_id.to_string(),
            });
        }

        tx.execute(
            "DELETE FROM positions WHERE account_id = ?1;",
            params![account_id],
        )?;
        tx.execute(
            "DELETE FROM trades WHERE account_id = ?1;",
            params![account_id],
        )?;
        tx.execute(
            "DELETE FROM trade_risks WHERE account_id = ?1;",
            params![account_id],
        )?;
        if self.schema_version >= 4 {
            tx.execute(
                "DELETE FROM trade_tags WHERE account_id = ?1;",
                params![account_id],
            )?;
            tx.execute(
                "DELETE FROM trade_notes WHERE account_id = ?1;",
                params![account_id],
            )?;
        }
        tx.execute(
            "DELETE FROM accounts WHERE account_id = ?1;",
            params![account_id],
        )
        .map_err(map_sqlite_error)?;

        tx.commit()?;
        Ok(true)
    }

    /// Fetches a single trading account by `account_id`.
    pub fn get_account(&self, account_id: &str) -> Result<Option<AccountRecord>, StorageError> {
        let row = self
            .conn
            .query_row(
                "SELECT account_id, display_name, account_kind, base_currency,
                        broker, is_archived, notes, created_at_utc, updated_at_utc
                 FROM accounts
                 WHERE account_id = ?1;",
                params![account_id],
                read_account_row,
            )
            .optional()?;
        row.transpose()
    }

    /// Lists trading accounts ordered deterministically by `account_id` ascending.
    pub fn list_accounts(
        &self,
        include_archived: bool,
    ) -> Result<Vec<AccountRecord>, StorageError> {
        let sql = if include_archived {
            "SELECT account_id, display_name, account_kind, base_currency,
                    broker, is_archived, notes, created_at_utc, updated_at_utc
             FROM accounts
             ORDER BY account_id ASC;"
        } else {
            "SELECT account_id, display_name, account_kind, base_currency,
                    broker, is_archived, notes, created_at_utc, updated_at_utc
             FROM accounts
             WHERE is_archived = 0
             ORDER BY account_id ASC;"
        };

        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], read_account_row)?;
        let mut accounts = Vec::new();
        for row in rows {
            accounts.push(row??);
        }
        Ok(accounts)
    }

    /// Creates a new instrument / contract specification.
    pub fn create_instrument(
        &mut self,
        input: &CreateInstrumentInput,
    ) -> Result<InstrumentRecord, StorageError> {
        validate_identifier("symbol", &input.symbol)?;
        let root_symbol = match &input.root_symbol {
            None => input.symbol.clone(),
            Some(root) => {
                validate_identifier("root_symbol", root)?;
                root.clone()
            }
        };
        let name = validate_non_empty_text("name", &input.name)?;
        validate_currency("currency", &input.currency)?;
        let multiplier_dec = parse_contract_multiplier(&input.multiplier).map_err(|source| {
            StorageError::DecimalParse {
                field: "multiplier",
                source,
            }
        })?;
        let multiplier = canonical_decimal_string(multiplier_dec);
        let tick_size = match &input.tick_size {
            None => None,
            Some(raw) => {
                let parsed = parse_tick_size(raw).map_err(|source| StorageError::DecimalParse {
                    field: "tick_size",
                    source,
                })?;
                Some(canonical_decimal_string(parsed))
            }
        };
        let now = current_utc_timestamp_string();

        let result = self.conn.execute(
            "INSERT INTO instruments (
                symbol, root_symbol, name, asset_class, currency,
                multiplier, tick_size, created_at_utc, updated_at_utc
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9);",
            params![
                input.symbol,
                root_symbol,
                name,
                input.asset_class.as_str(),
                input.currency,
                multiplier,
                tick_size,
                now,
                now,
            ],
        );

        if let Err(err) = result {
            if is_unique_or_pk_violation(&err) {
                return Err(StorageError::DuplicateInstrument {
                    symbol: input.symbol.clone(),
                });
            }
            return Err(map_sqlite_error(err));
        }

        Ok(InstrumentRecord {
            symbol: input.symbol.clone(),
            root_symbol,
            name,
            asset_class: input.asset_class,
            currency: input.currency.clone(),
            multiplier,
            tick_size,
            created_at_utc: now.clone(),
            updated_at_utc: now,
        })
    }

    /// Updates an existing instrument / contract specification.
    ///
    /// Atomically rejects currency changes while stored `trade_risks` for this
    /// instrument remain denominated in a different currency so recalculation
    /// cannot fail with a cross-currency mismatch.
    pub fn update_instrument(
        &mut self,
        input: &UpdateInstrumentInput,
    ) -> Result<InstrumentRecord, StorageError> {
        validate_identifier("symbol", &input.symbol)?;
        validate_identifier("root_symbol", &input.root_symbol)?;
        let name = validate_non_empty_text("name", &input.name)?;
        validate_currency("currency", &input.currency)?;
        let multiplier_dec = parse_contract_multiplier(&input.multiplier).map_err(|source| {
            StorageError::DecimalParse {
                field: "multiplier",
                source,
            }
        })?;
        let multiplier = canonical_decimal_string(multiplier_dec);
        let tick_size = match &input.tick_size {
            None => None,
            Some(raw) => {
                let parsed = parse_tick_size(raw).map_err(|source| StorageError::DecimalParse {
                    field: "tick_size",
                    source,
                })?;
                Some(canonical_decimal_string(parsed))
            }
        };
        let now = current_utc_timestamp_string();

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let existing_spec: Option<(String, String, String)> = tx
            .query_row(
                "SELECT root_symbol, currency, multiplier FROM instruments WHERE symbol = ?1;",
                params![input.symbol],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((existing_root_symbol, existing_currency, existing_multiplier)) = existing_spec
        else {
            return Err(StorageError::InstrumentNotFound {
                symbol: input.symbol.clone(),
            });
        };

        if existing_currency != input.currency {
            let conflicting_count: i64 = tx.query_row(
                "SELECT COUNT(*) FROM trade_risks WHERE contract = ?1 AND currency != ?2;",
                params![input.symbol, input.currency],
                |row| row.get(0),
            )?;
            if conflicting_count > 0 {
                return Err(StorageError::InstrumentCurrencyConflict {
                    symbol: input.symbol.clone(),
                    existing_currency,
                    requested_currency: input.currency.clone(),
                    conflicting_risk_count: u64::try_from(conflicting_count).unwrap_or(u64::MAX),
                });
            }
        }

        tx.execute(
            "UPDATE instruments
             SET root_symbol = ?2,
                 name = ?3,
                 asset_class = ?4,
                 currency = ?5,
                 multiplier = ?6,
                 tick_size = ?7,
                 updated_at_utc = ?8
             WHERE symbol = ?1;",
            params![
                input.symbol,
                input.root_symbol,
                name,
                input.asset_class.as_str(),
                input.currency,
                multiplier,
                tick_size,
                now,
            ],
        )
        .map_err(map_sqlite_error)?;

        // Any change to root_symbol, currency, or multiplier changes ContractSpec
        // inputs to filljournal-calc; recalculate all affected accounts atomically
        // inside the same transaction so stored trades and positions are never stale.
        let affects_calculation = existing_root_symbol != input.root_symbol
            || existing_currency != input.currency
            || existing_multiplier != multiplier;
        if affects_calculation {
            let mut affected_accounts: BTreeSet<String> = BTreeSet::new();
            {
                let mut acc_stmt = tx.prepare(
                    "SELECT DISTINCT account_id FROM fills WHERE contract = ?1
                     UNION
                     SELECT DISTINCT account_id FROM trades WHERE contract = ?1
                     ORDER BY account_id ASC;",
                )?;
                let rows =
                    acc_stmt.query_map(params![input.symbol], |row| row.get::<_, String>(0))?;
                for row in rows {
                    affected_accounts.insert(row?);
                }
            }
            if !affected_accounts.is_empty() {
                recalculate_scope_in_tx(
                    &tx,
                    self.schema_version,
                    RecalcScope::Accounts(&affected_accounts),
                )?;
            }
        }

        tx.commit()?;

        self.get_instrument(&input.symbol)?
            .ok_or_else(|| StorageError::InstrumentNotFound {
                symbol: input.symbol.clone(),
            })
    }

    /// Deletes an instrument if and only if no fills reference it.
    pub fn delete_instrument(&mut self, symbol: &str) -> Result<bool, StorageError> {
        validate_identifier("symbol", symbol)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM instruments WHERE symbol = ?1);",
            params![symbol],
            |row| row.get::<_, i64>(0).map(|v| v != 0),
        )?;
        if !exists {
            return Err(StorageError::InstrumentNotFound {
                symbol: symbol.to_string(),
            });
        }

        let fill_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM fills WHERE contract = ?1;",
            params![symbol],
            |row| row.get(0),
        )?;
        if fill_count > 0 {
            return Err(StorageError::InstrumentHasFills {
                symbol: symbol.to_string(),
            });
        }

        tx.execute(
            "DELETE FROM positions WHERE contract = ?1;",
            params![symbol],
        )?;
        tx.execute("DELETE FROM trades WHERE contract = ?1;", params![symbol])?;
        if self.schema_version >= 4 {
            tx.execute(
                "DELETE FROM trade_tags WHERE contract = ?1;",
                params![symbol],
            )?;
            tx.execute(
                "DELETE FROM trade_notes WHERE contract = ?1;",
                params![symbol],
            )?;
        }
        tx.execute(
            "DELETE FROM instruments WHERE symbol = ?1;",
            params![symbol],
        )
        .map_err(map_sqlite_error)?;

        tx.commit()?;
        Ok(true)
    }

    /// Fetches a single instrument by `symbol`.
    pub fn get_instrument(&self, symbol: &str) -> Result<Option<InstrumentRecord>, StorageError> {
        let row = self
            .conn
            .query_row(
                "SELECT symbol, root_symbol, name, asset_class, currency,
                        multiplier, tick_size, created_at_utc, updated_at_utc
                 FROM instruments
                 WHERE symbol = ?1;",
                params![symbol],
                read_instrument_row,
            )
            .optional()?;
        row.transpose()
    }

    /// Lists all instruments ordered deterministically by `symbol` ascending.
    pub fn list_instruments(&self) -> Result<Vec<InstrumentRecord>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT symbol, root_symbol, name, asset_class, currency,
                    multiplier, tick_size, created_at_utc, updated_at_utc
             FROM instruments
             ORDER BY symbol ASC;",
        )?;
        let rows = stmt.query_map([], read_instrument_row)?;
        let mut instruments = Vec::new();
        for row in rows {
            instruments.push(row??);
        }
        Ok(instruments)
    }

    /// Inserts a single validated execution fill.
    pub fn insert_fill(&mut self, input: &NewFillInput) -> Result<StoredFill, StorageError> {
        let mut inserted = self.insert_fills(std::slice::from_ref(input))?;
        Ok(inserted.remove(0))
    }

    /// Inserts a batch of execution fills atomically inside a single transaction.
    pub fn insert_fills(
        &mut self,
        inputs: &[NewFillInput],
    ) -> Result<Vec<StoredFill>, StorageError> {
        if inputs.is_empty() {
            return Ok(Vec::new());
        }

        let validated: Vec<ValidatedFill> = inputs
            .iter()
            .map(validate_new_fill)
            .collect::<Result<Vec<_>, _>>()?;
        let now = current_utc_timestamp_string();

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let mut stored = Vec::with_capacity(validated.len());
        let mut touched_groups: BTreeSet<(String, String)> = BTreeSet::new();
        for fill in validated {
            let result = tx.execute(
                "INSERT INTO fills (
                    account_id, contract, fill_id, order_id, sequence,
                    timestamp_utc, timestamp_secs, timestamp_subsec_nanos,
                    side, quantity, price, commission, fee, created_at_utc
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14);",
                params![
                    fill.account_id,
                    fill.contract,
                    fill.fill_id,
                    fill.order_id,
                    fill.sequence_i64,
                    fill.timestamp_utc,
                    fill.timestamp_secs,
                    fill.timestamp_subsec_nanos,
                    side_as_str(fill.side),
                    fill.quantity,
                    fill.price,
                    fill.commission,
                    fill.fee,
                    now,
                ],
            );

            if let Err(err) = result {
                if is_unique_or_pk_violation(&err) {
                    return Err(StorageError::DuplicateFill {
                        account_id: fill.account_id,
                        contract: fill.contract,
                        fill_id: fill.fill_id,
                    });
                }
                return Err(map_sqlite_error(err));
            }

            touched_groups.insert((fill.account_id.clone(), fill.contract.clone()));
            let id = tx.last_insert_rowid();
            stored.push(StoredFill {
                id,
                fill_id: fill.fill_id,
                order_id: fill.order_id,
                sequence: fill.sequence,
                timestamp_utc: fill.timestamp_utc,
                account_id: fill.account_id,
                contract: fill.contract,
                side: fill.side,
                quantity: fill.quantity,
                price: fill.price,
                commission: fill.commission,
                fee: fill.fee,
                import_batch_id: None,
                created_at_utc: now.clone(),
            });
        }

        // Clear cached positional `trade_id` values for affected `(account_id, contract)`
        // groups until recalculation refreshes them, preventing stale positional IDs
        // from appearing after historical backfills while keeping stable opening-fill
        // anchors intact.
        for (account_id, contract) in touched_groups {
            tx.execute(
                "UPDATE trade_risks
                 SET trade_id = NULL
                 WHERE account_id = ?1 AND contract = ?2;",
                params![account_id, contract],
            )?;
        }

        tx.commit()?;
        Ok(stored)
    }

    /// Deletes a stored fill by row ID and atomically recalculates derived trades
    /// and positions for the affected account via `filljournal-calc`.
    pub fn delete_fill(&mut self, fill_row_id: i64) -> Result<bool, StorageError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let account_id: Option<String> = tx
            .query_row(
                "SELECT account_id FROM fills WHERE id = ?1;",
                params![fill_row_id],
                |row| row.get(0),
            )
            .optional()?;

        let Some(account_id) = account_id else {
            return Err(StorageError::FillNotFound { fill_row_id });
        };

        tx.execute("DELETE FROM fills WHERE id = ?1;", params![fill_row_id])?;
        recalculate_account_in_tx(&tx, self.schema_version, &account_id)?;
        tx.commit()?;
        Ok(true)
    }

    /// Fetches a single stored fill by row ID.
    pub fn get_fill(&self, fill_row_id: i64) -> Result<Option<StoredFill>, StorageError> {
        let sql = if self.schema_version >= 3 {
            "SELECT id, fill_id, order_id, sequence, timestamp_utc,
                    account_id, contract, side, quantity, price,
                    commission, fee, import_batch_id, created_at_utc
             FROM fills
             WHERE id = ?1;"
        } else {
            "SELECT id, fill_id, order_id, sequence, timestamp_utc,
                    account_id, contract, side, quantity, price,
                    commission, fee, NULL, created_at_utc
             FROM fills
             WHERE id = ?1;"
        };
        let row = self
            .conn
            .query_row(sql, params![fill_row_id], read_fill_row)
            .optional()?;
        row.transpose()
    }

    /// Lists stored fills optionally filtered by `account_id` and/or `contract`,
    /// ordered deterministically by `filljournal-calc` realization order.
    pub fn list_fills(
        &self,
        account_id: Option<&str>,
        contract: Option<&str>,
    ) -> Result<Vec<StoredFill>, StorageError> {
        let sql = if self.schema_version >= 3 {
            "SELECT id, fill_id, order_id, sequence, timestamp_utc,
                    account_id, contract, side, quantity, price,
                    commission, fee, import_batch_id, created_at_utc
             FROM fills
             WHERE (?1 IS NULL OR account_id = ?1)
               AND (?2 IS NULL OR contract = ?2)
             ORDER BY timestamp_secs ASC,
                      timestamp_subsec_nanos ASC,
                      (sequence IS NULL) ASC,
                      sequence ASC,
                      fill_id ASC,
                      account_id ASC,
                      contract ASC;"
        } else {
            "SELECT id, fill_id, order_id, sequence, timestamp_utc,
                    account_id, contract, side, quantity, price,
                    commission, fee, NULL, created_at_utc
             FROM fills
             WHERE (?1 IS NULL OR account_id = ?1)
               AND (?2 IS NULL OR contract = ?2)
             ORDER BY timestamp_secs ASC,
                      timestamp_subsec_nanos ASC,
                      (sequence IS NULL) ASC,
                      sequence ASC,
                      fill_id ASC,
                      account_id ASC,
                      contract ASC;"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params![account_id, contract], read_fill_row)?;
        let mut fills = Vec::new();
        for row in rows {
            fills.push(row??);
        }
        Ok(fills)
    }

    /// Inserts or updates a user-provided initial monetary risk entry verified
    /// against the trade's canonical [`TradeIdentity`] inside the transaction.
    ///
    /// Never resolves by mutable positional `trade_id`, and rejects the write
    /// with [`StorageError::TradeIdentityMismatch`] if the live trade's opening
    /// side, role, quantity, or currency differs from `input.expected_identity`.
    pub fn upsert_trade_risk(
        &mut self,
        input: &TradeRiskInput,
    ) -> Result<StoredTradeRisk, StorageError> {
        let expected = &input.expected_identity;
        let _ = expected.validate_and_parse_quantity()?;
        let initial_risk = match &input.initial_risk {
            None => None,
            Some(raw) => {
                let parsed =
                    parse_initial_risk(raw).map_err(|source| StorageError::DecimalParse {
                        field: "initial_risk",
                        source,
                    })?;
                Some(canonical_decimal_string(parsed))
            }
        };

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let account_exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE account_id = ?1);",
            params![expected.account_id],
            |row| row.get::<_, i64>(0).map(|v| v != 0),
        )?;
        if !account_exists {
            return Err(StorageError::AccountNotFound {
                account_id: expected.account_id.clone(),
            });
        }

        let instrument_exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM instruments WHERE symbol = ?1);",
            params![expected.contract],
            |row| row.get::<_, i64>(0).map(|v| v != 0),
        )?;
        if !instrument_exists {
            return Err(StorageError::InstrumentNotFound {
                symbol: expected.contract.clone(),
            });
        }

        let (trade, live_identity) =
            verify_live_trade_identity_tx(&tx, self.schema_version, expected)?;

        let opening_side = position_side_as_str(live_identity.opening_side);
        let opening_role = leg_role_as_str(live_identity.opening_role);
        let current_trade_id = trade.trade_id.clone();
        let now = current_utc_timestamp_string();

        // Clear any stale row pointing at this current positional trade_id before upserting.
        tx.execute(
            "UPDATE trade_risks
             SET trade_id = NULL
             WHERE trade_id = ?1
               AND NOT (account_id = ?2 AND contract = ?3 AND opening_fill_id = ?4);",
            params![
                current_trade_id,
                live_identity.account_id,
                live_identity.contract,
                live_identity.opening_fill_id
            ],
        )?;

        tx.execute(
            "INSERT INTO trade_risks (
                account_id, contract, opening_fill_id,
                opening_side, opening_role, opening_quantity,
                trade_id, currency, initial_risk, updated_at_utc
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(account_id, contract, opening_fill_id) DO UPDATE SET
                 opening_side = excluded.opening_side,
                 opening_role = excluded.opening_role,
                 opening_quantity = excluded.opening_quantity,
                 trade_id = excluded.trade_id,
                 currency = excluded.currency,
                 initial_risk = excluded.initial_risk,
                 updated_at_utc = excluded.updated_at_utc;",
            params![
                live_identity.account_id,
                live_identity.contract,
                live_identity.opening_fill_id,
                opening_side,
                opening_role,
                live_identity.opening_quantity,
                current_trade_id,
                live_identity.currency,
                initial_risk,
                now,
            ],
        )
        .map_err(map_sqlite_error)?;

        // Recalculate the affected account atomically inside the same transaction
        // so stored trade initial_risk and r_multiple values are never stale.
        recalculate_account_in_tx(&tx, self.schema_version, &live_identity.account_id)?;

        tx.commit()?;

        Ok(StoredTradeRisk {
            trade_id: Some(current_trade_id),
            account_id: live_identity.account_id.clone(),
            contract: live_identity.contract.clone(),
            opening_fill_id: live_identity.opening_fill_id.clone(),
            currency: live_identity.currency.clone(),
            trade_identity: live_identity,
            initial_risk,
            updated_at_utc: now,
        })
    }

    /// Clears a stored trade risk entry on an active trade after verifying
    /// inside the transaction that both the live trade and the stored risk row
    /// match `expected_identity`, then atomically recalculates the affected
    /// account.
    ///
    /// Rejects with [`StorageError::TradeIdentityMismatch`] if the live trade's
    /// opening identity changed (for example from a reversal open to a regular
    /// open with a different quantity), or [`StorageError::TradeNotFound`] if
    /// the trade no longer exists.
    pub fn delete_trade_risk(
        &mut self,
        expected_identity: &TradeIdentity,
    ) -> Result<bool, StorageError> {
        let _ = expected_identity.validate_and_parse_quantity()?;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let (_, _) = verify_live_trade_identity_tx(&tx, self.schema_version, expected_identity)?;

        let Some(stored_identity) = load_single_trade_risk_identity_tx(
            &tx,
            &expected_identity.account_id,
            &expected_identity.contract,
            &expected_identity.opening_fill_id,
        )?
        else {
            return Err(StorageError::TradeRiskNotFound {
                trade_id: format!(
                    "{}:{}:{}",
                    expected_identity.account_id,
                    expected_identity.contract,
                    expected_identity.opening_fill_id
                ),
            });
        };
        if !stored_identity.matches(expected_identity)? {
            return Err(StorageError::TradeIdentityMismatch {
                expected: Box::new(expected_identity.clone()),
                actual: Box::new(stored_identity),
            });
        }

        tx.execute(
            "DELETE FROM trade_risks
             WHERE account_id = ?1 AND contract = ?2 AND opening_fill_id = ?3;",
            params![
                expected_identity.account_id,
                expected_identity.contract,
                expected_identity.opening_fill_id
            ],
        )?;

        recalculate_account_in_tx(&tx, self.schema_version, &expected_identity.account_id)?;
        tx.commit()?;
        Ok(true)
    }

    /// Deletes an already-invalidated stored trade risk row (whose live opening
    /// fill was removed or materially altered by later fill edits) after
    /// verifying that the stored row's [`TradeIdentity`] matches
    /// `expected_identity` and that it does not currently belong to an active
    /// matching trade.
    pub fn delete_invalidated_trade_risk(
        &mut self,
        expected_identity: &TradeIdentity,
    ) -> Result<bool, StorageError> {
        let _ = expected_identity.validate_and_parse_quantity()?;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let Some(stored_identity) = load_single_trade_risk_identity_tx(
            &tx,
            &expected_identity.account_id,
            &expected_identity.contract,
            &expected_identity.opening_fill_id,
        )?
        else {
            return Err(StorageError::TradeRiskNotFound {
                trade_id: format!(
                    "{}:{}:{}",
                    expected_identity.account_id,
                    expected_identity.contract,
                    expected_identity.opening_fill_id
                ),
            });
        };
        if !stored_identity.matches(expected_identity)? {
            return Err(StorageError::TradeIdentityMismatch {
                expected: Box::new(expected_identity.clone()),
                actual: Box::new(stored_identity),
            });
        }

        let contracts = load_contract_specs_tx(&tx)?;
        let account_fills = load_calc_fills_tx(
            &tx,
            self.schema_version,
            Some(&expected_identity.account_id),
        )?;
        let account_calc = calculate_positions_and_trades(&account_fills, &contracts)?;
        if let Some(live_trade) = account_calc.trades.iter().find(|trade| {
            trade.account_id == expected_identity.account_id
                && trade.contract == expected_identity.contract
                && trade
                    .legs
                    .first()
                    .is_some_and(|leg| leg.fill_id == expected_identity.opening_fill_id)
        }) {
            let live_identity = TradeIdentity::from_trade(live_trade)?;
            if live_identity.matches(expected_identity)? {
                return Err(StorageError::Validation {
                    field: "expected_identity",
                    detail: "trade risk belongs to an active trade; use delete_trade_risk instead"
                        .to_string(),
                });
            }
        }

        tx.execute(
            "DELETE FROM trade_risks
             WHERE account_id = ?1 AND contract = ?2 AND opening_fill_id = ?3;",
            params![
                expected_identity.account_id,
                expected_identity.contract,
                expected_identity.opening_fill_id
            ],
        )?;

        recalculate_account_in_tx(&tx, self.schema_version, &expected_identity.account_id)?;
        tx.commit()?;
        Ok(true)
    }

    /// Lists stored trade risk entries, optionally filtered by `account_id`.
    pub fn list_trade_risks(
        &self,
        account_id: Option<&str>,
    ) -> Result<Vec<StoredTradeRisk>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT trade_id, account_id, contract, opening_fill_id,
                    opening_side, opening_role, opening_quantity,
                    currency, initial_risk, updated_at_utc
             FROM trade_risks
             WHERE (?1 IS NULL OR account_id = ?1)
             ORDER BY account_id ASC, contract ASC, opening_fill_id ASC;",
        )?;
        let rows = stmt.query_map(params![account_id], read_stored_trade_risk_row)?;
        let mut risks = Vec::new();
        for row in rows {
            risks.push(row??);
        }
        Ok(risks)
    }

    /// Recalculates all positions, trades, realized P&L, allocated costs, R,
    /// and currency-separated summaries across the entire journal strictly from
    /// stored fills using `filljournal-calc`, atomically replacing the derived
    /// `trades`, `trade_legs`, and `positions` tables.
    pub fn recalculate_all(&mut self) -> Result<CalculationOutput, StorageError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let output = recalculate_all_in_tx(&tx, self.schema_version)?;
        tx.commit()?;
        Ok(output)
    }

    /// Recalculates positions, trades, realized P&L, allocated costs, R, and
    /// currency-separated summaries strictly for a single account using
    /// `filljournal-calc`, atomically replacing only that account's derived
    /// `trades`, `trade_legs`, and `positions` rows while leaving all other
    /// accounts untouched.
    pub fn recalculate_account(
        &mut self,
        account_id: &str,
    ) -> Result<CalculationOutput, StorageError> {
        validate_identifier("account_id", account_id)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE account_id = ?1);",
            params![account_id],
            |row| row.get::<_, i64>(0).map(|v| v != 0),
        )?;
        if !exists {
            return Err(StorageError::AccountNotFound {
                account_id: account_id.to_string(),
            });
        }

        let output = recalculate_account_in_tx(&tx, self.schema_version, account_id)?;
        tx.commit()?;
        Ok(output)
    }

    /// Reads persisted recalculated trades (with all legs) from SQLite,
    /// optionally filtered by `account_id`, in deterministic `filljournal-calc`
    /// order.
    pub fn list_trades(&self, account_id: Option<&str>) -> Result<Vec<Trade>, StorageError> {
        let mut legs_by_trade: BTreeMap<String, Vec<TradeLeg>> = BTreeMap::new();
        {
            let mut leg_stmt = self.conn.prepare(
                "SELECT tl.trade_id, tl.fill_id, tl.order_id, tl.sequence, tl.timestamp_utc,
                        tl.side, tl.role, tl.quantity, tl.fill_quantity, tl.price,
                        tl.notional_value, tl.matched_entry_price, tl.position_quantity_after,
                        tl.position_average_entry_price_after, tl.commission, tl.fee,
                        tl.allocated_commission_state, tl.allocated_commission,
                        tl.allocated_fee_state, tl.allocated_fee,
                        tl.allocated_cost_state, tl.allocated_cost,
                        tl.matched_entry_cost_state, tl.matched_entry_cost,
                        tl.realized_gross_pnl,
                        tl.realized_cost_state, tl.realized_cost,
                        tl.realized_net_pnl_state, tl.realized_net_pnl
                 FROM trade_legs tl
                 INNER JOIN trades t ON t.trade_id = tl.trade_id
                 WHERE (?1 IS NULL OR t.account_id = ?1)
                 ORDER BY tl.trade_id ASC, tl.leg_index ASC;",
            )?;
            let rows = leg_stmt.query_map(params![account_id], read_trade_leg_row)?;
            for row in rows {
                let (trade_id, leg) = row??;
                legs_by_trade.entry(trade_id).or_default().push(leg);
            }
        }

        let mut stmt = self.conn.prepare(
            "SELECT trade_id, account_id, contract, instrument, currency, contract_multiplier,
                    side, status, opened_at_utc, closed_at_utc,
                    entry_quantity, exit_quantity, open_quantity, max_quantity,
                    average_entry_price, open_average_entry_price, average_exit_price,
                    entry_notional, exit_notional, realized_gross_pnl,
                    realized_commission_state, realized_commission,
                    realized_fee_state, realized_fee,
                    realized_cost_state, realized_cost,
                    realized_net_pnl_state, realized_net_pnl,
                    open_commission_state, open_commission,
                    open_fee_state, open_fee,
                    open_cost_state, open_cost,
                    initial_risk, r_multiple_state, r_multiple,
                    has_missing_fee, has_missing_cost
             FROM trades
             WHERE (?1 IS NULL OR account_id = ?1)
             ORDER BY opened_at_secs ASC,
                      opened_at_subsec_nanos ASC,
                      account_id ASC,
                      contract ASC,
                      (opening_sequence IS NULL) ASC,
                      opening_sequence ASC,
                      opening_fill_id ASC;",
        )?;

        let rows = stmt.query_map(params![account_id], read_trade_row)?;
        let mut trades = Vec::new();
        for row in rows {
            let mut trade = row??;
            trade.legs = legs_by_trade.remove(&trade.trade_id).unwrap_or_default();
            trades.push(trade);
        }

        Ok(trades)
    }

    /// Fetches a single persisted recalculated trade together with all of its
    /// execution legs in strictly read-only mode.
    ///
    /// Returns `Ok(None)` when no trade matches `trade_id`.
    pub fn get_trade(&self, trade_id: &str) -> Result<Option<Trade>, StorageError> {
        validate_identifier("trade_id", trade_id)?;
        let _query_only = QueryOnlyGuard::enter(&self.conn, self.read_only)?;
        let _snapshot = ReadSnapshotGuard::enter(&self.conn)?;

        let row = self
            .conn
            .query_row(
                "SELECT trade_id, account_id, contract, instrument, currency, contract_multiplier,
                        side, status, opened_at_utc, closed_at_utc,
                        entry_quantity, exit_quantity, open_quantity, max_quantity,
                        average_entry_price, open_average_entry_price, average_exit_price,
                        entry_notional, exit_notional, realized_gross_pnl,
                        realized_commission_state, realized_commission,
                        realized_fee_state, realized_fee,
                        realized_cost_state, realized_cost,
                        realized_net_pnl_state, realized_net_pnl,
                        open_commission_state, open_commission,
                        open_fee_state, open_fee,
                        open_cost_state, open_cost,
                        initial_risk, r_multiple_state, r_multiple,
                        has_missing_fee, has_missing_cost
                 FROM trades
                 WHERE trade_id = ?1;",
                params![trade_id],
                read_trade_row,
            )
            .optional()?;
        let Some(mut trade) = row.transpose()? else {
            return Ok(None);
        };

        let mut leg_stmt = self.conn.prepare(
            "SELECT trade_id, fill_id, order_id, sequence, timestamp_utc,
                    side, role, quantity, fill_quantity, price,
                    notional_value, matched_entry_price, position_quantity_after,
                    position_average_entry_price_after, commission, fee,
                    allocated_commission_state, allocated_commission,
                    allocated_fee_state, allocated_fee,
                    allocated_cost_state, allocated_cost,
                    matched_entry_cost_state, matched_entry_cost,
                    realized_gross_pnl,
                    realized_cost_state, realized_cost,
                    realized_net_pnl_state, realized_net_pnl
             FROM trade_legs
             WHERE trade_id = ?1
             ORDER BY leg_index ASC;",
        )?;
        let leg_rows = leg_stmt.query_map(params![trade_id], read_trade_leg_row)?;
        for leg_row in leg_rows {
            let (_, leg) = leg_row??;
            trade.legs.push(leg);
        }

        Ok(Some(trade))
    }

    /// Fetches a single persisted recalculated trade together with all of its
    /// execution legs using its stable opening-fill identity
    /// `(account_id, contract, opening_fill_id)` in strictly read-only mode.
    ///
    /// Unlike positional `trade_id` lookups, this lookup is immune to trade
    /// renumbering when earlier fills or import batches are undone or inserted.
    pub fn get_trade_by_anchor(
        &self,
        anchor: &TradeRiskAnchor,
    ) -> Result<Option<Trade>, StorageError> {
        validate_identifier("account_id", &anchor.account_id)?;
        validate_identifier("contract", &anchor.contract)?;
        validate_identifier("opening_fill_id", &anchor.opening_fill_id)?;
        let _query_only = QueryOnlyGuard::enter(&self.conn, self.read_only)?;
        let _snapshot = ReadSnapshotGuard::enter(&self.conn)?;

        let row = self
            .conn
            .query_row(
                "SELECT trade_id, account_id, contract, instrument, currency, contract_multiplier,
                        side, status, opened_at_utc, closed_at_utc,
                        entry_quantity, exit_quantity, open_quantity, max_quantity,
                        average_entry_price, open_average_entry_price, average_exit_price,
                        entry_notional, exit_notional, realized_gross_pnl,
                        realized_commission_state, realized_commission,
                        realized_fee_state, realized_fee,
                        realized_cost_state, realized_cost,
                        realized_net_pnl_state, realized_net_pnl,
                        open_commission_state, open_commission,
                        open_fee_state, open_fee,
                        open_cost_state, open_cost,
                        initial_risk, r_multiple_state, r_multiple,
                        has_missing_fee, has_missing_cost
                 FROM trades
                 WHERE account_id = ?1
                   AND contract = ?2
                   AND opening_fill_id = ?3;",
                params![anchor.account_id, anchor.contract, anchor.opening_fill_id],
                read_trade_row,
            )
            .optional()?;
        let Some(mut trade) = row.transpose()? else {
            return Ok(None);
        };

        let mut leg_stmt = self.conn.prepare(
            "SELECT trade_id, fill_id, order_id, sequence, timestamp_utc,
                    side, role, quantity, fill_quantity, price,
                    notional_value, matched_entry_price, position_quantity_after,
                    position_average_entry_price_after, commission, fee,
                    allocated_commission_state, allocated_commission,
                    allocated_fee_state, allocated_fee,
                    allocated_cost_state, allocated_cost,
                    matched_entry_cost_state, matched_entry_cost,
                    realized_gross_pnl,
                    realized_cost_state, realized_cost,
                    realized_net_pnl_state, realized_net_pnl
             FROM trade_legs
             WHERE trade_id = ?1
             ORDER BY leg_index ASC;",
        )?;
        let leg_rows = leg_stmt.query_map(params![trade.trade_id], read_trade_leg_row)?;
        for leg_row in leg_rows {
            let (_, leg) = leg_row??;
            trade.legs.push(leg);
        }

        Ok(Some(trade))
    }

    /// Fetches a single persisted recalculated trade verified against its full
    /// canonical [`TradeIdentity`] in strictly read-only mode.
    ///
    /// Returns `Ok(None)` when no persisted trade opens on
    /// `(account_id, contract, opening_fill_id)`, or
    /// `Err(StorageError::TradeIdentityMismatch)` when a trade opens on that
    /// fill with a different opening side, role, quantity, or currency.
    pub fn get_trade_by_identity(
        &self,
        expected_identity: &TradeIdentity,
    ) -> Result<Option<Trade>, StorageError> {
        let _ = expected_identity.validate_and_parse_quantity()?;
        let anchor = expected_identity.anchor();
        let Some(trade) = self.get_trade_by_anchor(&anchor)? else {
            return Ok(None);
        };
        let actual_identity = TradeIdentity::from_trade(&trade)?;
        if !actual_identity.matches(expected_identity)? {
            return Err(StorageError::TradeIdentityMismatch {
                expected: Box::new(expected_identity.clone()),
                actual: Box::new(actual_identity),
            });
        }
        Ok(Some(trade))
    }

    /// Queries persisted recalculated trades with pagination, exact base-10
    /// `Decimal` sorting, and filtering by account, instrument/contract,
    /// status, and inclusive UTC date bounds in strictly read-only mode.
    ///
    /// Trades from different accounts are always returned as separate rows and
    /// never merged across accounts.
    pub fn query_trades(&self, query: &TradeLogQuery) -> Result<TradeLogPage, StorageError> {
        if query.page == 0 {
            return Err(StorageError::Validation {
                field: "page",
                detail: "page must be >= 1".to_string(),
            });
        }
        if query.page_size == 0 || query.page_size > MAX_TRADE_LOG_PAGE_SIZE {
            return Err(StorageError::Validation {
                field: "page_size",
                detail: format!("page_size must be between 1 and {MAX_TRADE_LOG_PAGE_SIZE}"),
            });
        }

        let filter = validate_trade_filter(
            query.account_id.as_deref(),
            query.instrument.as_deref(),
            query.status,
            query.date_from.as_deref(),
            query.date_to.as_deref(),
            &query.tag_ids,
            query.tag_match_mode,
        )?;

        let _query_only = QueryOnlyGuard::enter(&self.conn, self.read_only)?;
        let _snapshot = ReadSnapshotGuard::enter(&self.conn)?;

        let mut tags_by_anchor = self.load_active_trade_tags()?;
        let mut notes_by_anchor: BTreeSet<(String, String, String)> = BTreeSet::new();
        if self.schema_version >= 4 {
            let mut note_stmt = self.conn.prepare(
                "SELECT tn.account_id, tn.contract, tn.opening_fill_id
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
                ))
            })?;
            for row in note_rows {
                notes_by_anchor.insert(row?);
            }
        }

        let mut stmt = self.conn.prepare(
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
        let mut account_ids = BTreeSet::new();
        let mut instruments = BTreeSet::new();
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
            item.entry.has_note = notes_by_anchor.contains(&anchor_key);
            account_ids.insert(item.entry.account_id.clone());
            instruments.insert(item.entry.contract.clone());
            sortable_rows.push(item);
        }

        sortable_rows.sort_by(|lhs, rhs| {
            compare_trade_log_rows(lhs, rhs, query.sort_by, query.sort_direction)
        });

        let total_items = u64::try_from(sortable_rows.len()).unwrap_or(u64::MAX);
        let total_pages = if total_items == 0 {
            0
        } else {
            u32::try_from(total_items.div_ceil(u64::from(query.page_size))).unwrap_or(u32::MAX)
        };
        let start_u64 = u64::from(query.page - 1).saturating_mul(u64::from(query.page_size));
        let start = usize::try_from(start_u64).unwrap_or(usize::MAX);
        let page_size_usize = usize::try_from(query.page_size).unwrap_or(usize::MAX);
        let items = if start >= sortable_rows.len() {
            Vec::new()
        } else {
            let end = start
                .saturating_add(page_size_usize)
                .min(sortable_rows.len());
            sortable_rows[start..end]
                .iter()
                .map(|row| row.entry.clone())
                .collect()
        };

        Ok(TradeLogPage {
            items,
            page: query.page,
            page_size: query.page_size,
            total_items,
            total_pages,
            has_previous_page: query.page > 1 && total_pages > 0,
            has_next_page: query.page < total_pages,
            account_ids: account_ids.into_iter().collect(),
            instruments: instruments.into_iter().collect(),
        })
    }

    /// Calculates an aggregated performance report over persisted recalculated
    /// trades matching `query` in strictly read-only mode, delegating all
    /// numerical aggregation to `filljournal-calc`.
    ///
    /// Uses the exact same filter validation, SQL predicate, and tag-matching
    /// logic as [`Self::query_trades`] so report totals match trade log totals
    /// for the same filter. Simulation accounts are separated by default and
    /// currencies are never summed together without conversion.
    pub fn query_report(&self, query: &TradeReportQuery) -> Result<TradeReport, StorageError> {
        let filter = validate_trade_filter(
            query.account_id.as_deref(),
            query.instrument.as_deref(),
            query.status,
            query.date_from.as_deref(),
            query.date_to.as_deref(),
            &query.tag_ids,
            query.tag_match_mode,
        )?;

        let _query_only = QueryOnlyGuard::enter(&self.conn, self.read_only)?;
        let _snapshot = ReadSnapshotGuard::enter(&self.conn)?;

        let mut tags_by_anchor = self.load_active_trade_tags()?;

        let mut stmt = self.conn.prepare(
            "SELECT t.trade_id, t.account_id, a.display_name, a.account_kind,
                    t.contract, t.instrument, t.currency, t.status,
                    t.opened_at_utc, t.closed_at_utc,
                    (SELECT tl.timestamp_utc
                     FROM trade_legs tl
                     WHERE tl.trade_id = t.trade_id
                       AND tl.role IN ('partialClose', 'close', 'reversalClose')
                     ORDER BY tl.leg_index DESC
                     LIMIT 1),
                    t.exit_quantity, t.realized_gross_pnl,
                    t.realized_commission_state, t.realized_commission,
                    t.realized_fee_state, t.realized_fee,
                    t.realized_cost_state, t.realized_cost,
                    t.realized_net_pnl_state, t.realized_net_pnl,
                    t.open_commission_state, t.open_commission,
                    t.open_fee_state, t.open_fee,
                    t.open_cost_state, t.open_cost,
                    t.r_multiple_state, t.r_multiple,
                    t.has_missing_fee, t.has_missing_cost,
                    t.opening_fill_id
             FROM trades t
             INNER JOIN accounts a ON a.account_id = t.account_id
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
            read_report_trade_row,
        )?;

        let mut report_inputs = Vec::new();
        for row in rows {
            let (mut input, opening_fill_id) = row??;
            let anchor_key = (
                input.account_id.clone(),
                input.contract.clone(),
                opening_fill_id,
            );
            let trade_tags = tags_by_anchor.remove(&anchor_key).unwrap_or_default();
            if !trade_matches_tag_filter(&trade_tags, &filter.tag_ids, filter.tag_match_mode) {
                continue;
            }
            input.tags = trade_tags
                .into_iter()
                .map(|tag| ReportTag {
                    tag_id: tag.tag_id,
                    name: tag.name,
                })
                .collect();
            report_inputs.push(input);
        }

        if !report_inputs.is_empty() {
            let matched_ids: BTreeSet<&str> = report_inputs
                .iter()
                .map(|input| input.trade_id.as_str())
                .collect();
            let mut legs_by_trade: BTreeMap<String, Vec<ReportLegInput>> = BTreeMap::new();
            let mut leg_stmt = self.conn.prepare(
                "SELECT tl.trade_id, tl.leg_index, tl.fill_id, tl.sequence,
                        tl.timestamp_utc, tl.role, tl.quantity,
                        tl.allocated_commission_state, tl.allocated_commission,
                        tl.allocated_fee_state, tl.allocated_fee,
                        tl.realized_gross_pnl,
                        tl.realized_cost_state, tl.realized_cost,
                        tl.realized_net_pnl_state, tl.realized_net_pnl
                 FROM trade_legs tl
                 INNER JOIN trades t ON t.trade_id = tl.trade_id
                 WHERE (?1 IS NULL OR t.account_id = ?1)
                   AND (?2 IS NULL OR t.contract = ?2 OR t.instrument = ?2)
                   AND (?3 IS NULL OR t.status = ?3)
                   AND (?4 IS NULL OR t.opened_at_secs > ?4
                        OR (t.opened_at_secs = ?4 AND t.opened_at_subsec_nanos >= ?5))
                   AND (?6 IS NULL OR t.opened_at_secs < ?6
                        OR (t.opened_at_secs = ?6 AND t.opened_at_subsec_nanos <= ?7))
                 ORDER BY tl.trade_id ASC, tl.leg_index ASC;",
            )?;
            let leg_rows = leg_stmt.query_map(
                params![
                    filter.account_id,
                    filter.instrument,
                    filter.status_str,
                    filter.from_secs,
                    filter.from_nanos,
                    filter.to_secs,
                    filter.to_nanos,
                ],
                read_report_leg_row,
            )?;
            for leg_row in leg_rows {
                let (trade_id, leg_input) = leg_row??;
                if matched_ids.contains(trade_id.as_str()) {
                    legs_by_trade.entry(trade_id).or_default().push(leg_input);
                }
            }

            for input in &mut report_inputs {
                if let Some(legs) = legs_by_trade.remove(&input.trade_id) {
                    input.realized_events = extract_realized_events_from_legs(
                        &input.account_id,
                        &input.contract,
                        &input.trade_id,
                        &legs,
                        input.realized_gross_pnl,
                        input.realized_commission,
                        input.realized_fee,
                        input.realized_cost,
                        input.realized_net_pnl,
                    )?;
                }
            }
        }

        let report = calculate_trade_report(
            &report_inputs,
            &ReportOptions {
                separate_simulation_accounts: query.separate_simulation_accounts,
            },
        )?;
        Ok(report)
    }

    fn load_active_trade_tags(
        &self,
    ) -> Result<BTreeMap<TradeAnchorKey, Vec<TagSummary>>, StorageError> {
        let mut tags_by_anchor: BTreeMap<TradeAnchorKey, Vec<TagSummary>> = BTreeMap::new();
        if self.schema_version < 4 {
            return Ok(tags_by_anchor);
        }
        let mut tag_stmt = self.conn.prepare(
            "SELECT tt.account_id, tt.contract, tt.opening_fill_id, tg.tag_id, tg.name
             FROM trade_tags tt
             INNER JOIN tags tg ON tg.tag_id = tt.tag_id
             INNER JOIN trades t
               ON t.account_id = tt.account_id
              AND t.contract = tt.contract
              AND t.opening_fill_id = tt.opening_fill_id
             ORDER BY tt.account_id ASC,
                      tt.contract ASC,
                      tt.opening_fill_id ASC,
                      tg.normalized_name ASC,
                      tg.tag_id ASC;",
        )?;
        let tag_rows = tag_stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;
        for row in tag_rows {
            let (account_id, contract, opening_fill_id, tag_id, name) = row?;
            tags_by_anchor
                .entry((account_id, contract, opening_fill_id))
                .or_default()
                .push(TagSummary { tag_id, name });
        }
        Ok(tags_by_anchor)
    }

    /// Reads persisted recalculated open positions from SQLite, optionally
    /// filtered by `account_id`, ordered deterministically by
    /// `(account_id, contract)` ascending.
    pub fn list_positions(&self, account_id: Option<&str>) -> Result<Vec<Position>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT account_id, contract, instrument, currency, contract_multiplier,
                    trade_id, side, quantity, average_entry_price, notional_value,
                    open_commission_state, open_commission,
                    open_fee_state, open_fee,
                    open_cost_state, open_cost,
                    opened_at_utc, last_fill_at_utc,
                    has_missing_fee, has_missing_cost
             FROM positions
             WHERE (?1 IS NULL OR account_id = ?1)
             ORDER BY account_id ASC, contract ASC;",
        )?;
        let rows = stmt.query_map(params![account_id], read_position_row)?;
        let mut positions = Vec::new();
        for row in rows {
            positions.push(row??);
        }
        Ok(positions)
    }

    /// Saves (creates or updates) a user-defined declarative JSON column
    /// mapping after validating it with `filljournal-import`.
    ///
    /// Built-in preset mapping IDs are immutable and cannot be overwritten.
    pub fn save_import_mapping(
        &mut self,
        input: &SaveImportMappingInput,
    ) -> Result<StoredImportMapping, StorageError> {
        let profile = CsvMappingProfile::from_json_str(&input.mapping_json)?;
        if is_builtin_mapping_id(&profile.mapping_id) {
            return Err(StorageError::BuiltinImportMappingImmutable {
                mapping_id: profile.mapping_id,
            });
        }

        let canonical_json = profile.to_json_pretty()?;
        let row_mode_str = row_mode_as_str(profile.row_mode());
        let description = normalize_optional_text(profile.description.as_deref());
        let now = current_utc_timestamp_string();

        self.conn
            .execute(
                "INSERT INTO import_mappings (
                    mapping_id, name, description, source_format, row_mode,
                    mapping_schema_version, mapping_json, created_at_utc, updated_at_utc
                 ) VALUES (?1, ?2, ?3, 'csv', ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(mapping_id) DO UPDATE SET
                     name = excluded.name,
                     description = excluded.description,
                     source_format = excluded.source_format,
                     row_mode = excluded.row_mode,
                     mapping_schema_version = excluded.mapping_schema_version,
                     mapping_json = excluded.mapping_json,
                     updated_at_utc = excluded.updated_at_utc;",
                params![
                    profile.mapping_id,
                    profile.name.trim(),
                    description,
                    row_mode_str,
                    i64::from(profile.schema_version),
                    canonical_json,
                    now,
                    now,
                ],
            )
            .map_err(map_sqlite_error)?;

        self.get_import_mapping(&profile.mapping_id)?
            .ok_or_else(|| StorageError::ImportMappingNotFound {
                mapping_id: profile.mapping_id,
            })
    }

    /// Deletes a user-defined declarative JSON column mapping by `mapping_id`.
    ///
    /// Built-in preset mappings cannot be deleted.
    pub fn delete_import_mapping(&mut self, mapping_id: &str) -> Result<bool, StorageError> {
        validate_identifier("mapping_id", mapping_id)?;
        if is_builtin_mapping_id(mapping_id) {
            return Err(StorageError::BuiltinImportMappingImmutable {
                mapping_id: mapping_id.to_string(),
            });
        }
        let affected = self.conn.execute(
            "DELETE FROM import_mappings WHERE mapping_id = ?1;",
            params![mapping_id],
        )?;
        if affected == 0 {
            return Err(StorageError::ImportMappingNotFound {
                mapping_id: mapping_id.to_string(),
            });
        }
        Ok(true)
    }

    /// Fetches a built-in or user-stored declarative JSON column mapping by
    /// `mapping_id`.
    pub fn get_import_mapping(
        &self,
        mapping_id: &str,
    ) -> Result<Option<StoredImportMapping>, StorageError> {
        if let Some(builtin) = get_builtin_csv_mapping(mapping_id) {
            return Ok(Some(builtin_profile_to_stored(&builtin)?));
        }

        if self.schema_version < 2 {
            return Ok(None);
        }

        let row = self
            .conn
            .query_row(
                "SELECT mapping_id, name, description, source_format, row_mode,
                        mapping_schema_version, mapping_json, created_at_utc, updated_at_utc
                 FROM import_mappings
                 WHERE mapping_id = ?1;",
                params![mapping_id],
                read_import_mapping_row,
            )
            .optional()?;
        row.transpose()
    }

    /// Lists all available declarative JSON column mappings (built-in presets
    /// followed by user-stored SQLite mappings, each ordered deterministically
    /// by `mapping_id` ascending).
    pub fn list_import_mappings(&self) -> Result<Vec<StoredImportMapping>, StorageError> {
        let mut results: Vec<StoredImportMapping> = builtin_csv_mappings()
            .iter()
            .map(builtin_profile_to_stored)
            .collect::<Result<Vec<_>, _>>()?;

        if self.schema_version >= 2 {
            let mut stmt = self.conn.prepare(
                "SELECT mapping_id, name, description, source_format, row_mode,
                        mapping_schema_version, mapping_json, created_at_utc, updated_at_utc
                 FROM import_mappings
                 ORDER BY mapping_id ASC;",
            )?;
            let rows = stmt.query_map([], read_import_mapping_row)?;
            for row in rows {
                results.push(row??);
            }
        }

        Ok(results)
    }

    /// Resolves a declarative [`CsvMappingProfile`] by `mapping_id` from
    /// built-in presets or stored SQLite mappings in read-only mode.
    pub fn resolve_csv_mapping(&self, mapping_id: &str) -> Result<CsvMappingProfile, StorageError> {
        let record = self.get_import_mapping(mapping_id)?.ok_or_else(|| {
            StorageError::ImportMappingNotFound {
                mapping_id: mapping_id.to_string(),
            }
        })?;
        let profile = CsvMappingProfile::from_json_str(&record.mapping_json)?;
        Ok(profile)
    }

    /// Computes a deterministic SHA-256 fingerprint of the current persisted
    /// database state strictly in read-only mode.
    pub fn database_state_fingerprint(&self) -> Result<String, StorageError> {
        let _query_only_guard = QueryOnlyGuard::enter(&self.conn, self.read_only)?;
        let _snapshot_guard = ReadSnapshotGuard::enter(&self.conn)?;
        compute_database_state_fingerprint_conn(&self.conn, self.schema_version)
    }

    /// Runs a strictly read-only CSV import preview using the supplied
    /// declarative [`CsvMappingProfile`] without writing to SQLite.
    ///
    /// Enforces `PRAGMA query_only = ON` and pins a read snapshot at the SQLite
    /// engine level for the full duration of the preview so the returned
    /// `database_state_fingerprint` matches the exact snapshot evaluated.
    pub fn preview_csv_import(
        &self,
        input: ImportInput<'_>,
        profile: &CsvMappingProfile,
        options: &ImportPreviewOptions,
    ) -> Result<ImportPreviewResult, StorageError> {
        let _query_only_guard = QueryOnlyGuard::enter(&self.conn, self.read_only)?;
        let _snapshot_guard = ReadSnapshotGuard::enter(&self.conn)?;
        let importer = CsvImporter::new();
        let preview = importer.preview(input, profile, options, self)?;
        Ok(preview)
    }

    /// Runs a strictly read-only CSV import preview by looking up a built-in or
    /// stored declarative JSON column mapping by `mapping_id`.
    ///
    /// Enforces `PRAGMA query_only = ON` and pins a read snapshot at the SQLite
    /// engine level for the full duration of the preview so mapping lookup,
    /// duplicate detection, and `database_state_fingerprint` observe one
    /// consistent snapshot.
    pub fn preview_csv_import_by_mapping_id(
        &self,
        input: ImportInput<'_>,
        mapping_id: &str,
        options: &ImportPreviewOptions,
    ) -> Result<ImportPreviewResult, StorageError> {
        let _query_only_guard = QueryOnlyGuard::enter(&self.conn, self.read_only)?;
        let _snapshot_guard = ReadSnapshotGuard::enter(&self.conn)?;
        let profile = self.resolve_csv_mapping(mapping_id)?;
        let importer = CsvImporter::new();
        let preview = importer.preview(input, &profile, options, self)?;
        Ok(preview)
    }

    /// Confirms and atomically commits a CSV import using the supplied
    /// declarative [`CsvMappingProfile`] in a single `BEGIN IMMEDIATE`
    /// transaction.
    ///
    /// Re-runs the exact Phase 8 preview decision logic inside the write
    /// transaction, verifies that the database state (and optionally CSV input
    /// and preview decision) has not changed since preview, and saves the
    /// import batch, executions, and `filljournal-calc` recalculation together
    /// atomically. If any step fails, the entire transaction rolls back with
    /// zero partial rows.
    pub fn confirm_csv_import(
        &mut self,
        input: ImportInput<'_>,
        profile: &CsvMappingProfile,
        options: &ImportPreviewOptions,
        expectation: &ImportConfirmationExpectation,
    ) -> Result<ImportCommitResult, StorageError> {
        self.confirm_csv_import_inner(
            input,
            ConfirmMappingSource::Profile(profile),
            options,
            expectation,
        )
    }

    /// Confirms and atomically commits a CSV import by looking up a built-in or
    /// stored declarative JSON column mapping by `mapping_id` inside the same
    /// `BEGIN IMMEDIATE` write transaction.
    pub fn confirm_csv_import_by_mapping_id(
        &mut self,
        input: ImportInput<'_>,
        mapping_id: &str,
        options: &ImportPreviewOptions,
        expectation: &ImportConfirmationExpectation,
    ) -> Result<ImportCommitResult, StorageError> {
        self.confirm_csv_import_inner(
            input,
            ConfirmMappingSource::ById(mapping_id),
            options,
            expectation,
        )
    }

    fn confirm_csv_import_inner(
        &mut self,
        input: ImportInput<'_>,
        mapping_source: ConfirmMappingSource<'_>,
        options: &ImportPreviewOptions,
        expectation: &ImportConfirmationExpectation,
    ) -> Result<ImportCommitResult, StorageError> {
        if self.schema_version < 3 {
            return Err(StorageError::CorruptMigrationState {
                detail: format!(
                    "import confirmation requires schema v3 or newer (current schema is v{})",
                    self.schema_version
                ),
            });
        }

        validate_identifier(
            "expected_database_state_fingerprint",
            &expectation.expected_database_state_fingerprint,
        )?;
        validate_identifier(
            "expected_source_sha256",
            &expectation.expected_source_sha256,
        )?;
        validate_identifier(
            "expected_decision_fingerprint",
            &expectation.expected_decision_fingerprint,
        )?;

        let schema_version = self.schema_version;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let actual_db_fingerprint = compute_database_state_fingerprint_conn(&tx, schema_version)?;
        if actual_db_fingerprint != expectation.expected_database_state_fingerprint {
            return Err(StorageError::DatabaseStateChanged {
                expected: expectation.expected_database_state_fingerprint.clone(),
                actual: actual_db_fingerprint,
            });
        }

        let profile = match mapping_source {
            ConfirmMappingSource::Profile(p) => p.clone(),
            ConfirmMappingSource::ById(mapping_id) => {
                resolve_csv_mapping_conn(&tx, schema_version, mapping_id)?
            }
        };

        let tx_lookup = TxJournalLookup {
            tx: &tx,
            schema_version,
            database_state_fingerprint: actual_db_fingerprint.clone(),
        };
        let mut confirm_options = options.clone();
        confirm_options.include_calc_simulation = false;

        let live_preview =
            CsvImporter::new().preview(input, &profile, &confirm_options, &tx_lookup)?;

        if live_preview.source_sha256 != expectation.expected_source_sha256 {
            return Err(StorageError::ImportInputChanged {
                expected: expectation.expected_source_sha256.clone(),
                actual: live_preview.source_sha256,
            });
        }
        if live_preview.decision_fingerprint != expectation.expected_decision_fingerprint {
            return Err(StorageError::PreviewDecisionMismatch {
                expected: expectation.expected_decision_fingerprint.clone(),
                actual: live_preview.decision_fingerprint,
            });
        }

        if !live_preview.questions.is_empty() {
            return Err(StorageError::ImportBlockedByPendingQuestions {
                count: live_preview.questions.len(),
            });
        }
        if live_preview.summary.invalid_rows > 0 {
            let first_line_number = live_preview
                .rows
                .iter()
                .find(|row| !row.issues.is_empty() || row.status == PreviewRowStatus::Invalid)
                .map(|row| row.line_number)
                .unwrap_or(0);
            return Err(StorageError::ImportBlockedByInvalidRows {
                count: live_preview.summary.invalid_rows,
                first_line_number,
            });
        }

        let dup_db_count = u64::try_from(live_preview.summary.duplicate_in_database_executions)
            .unwrap_or(u64::MAX);
        let dup_file_count =
            u64::try_from(live_preview.summary.duplicate_in_file_executions).unwrap_or(u64::MAX);

        if live_preview.candidate_fills.is_empty() {
            drop(tx);
            return Ok(ImportCommitResult {
                status: ImportCommitStatus::NoNewExecutions,
                batch: None,
                imported_executions: 0,
                duplicate_in_database_executions: dup_db_count,
                duplicate_in_file_executions: dup_file_count,
                affected_accounts: Vec::new(),
                calculation: None,
                database_state_fingerprint: actual_db_fingerprint,
            });
        }

        if !live_preview.summary.missing_accounts.is_empty() {
            return Err(StorageError::ImportBlockedByMissingAccounts {
                accounts: live_preview.summary.missing_accounts,
            });
        }
        if !live_preview.summary.missing_instruments.is_empty() {
            return Err(StorageError::ImportBlockedByMissingInstruments {
                instruments: live_preview.summary.missing_instruments,
            });
        }

        let validated_fills: Vec<ValidatedFill> = live_preview
            .candidate_fills
            .iter()
            .map(|exec| {
                validate_new_fill(&NewFillInput {
                    fill_id: exec.fill_id.clone(),
                    order_id: exec.order_id.clone(),
                    sequence: exec.sequence,
                    timestamp_utc: exec.timestamp_utc.clone(),
                    account_id: exec.account_id.clone(),
                    contract: exec.contract.clone(),
                    side: exec.side,
                    quantity: exec.quantity.clone(),
                    price: exec.price.clone(),
                    commission: exec.commission.clone(),
                    fee: exec.fee.clone(),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;

        let mut account_counts: BTreeMap<String, u64> = BTreeMap::new();
        let mut affected_accounts: BTreeSet<String> = BTreeSet::new();
        for fill in &validated_fills {
            *account_counts.entry(fill.account_id.clone()).or_insert(0) += 1;
            affected_accounts.insert(fill.account_id.clone());
        }

        let batch_id = generate_unique_batch_id_tx(&tx, &live_preview.source_sha256)?;
        let now = current_utc_timestamp_string();
        let source_label = if live_preview.source_label.trim().is_empty() {
            "unnamed.csv".to_string()
        } else {
            live_preview.source_label.trim().to_string()
        };
        let file_size_i64 =
            i64::try_from(live_preview.file_size_bytes).map_err(|_| StorageError::Validation {
                field: "file_size_bytes",
                detail: "file size exceeds SQLite signed 64-bit integer range".to_string(),
            })?;
        let total_data_rows =
            u64::try_from(live_preview.summary.total_data_rows).unwrap_or(u64::MAX);
        let total_data_rows_i64 =
            i64::try_from(total_data_rows).map_err(|_| StorageError::Validation {
                field: "total_data_rows",
                detail: "row count exceeds SQLite signed 64-bit integer range".to_string(),
            })?;
        let imported_executions = u64::try_from(validated_fills.len()).unwrap_or(u64::MAX);
        let imported_executions_i64 =
            i64::try_from(imported_executions).map_err(|_| StorageError::Validation {
                field: "imported_executions",
                detail: "imported execution count exceeds SQLite signed 64-bit integer range"
                    .to_string(),
            })?;
        let dup_db_i64 = i64::try_from(dup_db_count).map_err(|_| StorageError::Validation {
            field: "duplicate_in_database_executions",
            detail: "duplicate count exceeds SQLite signed 64-bit integer range".to_string(),
        })?;
        let dup_file_i64 = i64::try_from(dup_file_count).map_err(|_| StorageError::Validation {
            field: "duplicate_in_file_executions",
            detail: "duplicate count exceeds SQLite signed 64-bit integer range".to_string(),
        })?;

        tx.execute(
            "INSERT INTO import_batches (
                batch_id, importer_id, mapping_id, mapping_name, row_mode,
                source_label, source_sha256, file_size_bytes, total_data_rows,
                imported_executions, duplicate_in_database_executions,
                duplicate_in_file_executions, status, imported_at_utc, undone_at_utc
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 'committed', ?13, NULL);",
            params![
                batch_id,
                live_preview.importer_id,
                live_preview.mapping_id,
                live_preview.mapping_name,
                row_mode_as_str(live_preview.row_mode),
                source_label,
                live_preview.source_sha256,
                file_size_i64,
                total_data_rows_i64,
                imported_executions_i64,
                dup_db_i64,
                dup_file_i64,
                now,
            ],
        )
        .map_err(map_sqlite_error)?;

        let mut account_summaries = Vec::with_capacity(account_counts.len());
        {
            let mut batch_acc_stmt = tx.prepare(
                "INSERT INTO import_batch_accounts (batch_id, account_id, imported_executions)
                 VALUES (?1, ?2, ?3);",
            )?;
            for (account_id, count) in &account_counts {
                let count_i64 = i64::try_from(*count).map_err(|_| StorageError::Validation {
                    field: "imported_executions",
                    detail:
                        "per-account execution count exceeds SQLite signed 64-bit integer range"
                            .to_string(),
                })?;
                batch_acc_stmt
                    .execute(params![batch_id, account_id, count_i64])
                    .map_err(map_sqlite_error)?;
                account_summaries.push(ImportBatchAccountSummary {
                    account_id: account_id.clone(),
                    imported_executions: *count,
                });
            }
        }

        let mut touched_groups: BTreeSet<(String, String)> = BTreeSet::new();
        {
            let mut fill_stmt = tx.prepare(
                "INSERT INTO fills (
                    account_id, contract, fill_id, order_id, sequence,
                    timestamp_utc, timestamp_secs, timestamp_subsec_nanos,
                    side, quantity, price, commission, fee, import_batch_id, created_at_utc
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15);",
            )?;
            for fill in validated_fills {
                let result = fill_stmt.execute(params![
                    fill.account_id,
                    fill.contract,
                    fill.fill_id,
                    fill.order_id,
                    fill.sequence_i64,
                    fill.timestamp_utc,
                    fill.timestamp_secs,
                    fill.timestamp_subsec_nanos,
                    side_as_str(fill.side),
                    fill.quantity,
                    fill.price,
                    fill.commission,
                    fill.fee,
                    batch_id,
                    now,
                ]);
                if let Err(err) = result {
                    if is_unique_or_pk_violation(&err) {
                        return Err(StorageError::DuplicateFill {
                            account_id: fill.account_id,
                            contract: fill.contract,
                            fill_id: fill.fill_id,
                        });
                    }
                    return Err(map_sqlite_error(err));
                }
                touched_groups.insert((fill.account_id, fill.contract));
            }
        }

        for (account_id, contract) in touched_groups {
            tx.execute(
                "UPDATE trade_risks
                 SET trade_id = NULL
                 WHERE account_id = ?1 AND contract = ?2;",
                params![account_id, contract],
            )?;
        }

        let calculation = recalculate_scope_in_tx(
            &tx,
            schema_version,
            RecalcScope::Accounts(&affected_accounts),
        )?;

        let new_db_fingerprint = compute_database_state_fingerprint_conn(&tx, schema_version)?;
        tx.commit()?;

        let batch = ImportBatchRecord {
            batch_id,
            importer_id: live_preview.importer_id,
            mapping_id: live_preview.mapping_id,
            mapping_name: live_preview.mapping_name,
            row_mode: live_preview.row_mode,
            source_label,
            source_sha256: live_preview.source_sha256,
            file_size_bytes: live_preview.file_size_bytes,
            total_data_rows,
            imported_executions,
            duplicate_in_database_executions: dup_db_count,
            duplicate_in_file_executions: dup_file_count,
            status: ImportBatchStatus::Committed,
            imported_at_utc: now,
            undone_at_utc: None,
            accounts: account_summaries,
        };

        Ok(ImportCommitResult {
            status: ImportCommitStatus::Committed,
            batch: Some(batch),
            imported_executions,
            duplicate_in_database_executions: dup_db_count,
            duplicate_in_file_executions: dup_file_count,
            affected_accounts: affected_accounts.into_iter().collect(),
            calculation: Some(calculation),
            database_state_fingerprint: new_db_fingerprint,
        })
    }

    /// Fetches a persisted import batch by `batch_id`.
    pub fn get_import_batch(
        &self,
        batch_id: &str,
    ) -> Result<Option<ImportBatchRecord>, StorageError> {
        if self.schema_version < 3 {
            return Ok(None);
        }
        load_import_batch_conn(&self.conn, batch_id)
    }

    /// Lists persisted import batches ordered newest-first (`rowid DESC, batch_id DESC`).
    pub fn list_import_batches(
        &self,
        include_undone: bool,
    ) -> Result<Vec<ImportBatchRecord>, StorageError> {
        if self.schema_version < 3 {
            return Ok(Vec::new());
        }
        let sql = if include_undone {
            "SELECT batch_id, importer_id, mapping_id, mapping_name, row_mode,
                    source_label, source_sha256, file_size_bytes, total_data_rows,
                    imported_executions, duplicate_in_database_executions,
                    duplicate_in_file_executions, status, imported_at_utc, undone_at_utc
             FROM import_batches
             ORDER BY rowid DESC, batch_id DESC;"
        } else {
            "SELECT batch_id, importer_id, mapping_id, mapping_name, row_mode,
                    source_label, source_sha256, file_size_bytes, total_data_rows,
                    imported_executions, duplicate_in_database_executions,
                    duplicate_in_file_executions, status, imported_at_utc, undone_at_utc
             FROM import_batches
             WHERE status = 'committed'
             ORDER BY rowid DESC, batch_id DESC;"
        };

        let mut accounts_by_batch: BTreeMap<String, Vec<ImportBatchAccountSummary>> =
            BTreeMap::new();
        {
            let mut acc_stmt = self.conn.prepare(
                "SELECT batch_id, account_id, imported_executions
                 FROM import_batch_accounts
                 ORDER BY batch_id ASC, account_id ASC;",
            )?;
            let acc_rows = acc_stmt.query_map([], read_import_batch_account_row)?;
            for row in acc_rows {
                let (bid, summary) = row??;
                accounts_by_batch.entry(bid).or_default().push(summary);
            }
        }

        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], read_import_batch_row)?;
        let mut batches = Vec::new();
        for row in rows {
            let mut record = row??;
            record.accounts = accounts_by_batch
                .remove(&record.batch_id)
                .unwrap_or_default();
            batches.push(record);
        }
        Ok(batches)
    }

    /// Atomically undoes a committed import batch in a single `BEGIN IMMEDIATE`
    /// transaction: deletes ONLY fills belonging to `batch_id`, preserves all
    /// manual fills and fills from other batches, recalculates affected
    /// accounts via `filljournal-calc`, and marks the batch as `undone`.
    pub fn undo_import_batch(
        &mut self,
        batch_id: &str,
    ) -> Result<UndoImportBatchResult, StorageError> {
        validate_identifier("batch_id", batch_id)?;
        if self.schema_version < 3 {
            return Err(StorageError::ImportBatchNotFound {
                batch_id: batch_id.to_string(),
            });
        }

        let schema_version = self.schema_version;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let mut batch = load_import_batch_conn(&tx, batch_id)?.ok_or_else(|| {
            StorageError::ImportBatchNotFound {
                batch_id: batch_id.to_string(),
            }
        })?;
        if batch.status == ImportBatchStatus::Undone {
            return Err(StorageError::ImportBatchAlreadyUndone {
                batch_id: batch_id.to_string(),
            });
        }

        let mut affected_accounts: BTreeSet<String> = BTreeSet::new();
        {
            let mut stmt = tx.prepare(
                "SELECT DISTINCT account_id FROM fills WHERE import_batch_id = ?1 ORDER BY account_id ASC;",
            )?;
            let rows = stmt.query_map(params![batch_id], |row| row.get::<_, String>(0))?;
            for row in rows {
                affected_accounts.insert(row?);
            }
        }
        for acc in &batch.accounts {
            let still_exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM accounts WHERE account_id = ?1);",
                params![acc.account_id],
                |row| row.get::<_, i64>(0).map(|v| v != 0),
            )?;
            if still_exists {
                affected_accounts.insert(acc.account_id.clone());
            }
        }

        let removed_usize = tx
            .execute(
                "DELETE FROM fills WHERE import_batch_id = ?1;",
                params![batch_id],
            )
            .map_err(map_sqlite_error)?;
        let removed_executions = u64::try_from(removed_usize).unwrap_or(u64::MAX);

        let calculation = recalculate_scope_in_tx(
            &tx,
            schema_version,
            RecalcScope::Accounts(&affected_accounts),
        )?;

        let undone_at_utc = current_utc_timestamp_string();
        tx.execute(
            "UPDATE import_batches
             SET status = 'undone', undone_at_utc = ?2
             WHERE batch_id = ?1;",
            params![batch_id, undone_at_utc],
        )
        .map_err(map_sqlite_error)?;

        let new_db_fingerprint = compute_database_state_fingerprint_conn(&tx, schema_version)?;
        tx.commit()?;

        batch.status = ImportBatchStatus::Undone;
        batch.undone_at_utc = Some(undone_at_utc);

        Ok(UndoImportBatchResult {
            batch,
            removed_executions,
            affected_accounts: affected_accounts.into_iter().collect(),
            calculation,
            database_state_fingerprint: new_db_fingerprint,
        })
    }

    /// Lists all reusable trade tags ordered deterministically by
    /// `normalized_name ASC, tag_id ASC` together with active trade counts,
    /// strictly in read-only mode.
    pub fn list_tags(&self) -> Result<Vec<TagRecord>, StorageError> {
        let _query_only = QueryOnlyGuard::enter(&self.conn, self.read_only)?;
        let _snapshot = ReadSnapshotGuard::enter(&self.conn)?;
        if self.schema_version < 4 {
            return Ok(Vec::new());
        }

        let mut stmt = self.conn.prepare(
            "SELECT tg.tag_id, tg.name, tg.created_at_utc, tg.updated_at_utc,
                    COUNT(t.trade_id) AS trade_count
             FROM tags tg
             LEFT JOIN trade_tags tt ON tt.tag_id = tg.tag_id
             LEFT JOIN trades t
               ON t.account_id = tt.account_id
              AND t.contract = tt.contract
              AND t.opening_fill_id = tt.opening_fill_id
             GROUP BY tg.tag_id, tg.name, tg.created_at_utc, tg.updated_at_utc
             ORDER BY tg.normalized_name ASC, tg.tag_id ASC;",
        )?;
        let rows = stmt.query_map([], read_tag_record_row)?;
        let mut tags = Vec::new();
        for row in rows {
            tags.push(row??);
        }
        Ok(tags)
    }

    /// Creates a new reusable trade tag (case-insensitively unique by name).
    pub fn create_tag(&mut self, input: &CreateTagInput) -> Result<TagRecord, StorageError> {
        if self.schema_version < 4 {
            return Err(StorageError::CorruptMigrationState {
                detail: format!(
                    "tags require schema v4 or newer (current schema is v{})",
                    self.schema_version
                ),
            });
        }
        let (name, normalized_name) = validate_tag_name("name", &input.name)?;
        let now = current_utc_timestamp_string();

        let result = self.conn.execute(
            "INSERT INTO tags (name, normalized_name, created_at_utc, updated_at_utc)
             VALUES (?1, ?2, ?3, ?4);",
            params![name, normalized_name, now, now],
        );
        if let Err(err) = result {
            if is_unique_or_pk_violation(&err) {
                return Err(StorageError::DuplicateTag { name });
            }
            return Err(map_sqlite_error(err));
        }

        let tag_id = self.conn.last_insert_rowid();
        Ok(TagRecord {
            tag_id,
            name,
            trade_count: 0,
            created_at_utc: now.clone(),
            updated_at_utc: now,
        })
    }

    /// Renames an existing trade tag while keeping all trade attachments intact.
    pub fn rename_tag(&mut self, input: &RenameTagInput) -> Result<TagRecord, StorageError> {
        if self.schema_version < 4 {
            return Err(StorageError::CorruptMigrationState {
                detail: format!(
                    "tags require schema v4 or newer (current schema is v{})",
                    self.schema_version
                ),
            });
        }
        let tag_id = validate_tag_id("tag_id", input.tag_id)?;
        let (name, normalized_name) = validate_tag_name("name", &input.name)?;
        let now = current_utc_timestamp_string();

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM tags WHERE tag_id = ?1);",
            params![tag_id],
            |row| row.get::<_, i64>(0).map(|v| v != 0),
        )?;
        if !exists {
            return Err(StorageError::TagNotFound { tag_id });
        }

        let result = tx.execute(
            "UPDATE tags
             SET name = ?2, normalized_name = ?3, updated_at_utc = ?4
             WHERE tag_id = ?1;",
            params![tag_id, name, normalized_name, now],
        );
        if let Err(err) = result {
            if is_unique_or_pk_violation(&err) {
                return Err(StorageError::DuplicateTag { name });
            }
            return Err(map_sqlite_error(err));
        }

        let updated =
            load_tag_by_id_conn(&tx, tag_id)?.ok_or(StorageError::TagNotFound { tag_id })?;
        tx.commit()?;
        Ok(updated)
    }

    /// Deletes a reusable tag and cascades removal of all trade attachments.
    pub fn delete_tag(&mut self, tag_id: i64) -> Result<bool, StorageError> {
        if self.schema_version < 4 {
            return Err(StorageError::TagNotFound { tag_id });
        }
        let tag_id = validate_tag_id("tag_id", tag_id)?;
        let affected = self
            .conn
            .execute("DELETE FROM tags WHERE tag_id = ?1;", params![tag_id])
            .map_err(map_sqlite_error)?;
        if affected == 0 {
            return Err(StorageError::TagNotFound { tag_id });
        }
        Ok(true)
    }

    /// Fetches attached tags and note for a trade verified against its full
    /// canonical [`TradeIdentity`] strictly in read-only mode.
    ///
    /// Returns `Ok(None)` when no persisted trade opens on
    /// `(account_id, contract, opening_fill_id)`, or
    /// `Err(StorageError::TradeIdentityMismatch)` when a trade opens on that
    /// fill with a different opening side, role, quantity, or currency.
    pub fn get_trade_annotations(
        &self,
        expected_identity: &TradeIdentity,
    ) -> Result<Option<TradeAnnotations>, StorageError> {
        let _ = expected_identity.validate_and_parse_quantity()?;
        let _query_only = QueryOnlyGuard::enter(&self.conn, self.read_only)?;
        let _snapshot = ReadSnapshotGuard::enter(&self.conn)?;

        let row = self
            .conn
            .query_row(
                "SELECT t.trade_id, t.account_id, t.contract, t.opening_fill_id,
                        t.side, t.currency, ol.role, ol.quantity
                 FROM trades t
                 LEFT JOIN trade_legs ol ON ol.trade_id = t.trade_id AND ol.leg_index = 0
                 WHERE t.account_id = ?1
                   AND t.contract = ?2
                   AND t.opening_fill_id = ?3;",
                params![
                    expected_identity.account_id,
                    expected_identity.contract,
                    expected_identity.opening_fill_id
                ],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, Option<String>>(6)?,
                        row.get::<_, Option<String>>(7)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            trade_id,
            account_id,
            contract,
            opening_fill_id,
            side_raw,
            currency,
            opening_role_raw,
            opening_quantity_raw,
        )) = row
        else {
            return Ok(None);
        };

        let opening_side = parse_position_side(&side_raw)?;
        let opening_role_str = opening_role_raw.ok_or_else(|| StorageError::CorruptData {
            context: "trade_legs.role",
            detail: format!("trade '{trade_id}' is missing opening leg index 0"),
        })?;
        let opening_quantity_str =
            opening_quantity_raw.ok_or_else(|| StorageError::CorruptData {
                context: "trade_legs.quantity",
                detail: format!("trade '{trade_id}' is missing opening leg index 0"),
            })?;
        let opening_role = parse_leg_role(&opening_role_str)?;
        let opening_quantity_dec =
            parse_stored_decimal("trade_legs.quantity", &opening_quantity_str)?;
        let live_identity = TradeIdentity {
            account_id,
            contract,
            opening_fill_id,
            opening_side,
            opening_role,
            opening_quantity: canonical_decimal_string(opening_quantity_dec),
            currency,
        };
        if !live_identity.matches(expected_identity)? {
            return Err(StorageError::TradeIdentityMismatch {
                expected: Box::new(expected_identity.clone()),
                actual: Box::new(live_identity),
            });
        }

        if self.schema_version < 4 {
            return Ok(Some(TradeAnnotations {
                trade_identity: live_identity,
                tags: Vec::new(),
                note: None,
            }));
        }

        let annotations = load_trade_annotations_conn(&self.conn, live_identity)?;
        Ok(Some(annotations))
    }

    /// Attaches an existing tag to a trade verified by its full canonical
    /// [`TradeIdentity`] inside a `BEGIN IMMEDIATE` transaction.
    ///
    /// Bound strictly to the trade's stable opening-fill identity
    /// `(account_id, contract, opening_fill_id)` so attachments survive
    /// recalculation, positional renumbering, batch undo, and instrument updates.
    pub fn attach_trade_tag(
        &mut self,
        input: &TradeTagMutationInput,
    ) -> Result<TradeAnnotations, StorageError> {
        if self.schema_version < 4 {
            return Err(StorageError::CorruptMigrationState {
                detail: format!(
                    "tags require schema v4 or newer (current schema is v{})",
                    self.schema_version
                ),
            });
        }
        let _ = input.expected_identity.validate_and_parse_quantity()?;
        let tag_id = validate_tag_id("tag_id", input.tag_id)?;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let tag_exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM tags WHERE tag_id = ?1);",
            params![tag_id],
            |row| row.get::<_, i64>(0).map(|v| v != 0),
        )?;
        if !tag_exists {
            return Err(StorageError::TagNotFound { tag_id });
        }

        let (_, live_identity) =
            verify_live_trade_identity_tx(&tx, self.schema_version, &input.expected_identity)?;
        let now = current_utc_timestamp_string();
        tx.execute(
            "INSERT OR IGNORE INTO trade_tags (
                account_id, contract, opening_fill_id, tag_id, attached_at_utc
             ) VALUES (?1, ?2, ?3, ?4, ?5);",
            params![
                live_identity.account_id,
                live_identity.contract,
                live_identity.opening_fill_id,
                tag_id,
                now
            ],
        )
        .map_err(map_sqlite_error)?;

        let annotations = load_trade_annotations_conn(&tx, live_identity)?;
        tx.commit()?;
        Ok(annotations)
    }

    /// Detaches an existing tag from a trade verified by its full canonical
    /// [`TradeIdentity`] inside a `BEGIN IMMEDIATE` transaction.
    pub fn detach_trade_tag(
        &mut self,
        input: &TradeTagMutationInput,
    ) -> Result<TradeAnnotations, StorageError> {
        if self.schema_version < 4 {
            return Err(StorageError::CorruptMigrationState {
                detail: format!(
                    "tags require schema v4 or newer (current schema is v{})",
                    self.schema_version
                ),
            });
        }
        let _ = input.expected_identity.validate_and_parse_quantity()?;
        let tag_id = validate_tag_id("tag_id", input.tag_id)?;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let tag_exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM tags WHERE tag_id = ?1);",
            params![tag_id],
            |row| row.get::<_, i64>(0).map(|v| v != 0),
        )?;
        if !tag_exists {
            return Err(StorageError::TagNotFound { tag_id });
        }

        let (_, live_identity) =
            verify_live_trade_identity_tx(&tx, self.schema_version, &input.expected_identity)?;
        tx.execute(
            "DELETE FROM trade_tags
             WHERE account_id = ?1
               AND contract = ?2
               AND opening_fill_id = ?3
               AND tag_id = ?4;",
            params![
                live_identity.account_id,
                live_identity.contract,
                live_identity.opening_fill_id,
                tag_id
            ],
        )
        .map_err(map_sqlite_error)?;

        let annotations = load_trade_annotations_conn(&tx, live_identity)?;
        tx.commit()?;
        Ok(annotations)
    }

    /// Creates or updates a plain-text / safe-Markdown note on a trade verified
    /// by its full canonical [`TradeIdentity`] inside a `BEGIN IMMEDIATE`
    /// transaction.
    ///
    /// Anchored to `(account_id, contract, opening_fill_id)` so the note
    /// survives recalculation, positional renumbering, batch undo, and
    /// instrument updates.
    pub fn set_trade_note(
        &mut self,
        input: &SetTradeNoteInput,
    ) -> Result<TradeNoteRecord, StorageError> {
        if self.schema_version < 4 {
            return Err(StorageError::CorruptMigrationState {
                detail: format!(
                    "trade notes require schema v4 or newer (current schema is v{})",
                    self.schema_version
                ),
            });
        }
        let _ = input.expected_identity.validate_and_parse_quantity()?;
        validate_trade_note_body("body", &input.body)?;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (_, live_identity) =
            verify_live_trade_identity_tx(&tx, self.schema_version, &input.expected_identity)?;
        let now = current_utc_timestamp_string();

        tx.execute(
            "INSERT INTO trade_notes (
                account_id, contract, opening_fill_id, body, created_at_utc, updated_at_utc
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT(account_id, contract, opening_fill_id) DO UPDATE SET
                 body = excluded.body,
                 updated_at_utc = excluded.updated_at_utc;",
            params![
                live_identity.account_id,
                live_identity.contract,
                live_identity.opening_fill_id,
                input.body,
                now
            ],
        )
        .map_err(map_sqlite_error)?;

        let record = tx
            .query_row(
                "SELECT account_id, contract, opening_fill_id, body, created_at_utc, updated_at_utc
                 FROM trade_notes
                 WHERE account_id = ?1 AND contract = ?2 AND opening_fill_id = ?3;",
                params![
                    live_identity.account_id,
                    live_identity.contract,
                    live_identity.opening_fill_id
                ],
                read_trade_note_row,
            )
            .map_err(map_sqlite_error)?;
        tx.commit()?;
        Ok(record)
    }

    /// Deletes a saved trade note on a trade verified by its full canonical
    /// [`TradeIdentity`] inside a `BEGIN IMMEDIATE` transaction.
    pub fn delete_trade_note(
        &mut self,
        expected_identity: &TradeIdentity,
    ) -> Result<bool, StorageError> {
        if self.schema_version < 4 {
            return Err(StorageError::TradeNoteNotFound {
                trade_id: format!(
                    "{}:{}:{}",
                    expected_identity.account_id,
                    expected_identity.contract,
                    expected_identity.opening_fill_id
                ),
            });
        }
        let _ = expected_identity.validate_and_parse_quantity()?;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (_, live_identity) =
            verify_live_trade_identity_tx(&tx, self.schema_version, expected_identity)?;

        let affected = tx
            .execute(
                "DELETE FROM trade_notes
                 WHERE account_id = ?1 AND contract = ?2 AND opening_fill_id = ?3;",
                params![
                    live_identity.account_id,
                    live_identity.contract,
                    live_identity.opening_fill_id
                ],
            )
            .map_err(map_sqlite_error)?;
        if affected == 0 {
            return Err(StorageError::TradeNoteNotFound {
                trade_id: format!(
                    "{}:{}:{}",
                    live_identity.account_id, live_identity.contract, live_identity.opening_fill_id
                ),
            });
        }

        tx.commit()?;
        Ok(true)
    }
}

enum ConfirmMappingSource<'a> {
    Profile(&'a CsvMappingProfile),
    ById(&'a str),
}

struct TxJournalLookup<'a> {
    tx: &'a Transaction<'a>,
    schema_version: u32,
    database_state_fingerprint: String,
}

impl JournalLookup for TxJournalLookup<'_> {
    fn fill_exists(
        &self,
        account_id: &str,
        contract: &str,
        fill_id: &str,
    ) -> Result<bool, ImportError> {
        let exists: i64 = self
            .tx
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM fills
                    WHERE account_id = ?1 AND contract = ?2 AND fill_id = ?3
                 );",
                params![account_id, contract, fill_id],
                |row| row.get(0),
            )
            .map_err(|err| ImportError::LookupError {
                detail: err.to_string(),
            })?;
        Ok(exists != 0)
    }

    fn account_exists(&self, account_id: &str) -> Result<bool, ImportError> {
        let exists: i64 = self
            .tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM accounts WHERE account_id = ?1);",
                params![account_id],
                |row| row.get(0),
            )
            .map_err(|err| ImportError::LookupError {
                detail: err.to_string(),
            })?;
        Ok(exists != 0)
    }

    fn contract_spec(&self, symbol: &str) -> Result<Option<ContractSpec>, ImportError> {
        let row = self
            .tx
            .query_row(
                "SELECT symbol, root_symbol, name, asset_class, currency,
                        multiplier, tick_size, created_at_utc, updated_at_utc
                 FROM instruments
                 WHERE symbol = ?1;",
                params![symbol],
                read_instrument_row,
            )
            .optional()
            .map_err(|err| ImportError::LookupError {
                detail: err.to_string(),
            })?;
        match row.transpose().map_err(|err| ImportError::LookupError {
            detail: err.to_string(),
        })? {
            None => Ok(None),
            Some(inst) => {
                inst.to_contract_spec()
                    .map(Some)
                    .map_err(|err| ImportError::LookupError {
                        detail: err.to_string(),
                    })
            }
        }
    }

    fn existing_fills_for_account(&self, account_id: &str) -> Result<Vec<Fill>, ImportError> {
        load_calc_fills_tx(self.tx, self.schema_version, Some(account_id)).map_err(|err| {
            ImportError::LookupError {
                detail: err.to_string(),
            }
        })
    }

    fn database_state_fingerprint(&self) -> Result<Option<String>, ImportError> {
        Ok(Some(self.database_state_fingerprint.clone()))
    }
}

impl JournalLookup for JournalStore {
    fn fill_exists(
        &self,
        account_id: &str,
        contract: &str,
        fill_id: &str,
    ) -> Result<bool, ImportError> {
        let exists: i64 = self
            .conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM fills
                    WHERE account_id = ?1 AND contract = ?2 AND fill_id = ?3
                 );",
                params![account_id, contract, fill_id],
                |row| row.get(0),
            )
            .map_err(|err| ImportError::LookupError {
                detail: err.to_string(),
            })?;
        Ok(exists != 0)
    }

    fn account_exists(&self, account_id: &str) -> Result<bool, ImportError> {
        let exists: i64 = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM accounts WHERE account_id = ?1);",
                params![account_id],
                |row| row.get(0),
            )
            .map_err(|err| ImportError::LookupError {
                detail: err.to_string(),
            })?;
        Ok(exists != 0)
    }

    fn contract_spec(&self, symbol: &str) -> Result<Option<ContractSpec>, ImportError> {
        let record = self
            .get_instrument(symbol)
            .map_err(|err| ImportError::LookupError {
                detail: err.to_string(),
            })?;
        match record {
            None => Ok(None),
            Some(inst) => {
                inst.to_contract_spec()
                    .map(Some)
                    .map_err(|err| ImportError::LookupError {
                        detail: err.to_string(),
                    })
            }
        }
    }

    fn existing_fills_for_account(&self, account_id: &str) -> Result<Vec<Fill>, ImportError> {
        let stored =
            self.list_fills(Some(account_id), None)
                .map_err(|err| ImportError::LookupError {
                    detail: err.to_string(),
                })?;
        stored
            .iter()
            .map(|fill| {
                fill.to_calc_fill().map_err(|err| ImportError::LookupError {
                    detail: err.to_string(),
                })
            })
            .collect()
    }

    fn database_state_fingerprint(&self) -> Result<Option<String>, ImportError> {
        compute_database_state_fingerprint_conn(&self.conn, self.schema_version)
            .map(Some)
            .map_err(|err| ImportError::LookupError {
                detail: err.to_string(),
            })
    }
}

fn resolve_csv_mapping_conn(
    conn: &Connection,
    schema_version: u32,
    mapping_id: &str,
) -> Result<CsvMappingProfile, StorageError> {
    if let Some(builtin) = get_builtin_csv_mapping(mapping_id) {
        return Ok(builtin);
    }
    if schema_version < 2 {
        return Err(StorageError::ImportMappingNotFound {
            mapping_id: mapping_id.to_string(),
        });
    }
    let row = conn
        .query_row(
            "SELECT mapping_id, name, description, source_format, row_mode,
                    mapping_schema_version, mapping_json, created_at_utc, updated_at_utc
             FROM import_mappings
             WHERE mapping_id = ?1;",
            params![mapping_id],
            read_import_mapping_row,
        )
        .optional()?;
    let record = row
        .transpose()?
        .ok_or_else(|| StorageError::ImportMappingNotFound {
            mapping_id: mapping_id.to_string(),
        })?;
    let profile = CsvMappingProfile::from_json_str(&record.mapping_json)?;
    Ok(profile)
}

fn generate_unique_batch_id_tx(
    tx: &Transaction<'_>,
    source_sha256: &str,
) -> Result<String, StorageError> {
    let prefix = &source_sha256[..source_sha256.len().min(12)];
    let mut seq: i64 = tx.query_row(
        "SELECT COALESCE(MAX(rowid), 0) + 1 FROM import_batches;",
        [],
        |row| row.get(0),
    )?;
    loop {
        let candidate = format!("imp-{seq:06}-{prefix}");
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM import_batches WHERE batch_id = ?1);",
            params![candidate],
            |row| row.get::<_, i64>(0).map(|v| v != 0),
        )?;
        if !exists {
            return Ok(candidate);
        }
        seq = seq
            .checked_add(1)
            .ok_or_else(|| StorageError::CorruptData {
                context: "import_batches.batch_id",
                detail: "import batch sequence counter overflow".to_string(),
            })?;
    }
}

fn load_import_batch_conn(
    conn: &Connection,
    batch_id: &str,
) -> Result<Option<ImportBatchRecord>, StorageError> {
    let row = conn
        .query_row(
            "SELECT batch_id, importer_id, mapping_id, mapping_name, row_mode,
                    source_label, source_sha256, file_size_bytes, total_data_rows,
                    imported_executions, duplicate_in_database_executions,
                    duplicate_in_file_executions, status, imported_at_utc, undone_at_utc
             FROM import_batches
             WHERE batch_id = ?1;",
            params![batch_id],
            read_import_batch_row,
        )
        .optional()?;
    let Some(mut record) = row.transpose()? else {
        return Ok(None);
    };

    let mut acc_stmt = conn.prepare(
        "SELECT batch_id, account_id, imported_executions
         FROM import_batch_accounts
         WHERE batch_id = ?1
         ORDER BY account_id ASC;",
    )?;
    let acc_rows = acc_stmt.query_map(params![batch_id], read_import_batch_account_row)?;
    for acc in acc_rows {
        let (_, summary) = acc??;
        record.accounts.push(summary);
    }

    Ok(Some(record))
}

pub(crate) fn read_import_batch_row(
    row: &Row<'_>,
) -> rusqlite::Result<Result<ImportBatchRecord, StorageError>> {
    let batch_id: String = row.get(0)?;
    let importer_id: String = row.get(1)?;
    let mapping_id: String = row.get(2)?;
    let mapping_name: String = row.get(3)?;
    let row_mode_raw: String = row.get(4)?;
    let source_label: String = row.get(5)?;
    let source_sha256: String = row.get(6)?;
    let file_size_bytes_raw: i64 = row.get(7)?;
    let total_data_rows_raw: i64 = row.get(8)?;
    let imported_executions_raw: i64 = row.get(9)?;
    let duplicate_in_db_raw: i64 = row.get(10)?;
    let duplicate_in_file_raw: i64 = row.get(11)?;
    let status_raw: String = row.get(12)?;
    let imported_at_utc: String = row.get(13)?;
    let undone_at_utc: Option<String> = row.get(14)?;

    Ok((|| {
        let row_mode = parse_row_mode(&row_mode_raw)?;
        let status = ImportBatchStatus::from_str(&status_raw)?;
        Ok(ImportBatchRecord {
            batch_id,
            importer_id,
            mapping_id,
            mapping_name,
            row_mode,
            source_label,
            source_sha256,
            file_size_bytes: decode_non_negative_u64(
                "import_batches.file_size_bytes",
                file_size_bytes_raw,
            )?,
            total_data_rows: decode_non_negative_u64(
                "import_batches.total_data_rows",
                total_data_rows_raw,
            )?,
            imported_executions: decode_non_negative_u64(
                "import_batches.imported_executions",
                imported_executions_raw,
            )?,
            duplicate_in_database_executions: decode_non_negative_u64(
                "import_batches.duplicate_in_database_executions",
                duplicate_in_db_raw,
            )?,
            duplicate_in_file_executions: decode_non_negative_u64(
                "import_batches.duplicate_in_file_executions",
                duplicate_in_file_raw,
            )?,
            status,
            imported_at_utc,
            undone_at_utc,
            accounts: Vec::new(),
        })
    })())
}

pub(crate) fn read_import_batch_account_row(
    row: &Row<'_>,
) -> rusqlite::Result<Result<(String, ImportBatchAccountSummary), StorageError>> {
    let batch_id: String = row.get(0)?;
    let account_id: String = row.get(1)?;
    let count_raw: i64 = row.get(2)?;
    Ok((|| {
        let imported_executions =
            decode_non_negative_u64("import_batch_accounts.imported_executions", count_raw)?;
        Ok((
            batch_id,
            ImportBatchAccountSummary {
                account_id,
                imported_executions,
            },
        ))
    })())
}

pub(crate) fn decode_non_negative_u64(
    context: &'static str,
    value: i64,
) -> Result<u64, StorageError> {
    u64::try_from(value).map_err(|_| StorageError::CorruptData {
        context,
        detail: format!("negative integer value {value}"),
    })
}

fn hash_table_rows(
    conn: &Connection,
    hasher: &mut Sha256Hasher,
    tag: &[u8],
    sql: &str,
) -> Result<(), StorageError> {
    hasher.update_tag(tag);
    let mut stmt = conn.prepare(sql)?;
    let col_count = stmt.column_count();
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        hasher.update(&[0xFE]);
        for col_idx in 0..col_count {
            match row.get_ref(col_idx)? {
                rusqlite::types::ValueRef::Null => hasher.update(&[0]),
                rusqlite::types::ValueRef::Integer(value) => hasher.update_i64(value),
                rusqlite::types::ValueRef::Real(value) => {
                    hasher.update(&[4]);
                    hasher.update(&value.to_bits().to_be_bytes());
                }
                rusqlite::types::ValueRef::Text(bytes) => {
                    hasher.update(&[1]);
                    let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
                    hasher.update(&len.to_be_bytes());
                    hasher.update(bytes);
                }
                rusqlite::types::ValueRef::Blob(bytes) => {
                    hasher.update(&[5]);
                    let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
                    hasher.update(&len.to_be_bytes());
                    hasher.update(bytes);
                }
            }
        }
    }
    Ok(())
}

/// Computes a deterministic SHA-256 fingerprint over all persisted journal
/// tables and columns using O(1) streaming memory so confirmation can guarantee
/// the database did not change between preview and confirmation.
pub(crate) fn compute_database_state_fingerprint_conn(
    conn: &Connection,
    schema_version: u32,
) -> Result<String, StorageError> {
    let mut hasher = Sha256Hasher::new();
    hasher.update_tag(b"filljournal-db-state-v2");
    hasher.update_u32(schema_version);
    let user_version: i64 = conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?;
    hasher.update_i64(user_version);

    hash_table_rows(
        conn,
        &mut hasher,
        b"schema_migrations",
        "SELECT * FROM schema_migrations ORDER BY version ASC;",
    )?;
    hash_table_rows(
        conn,
        &mut hasher,
        b"accounts",
        "SELECT * FROM accounts ORDER BY account_id ASC;",
    )?;
    hash_table_rows(
        conn,
        &mut hasher,
        b"instruments",
        "SELECT * FROM instruments ORDER BY symbol ASC;",
    )?;
    hash_table_rows(
        conn,
        &mut hasher,
        b"fills",
        "SELECT * FROM fills ORDER BY id ASC;",
    )?;
    hash_table_rows(
        conn,
        &mut hasher,
        b"trade_risks",
        "SELECT * FROM trade_risks ORDER BY account_id ASC, contract ASC, opening_fill_id ASC;",
    )?;
    hash_table_rows(
        conn,
        &mut hasher,
        b"trades",
        "SELECT * FROM trades ORDER BY trade_id ASC;",
    )?;
    hash_table_rows(
        conn,
        &mut hasher,
        b"trade_legs",
        "SELECT * FROM trade_legs ORDER BY trade_id ASC, leg_index ASC;",
    )?;
    hash_table_rows(
        conn,
        &mut hasher,
        b"positions",
        "SELECT * FROM positions ORDER BY account_id ASC, contract ASC;",
    )?;

    if schema_version >= 2 {
        hash_table_rows(
            conn,
            &mut hasher,
            b"import_mappings",
            "SELECT * FROM import_mappings ORDER BY mapping_id ASC;",
        )?;
    }

    if schema_version >= 3 {
        hash_table_rows(
            conn,
            &mut hasher,
            b"import_batches",
            "SELECT * FROM import_batches ORDER BY batch_id ASC;",
        )?;
        hash_table_rows(
            conn,
            &mut hasher,
            b"import_batch_accounts",
            "SELECT * FROM import_batch_accounts ORDER BY batch_id ASC, account_id ASC;",
        )?;
    }

    if schema_version >= 4 {
        hash_table_rows(
            conn,
            &mut hasher,
            b"tags",
            "SELECT * FROM tags ORDER BY tag_id ASC;",
        )?;
        hash_table_rows(
            conn,
            &mut hasher,
            b"trade_tags",
            "SELECT * FROM trade_tags ORDER BY account_id ASC, contract ASC, opening_fill_id ASC, tag_id ASC;",
        )?;
        hash_table_rows(
            conn,
            &mut hasher,
            b"trade_notes",
            "SELECT * FROM trade_notes ORDER BY account_id ASC, contract ASC, opening_fill_id ASC;",
        )?;
    }

    Ok(hasher.finalize())
}

fn builtin_profile_to_stored(
    profile: &CsvMappingProfile,
) -> Result<StoredImportMapping, StorageError> {
    let mapping_json = profile.to_json_pretty()?;
    Ok(StoredImportMapping {
        mapping_id: profile.mapping_id.clone(),
        name: profile.name.clone(),
        description: profile.description.clone(),
        source_format: "csv".to_string(),
        row_mode: profile.row_mode(),
        mapping_schema_version: profile.schema_version,
        mapping_json,
        is_built_in: true,
        created_at_utc: None,
        updated_at_utc: None,
    })
}

fn row_mode_as_str(mode: RowMode) -> &'static str {
    match mode {
        RowMode::Execution => "execution",
        RowMode::CompletedTrade => "completedTrade",
    }
}

fn parse_row_mode(raw: &str) -> Result<RowMode, StorageError> {
    match raw {
        "execution" => Ok(RowMode::Execution),
        "completedTrade" => Ok(RowMode::CompletedTrade),
        other => Err(StorageError::CorruptData {
            context: "import_mappings.row_mode",
            detail: format!("invalid row_mode '{other}'"),
        }),
    }
}

pub(crate) fn read_import_mapping_row(
    row: &Row<'_>,
) -> rusqlite::Result<Result<StoredImportMapping, StorageError>> {
    let mapping_id: String = row.get(0)?;
    let name: String = row.get(1)?;
    let description: Option<String> = row.get(2)?;
    let source_format: String = row.get(3)?;
    let row_mode_raw: String = row.get(4)?;
    let schema_ver_raw: i64 = row.get(5)?;
    let mapping_json: String = row.get(6)?;
    let created_at_utc: String = row.get(7)?;
    let updated_at_utc: String = row.get(8)?;

    Ok((|| {
        let row_mode = parse_row_mode(&row_mode_raw)?;
        let mapping_schema_version =
            u32::try_from(schema_ver_raw).map_err(|_| StorageError::CorruptData {
                context: "import_mappings.mapping_schema_version",
                detail: format!("invalid mapping schema version {schema_ver_raw}"),
            })?;
        Ok(StoredImportMapping {
            mapping_id,
            name,
            description,
            source_format,
            row_mode,
            mapping_schema_version,
            mapping_json,
            is_built_in: false,
            created_at_utc: Some(created_at_utc),
            updated_at_utc: Some(updated_at_utc),
        })
    })())
}

struct ValidatedFill {
    fill_id: String,
    order_id: Option<String>,
    sequence: Option<u64>,
    sequence_i64: Option<i64>,
    timestamp_utc: String,
    timestamp_secs: i64,
    timestamp_subsec_nanos: i64,
    account_id: String,
    contract: String,
    side: Side,
    quantity: String,
    price: String,
    commission: Option<String>,
    fee: Option<String>,
}

fn validate_new_fill(input: &NewFillInput) -> Result<ValidatedFill, StorageError> {
    validate_identifier("fill_id", &input.fill_id)?;
    validate_identifier("account_id", &input.account_id)?;
    validate_identifier("contract", &input.contract)?;

    let order_id = match &input.order_id {
        None => None,
        Some(raw) => {
            validate_identifier("order_id", raw)?;
            Some(raw.clone())
        }
    };

    let sequence_i64 = validate_sequence(input.sequence)?;

    let ts = UtcTimestamp::parse_rfc3339_utc(&input.timestamp_utc).map_err(|source| {
        StorageError::TimestampParse {
            field: "timestamp_utc",
            source,
        }
    })?;
    let timestamp_secs =
        i64::try_from(ts.as_unix_secs()).map_err(|_| StorageError::Validation {
            field: "timestamp_utc",
            detail: "timestamp seconds outside 64-bit signed integer range".to_string(),
        })?;
    let timestamp_subsec_nanos = i64::from(ts.subsec_nanos());

    let quantity_dec =
        parse_fill_quantity(&input.quantity).map_err(|source| StorageError::DecimalParse {
            field: "quantity",
            source,
        })?;
    let price_dec =
        parse_fill_price(&input.price).map_err(|source| StorageError::DecimalParse {
            field: "price",
            source,
        })?;
    let commission = match &input.commission {
        None => None,
        Some(raw) => {
            let dec = parse_fill_cost(raw).map_err(|source| StorageError::DecimalParse {
                field: "commission",
                source,
            })?;
            Some(canonical_decimal_string(dec))
        }
    };
    let fee = match &input.fee {
        None => None,
        Some(raw) => {
            let dec = parse_fill_cost(raw).map_err(|source| StorageError::DecimalParse {
                field: "fee",
                source,
            })?;
            Some(canonical_decimal_string(dec))
        }
    };

    Ok(ValidatedFill {
        fill_id: input.fill_id.clone(),
        order_id,
        sequence: input.sequence,
        sequence_i64,
        timestamp_utc: ts.to_string(),
        timestamp_secs,
        timestamp_subsec_nanos,
        account_id: input.account_id.clone(),
        contract: input.contract.clone(),
        side: input.side,
        quantity: canonical_decimal_string(quantity_dec),
        price: canonical_decimal_string(price_dec),
        commission,
        fee,
    })
}

enum RecalcScope<'a> {
    All,
    Accounts(&'a BTreeSet<String>),
}

pub(crate) fn recalculate_all_in_tx(
    tx: &Transaction<'_>,
    schema_version: u32,
) -> Result<CalculationOutput, StorageError> {
    recalculate_scope_in_tx(tx, schema_version, RecalcScope::All)
}

fn recalculate_account_in_tx(
    tx: &Transaction<'_>,
    schema_version: u32,
    account_id: &str,
) -> Result<CalculationOutput, StorageError> {
    let mut accounts = BTreeSet::new();
    accounts.insert(account_id.to_string());
    recalculate_scope_in_tx(tx, schema_version, RecalcScope::Accounts(&accounts))
}

fn recalculate_scope_in_tx(
    tx: &Transaction<'_>,
    schema_version: u32,
    scope: RecalcScope<'_>,
) -> Result<CalculationOutput, StorageError> {
    if let RecalcScope::Accounts(accounts) = scope {
        if accounts.is_empty() {
            return Ok(CalculationOutput {
                positions: Vec::new(),
                trades: Vec::new(),
                currency_summaries: Vec::new(),
                account_currency_summaries: Vec::new(),
            });
        }
    }

    let contracts = load_contract_specs_tx(tx)?;
    let fills = match scope {
        RecalcScope::All => load_calc_fills_tx(tx, schema_version, None)?,
        RecalcScope::Accounts(accounts) => {
            let mut all = Vec::new();
            for account_id in accounts {
                all.extend(load_calc_fills_tx(tx, schema_version, Some(account_id))?);
            }
            all
        }
    };
    let anchored_risks = match scope {
        RecalcScope::All => load_anchored_trade_risks_tx(tx, None)?,
        RecalcScope::Accounts(accounts) => {
            let mut all = Vec::new();
            for account_id in accounts {
                all.extend(load_anchored_trade_risks_tx(tx, Some(account_id))?);
            }
            all
        }
    };

    // Pass 1: Reconstruct trades from stored fills to obtain each trade's current
    // positional `trade_id` and canonical `TradeIdentity`.
    let base_output = calculate_positions_and_trades(&fills, &contracts)?;

    let mut trade_by_anchor: BTreeMap<(&str, &str, &str), (&Trade, TradeIdentity)> =
        BTreeMap::new();
    for trade in &base_output.trades {
        let identity = TradeIdentity::from_trade(trade)?;
        trade_by_anchor.insert(
            (
                trade.account_id.as_str(),
                trade.contract.as_str(),
                trade.legs[0].fill_id.as_str(),
            ),
            (trade, identity),
        );
    }

    let mut resolved_risks: Vec<TradeRisk> = Vec::new();
    let mut updated_trade_id_bindings: Vec<(&str, &str, &str, String)> = Vec::new();

    for anchored in &anchored_risks {
        // Defense-in-depth account-boundary check even against raw SQL tampering.
        if let Some(existing_tid) = anchored.trade_id.as_deref() {
            if let Some((encoded_acc, _, _)) = parse_trade_id_parts(existing_tid) {
                if encoded_acc != anchored.account_id {
                    return Err(StorageError::TradeAccountMismatch {
                        trade_id: existing_tid.to_string(),
                        expected_account_id: encoded_acc,
                        actual_account_id: anchored.account_id.clone(),
                    });
                }
            }
        }

        let key = (
            anchored.account_id.as_str(),
            anchored.contract.as_str(),
            anchored.opening_fill_id.as_str(),
        );
        if let Some((matched_trade, live_identity)) = trade_by_anchor.get(&key) {
            if live_identity.matches(&anchored.trade_identity)? {
                resolved_risks
                    .push(anchored.to_calc_trade_risk_for(matched_trade.trade_id.clone())?);
                updated_trade_id_bindings.push((
                    anchored.account_id.as_str(),
                    anchored.contract.as_str(),
                    anchored.opening_fill_id.as_str(),
                    matched_trade.trade_id.clone(),
                ));
            }
        }
    }

    // Pass 2: Compute final trades, positions, R-multiples, and summaries strictly
    // inside `filljournal-calc` using only verified, account-scoped, fingerprint-matched risks.
    let output = if resolved_risks.is_empty() {
        base_output
    } else {
        calculate_positions_and_trades_with_risks(&fills, &contracts, &resolved_risks)?
    };

    // Clear trade_id bindings in scope first so positional shifts (e.g. #1 -> #2, #2 -> #3)
    // never collide on the partial unique index, and any invalidated anchors remain NULL.
    match scope {
        RecalcScope::All => {
            tx.execute("UPDATE trade_risks SET trade_id = NULL;", [])?;
            tx.execute("DELETE FROM positions;", [])?;
            tx.execute("DELETE FROM trades;", [])?;
        }
        RecalcScope::Accounts(accounts) => {
            for account_id in accounts {
                tx.execute(
                    "UPDATE trade_risks SET trade_id = NULL WHERE account_id = ?1;",
                    params![account_id],
                )?;
                tx.execute(
                    "DELETE FROM positions WHERE account_id = ?1;",
                    params![account_id],
                )?;
                tx.execute(
                    "DELETE FROM trades WHERE account_id = ?1;",
                    params![account_id],
                )?;
            }
        }
    }

    {
        let mut update_risk_stmt = tx.prepare(
            "UPDATE trade_risks
             SET trade_id = ?4
             WHERE account_id = ?1 AND contract = ?2 AND opening_fill_id = ?3;",
        )?;
        for (account_id, contract, opening_fill_id, new_trade_id) in updated_trade_id_bindings {
            update_risk_stmt.execute(params![
                account_id,
                contract,
                opening_fill_id,
                new_trade_id
            ])?;
        }
    }

    persist_output_in_tx(tx, &output)?;
    Ok(output)
}

fn verify_live_trade_identity_tx(
    tx: &Transaction<'_>,
    schema_version: u32,
    expected: &TradeIdentity,
) -> Result<(Trade, TradeIdentity), StorageError> {
    let contracts = load_contract_specs_tx(tx)?;
    let account_fills = load_calc_fills_tx(tx, schema_version, Some(&expected.account_id))?;
    let account_calc = calculate_positions_and_trades(&account_fills, &contracts)?;
    let trade = account_calc
        .trades
        .into_iter()
        .find(|trade| {
            trade.account_id == expected.account_id
                && trade.contract == expected.contract
                && trade
                    .legs
                    .first()
                    .is_some_and(|leg| leg.fill_id == expected.opening_fill_id)
        })
        .ok_or_else(|| StorageError::TradeNotFound {
            trade_id: format!(
                "{}:{}:{}",
                expected.account_id, expected.contract, expected.opening_fill_id
            ),
            account_id: expected.account_id.clone(),
        })?;

    let live_identity = TradeIdentity::from_trade(&trade)?;
    if !live_identity.matches(expected)? {
        return Err(StorageError::TradeIdentityMismatch {
            expected: Box::new(expected.clone()),
            actual: Box::new(live_identity),
        });
    }
    Ok((trade, live_identity))
}

fn load_tag_by_id_conn(conn: &Connection, tag_id: i64) -> Result<Option<TagRecord>, StorageError> {
    let row = conn
        .query_row(
            "SELECT tg.tag_id, tg.name, tg.created_at_utc, tg.updated_at_utc,
                    COUNT(t.trade_id) AS trade_count
             FROM tags tg
             LEFT JOIN trade_tags tt ON tt.tag_id = tg.tag_id
             LEFT JOIN trades t
               ON t.account_id = tt.account_id
              AND t.contract = tt.contract
              AND t.opening_fill_id = tt.opening_fill_id
             WHERE tg.tag_id = ?1
             GROUP BY tg.tag_id, tg.name, tg.created_at_utc, tg.updated_at_utc;",
            params![tag_id],
            read_tag_record_row,
        )
        .optional()?;
    row.transpose()
}

fn read_tag_record_row(row: &Row<'_>) -> rusqlite::Result<Result<TagRecord, StorageError>> {
    let tag_id: i64 = row.get(0)?;
    let name: String = row.get(1)?;
    let created_at_utc: String = row.get(2)?;
    let updated_at_utc: String = row.get(3)?;
    let trade_count_raw: i64 = row.get(4)?;
    Ok((|| {
        let trade_count = decode_non_negative_u64("tags.trade_count", trade_count_raw)?;
        Ok(TagRecord {
            tag_id,
            name,
            trade_count,
            created_at_utc,
            updated_at_utc,
        })
    })())
}

pub(crate) fn read_trade_note_row(row: &Row<'_>) -> rusqlite::Result<TradeNoteRecord> {
    Ok(TradeNoteRecord {
        account_id: row.get(0)?,
        contract: row.get(1)?,
        opening_fill_id: row.get(2)?,
        body: row.get(3)?,
        created_at_utc: row.get(4)?,
        updated_at_utc: row.get(5)?,
    })
}

fn load_trade_annotations_conn(
    conn: &Connection,
    trade_identity: TradeIdentity,
) -> Result<TradeAnnotations, StorageError> {
    let mut tags = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT tg.tag_id, tg.name
             FROM trade_tags tt
             INNER JOIN tags tg ON tg.tag_id = tt.tag_id
             WHERE tt.account_id = ?1
               AND tt.contract = ?2
               AND tt.opening_fill_id = ?3
             ORDER BY tg.normalized_name ASC, tg.tag_id ASC;",
        )?;
        let rows = stmt.query_map(
            params![
                trade_identity.account_id,
                trade_identity.contract,
                trade_identity.opening_fill_id
            ],
            |row| {
                Ok(TagSummary {
                    tag_id: row.get(0)?,
                    name: row.get(1)?,
                })
            },
        )?;
        for row in rows {
            tags.push(row?);
        }
    }

    let note = conn
        .query_row(
            "SELECT account_id, contract, opening_fill_id, body, created_at_utc, updated_at_utc
             FROM trade_notes
             WHERE account_id = ?1 AND contract = ?2 AND opening_fill_id = ?3;",
            params![
                trade_identity.account_id,
                trade_identity.contract,
                trade_identity.opening_fill_id
            ],
            read_trade_note_row,
        )
        .optional()?;

    Ok(TradeAnnotations {
        trade_identity,
        tags,
        note,
    })
}

fn load_contract_specs_tx(tx: &Transaction<'_>) -> Result<Vec<ContractSpec>, StorageError> {
    let mut stmt = tx.prepare(
        "SELECT symbol, root_symbol, name, asset_class, currency,
                multiplier, tick_size, created_at_utc, updated_at_utc
         FROM instruments
         ORDER BY symbol ASC;",
    )?;
    let rows = stmt.query_map([], read_instrument_row)?;
    let mut specs = Vec::new();
    for row in rows {
        let record = row??;
        specs.push(record.to_contract_spec()?);
    }
    Ok(specs)
}

fn load_calc_fills_tx(
    tx: &Transaction<'_>,
    schema_version: u32,
    account_id: Option<&str>,
) -> Result<Vec<Fill>, StorageError> {
    let sql = if schema_version >= 3 {
        "SELECT id, fill_id, order_id, sequence, timestamp_utc,
                account_id, contract, side, quantity, price,
                commission, fee, import_batch_id, created_at_utc
         FROM fills
         WHERE (?1 IS NULL OR account_id = ?1)
         ORDER BY timestamp_secs ASC,
                  timestamp_subsec_nanos ASC,
                  (sequence IS NULL) ASC,
                  sequence ASC,
                  fill_id ASC,
                  account_id ASC,
                  contract ASC;"
    } else {
        "SELECT id, fill_id, order_id, sequence, timestamp_utc,
                account_id, contract, side, quantity, price,
                commission, fee, NULL, created_at_utc
         FROM fills
         WHERE (?1 IS NULL OR account_id = ?1)
         ORDER BY timestamp_secs ASC,
                  timestamp_subsec_nanos ASC,
                  (sequence IS NULL) ASC,
                  sequence ASC,
                  fill_id ASC,
                  account_id ASC,
                  contract ASC;"
    };
    let mut stmt = tx.prepare(sql)?;
    let rows = stmt.query_map(params![account_id], read_fill_row)?;
    let mut fills = Vec::new();
    for row in rows {
        let stored = row??;
        fills.push(stored.to_calc_fill()?);
    }
    Ok(fills)
}

pub(crate) fn read_stored_trade_risk_row(
    row: &Row<'_>,
) -> rusqlite::Result<Result<StoredTradeRisk, StorageError>> {
    let trade_id: Option<String> = row.get(0)?;
    let account_id: String = row.get(1)?;
    let contract: String = row.get(2)?;
    let opening_fill_id: String = row.get(3)?;
    let opening_side_raw: String = row.get(4)?;
    let opening_role_raw: String = row.get(5)?;
    let opening_quantity_raw: String = row.get(6)?;
    let currency: String = row.get(7)?;
    let initial_risk: Option<String> = row.get(8)?;
    let updated_at_utc: String = row.get(9)?;

    Ok((|| -> Result<StoredTradeRisk, StorageError> {
        let opening_side = parse_position_side(&opening_side_raw)?;
        let opening_role = parse_leg_role(&opening_role_raw)?;
        let opening_quantity_dec =
            parse_stored_decimal("trade_risks.opening_quantity", &opening_quantity_raw)?;
        let trade_identity = TradeIdentity {
            account_id: account_id.clone(),
            contract: contract.clone(),
            opening_fill_id: opening_fill_id.clone(),
            opening_side,
            opening_role,
            opening_quantity: canonical_decimal_string(opening_quantity_dec),
            currency: currency.clone(),
        };
        Ok(StoredTradeRisk {
            trade_id,
            account_id,
            contract,
            opening_fill_id,
            trade_identity,
            currency,
            initial_risk,
            updated_at_utc,
        })
    })())
}

fn load_single_trade_risk_identity_tx(
    tx: &Transaction<'_>,
    account_id: &str,
    contract: &str,
    opening_fill_id: &str,
) -> Result<Option<TradeIdentity>, StorageError> {
    let row = tx
        .query_row(
            "SELECT trade_id, account_id, contract, opening_fill_id,
                    opening_side, opening_role, opening_quantity,
                    currency, initial_risk, updated_at_utc
             FROM trade_risks
             WHERE account_id = ?1 AND contract = ?2 AND opening_fill_id = ?3;",
            params![account_id, contract, opening_fill_id],
            read_stored_trade_risk_row,
        )
        .optional()?;
    match row {
        None => Ok(None),
        Some(parsed) => Ok(Some(parsed?.trade_identity)),
    }
}

fn load_anchored_trade_risks_tx(
    tx: &Transaction<'_>,
    account_id: Option<&str>,
) -> Result<Vec<StoredTradeRisk>, StorageError> {
    let mut stmt = tx.prepare(
        "SELECT trade_id, account_id, contract, opening_fill_id,
                opening_side, opening_role, opening_quantity,
                currency, initial_risk, updated_at_utc
         FROM trade_risks
         WHERE (?1 IS NULL OR account_id = ?1)
         ORDER BY account_id ASC, contract ASC, opening_fill_id ASC;",
    )?;
    let rows = stmt.query_map(params![account_id], read_stored_trade_risk_row)?;

    let mut risks = Vec::new();
    for row in rows {
        risks.push(row??);
    }
    Ok(risks)
}

fn persist_output_in_tx(
    tx: &Transaction<'_>,
    output: &CalculationOutput,
) -> Result<(), StorageError> {
    let mut trade_stmt = tx.prepare(
        "INSERT INTO trades (
            trade_id, account_id, contract, instrument, currency, contract_multiplier,
            side, status, opened_at_utc, opened_at_secs, opened_at_subsec_nanos,
            opening_sequence, opening_fill_id, closed_at_utc,
            entry_quantity, exit_quantity, open_quantity, max_quantity,
            average_entry_price, open_average_entry_price, average_exit_price,
            entry_notional, exit_notional, realized_gross_pnl,
            realized_commission_state, realized_commission,
            realized_fee_state, realized_fee,
            realized_cost_state, realized_cost,
            realized_net_pnl_state, realized_net_pnl,
            open_commission_state, open_commission,
            open_fee_state, open_fee,
            open_cost_state, open_cost,
            initial_risk, r_multiple_state, r_multiple,
            has_missing_fee, has_missing_cost
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6,
            ?7, ?8, ?9, ?10, ?11,
            ?12, ?13, ?14,
            ?15, ?16, ?17, ?18,
            ?19, ?20, ?21,
            ?22, ?23, ?24,
            ?25, ?26,
            ?27, ?28,
            ?29, ?30,
            ?31, ?32,
            ?33, ?34,
            ?35, ?36,
            ?37, ?38,
            ?39, ?40, ?41,
            ?42, ?43
         );",
    )?;

    let mut leg_stmt = tx.prepare(
        "INSERT INTO trade_legs (
            trade_id, leg_index, account_id, contract, fill_id, order_id, sequence,
            timestamp_utc, side, role, quantity, fill_quantity, price, notional_value,
            matched_entry_price, position_quantity_after, position_average_entry_price_after,
            commission, fee,
            allocated_commission_state, allocated_commission,
            allocated_fee_state, allocated_fee,
            allocated_cost_state, allocated_cost,
            matched_entry_cost_state, matched_entry_cost,
            realized_gross_pnl,
            realized_cost_state, realized_cost,
            realized_net_pnl_state, realized_net_pnl
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7,
            ?8, ?9, ?10, ?11, ?12, ?13, ?14,
            ?15, ?16, ?17,
            ?18, ?19,
            ?20, ?21,
            ?22, ?23,
            ?24, ?25,
            ?26, ?27,
            ?28,
            ?29, ?30,
            ?31, ?32
         );",
    )?;

    for trade in &output.trades {
        let opening_leg = trade
            .legs
            .first()
            .ok_or_else(|| StorageError::CorruptData {
                context: "CalculationOutput.trades",
                detail: format!("trade '{}' has no legs", trade.trade_id),
            })?;
        let opened_at_secs = i64::try_from(trade.opened_at.as_unix_secs()).map_err(|_| {
            StorageError::CorruptData {
                context: "trades.opened_at",
                detail: format!("trade '{}' opened_at out of i64 range", trade.trade_id),
            }
        })?;
        let opened_at_subsec_nanos = i64::from(trade.opened_at.subsec_nanos());
        let opening_sequence = validate_sequence(opening_leg.sequence)?;

        let (realized_commission_state, realized_commission) =
            encode_monetary_amount(trade.realized_commission);
        let (realized_fee_state, realized_fee) = encode_monetary_amount(trade.realized_fee);
        let (realized_cost_state, realized_cost) = encode_monetary_amount(trade.realized_cost);
        let (realized_net_pnl_state, realized_net_pnl) =
            encode_monetary_amount(trade.realized_net_pnl);
        let (open_commission_state, open_commission) =
            encode_monetary_amount(trade.open_commission);
        let (open_fee_state, open_fee) = encode_monetary_amount(trade.open_fee);
        let (open_cost_state, open_cost) = encode_monetary_amount(trade.open_cost);
        let (r_multiple_state, r_multiple) = encode_r_multiple(trade.r_multiple);

        trade_stmt.execute(params![
            trade.trade_id,
            trade.account_id,
            trade.contract,
            trade.instrument,
            trade.currency,
            trade.contract_multiplier.to_string(),
            position_side_as_str(trade.side),
            trade_status_as_str(trade.status),
            trade.opened_at.to_string(),
            opened_at_secs,
            opened_at_subsec_nanos,
            opening_sequence,
            opening_leg.fill_id,
            trade.closed_at.map(|ts| ts.to_string()),
            trade.entry_quantity.to_string(),
            trade.exit_quantity.to_string(),
            trade.open_quantity.to_string(),
            trade.max_quantity.to_string(),
            trade.average_entry_price.to_string(),
            trade.open_average_entry_price.map(|v| v.to_string()),
            trade.average_exit_price.map(|v| v.to_string()),
            trade.entry_notional.to_string(),
            trade.exit_notional.to_string(),
            trade.realized_gross_pnl.to_string(),
            realized_commission_state,
            realized_commission,
            realized_fee_state,
            realized_fee,
            realized_cost_state,
            realized_cost,
            realized_net_pnl_state,
            realized_net_pnl,
            open_commission_state,
            open_commission,
            open_fee_state,
            open_fee,
            open_cost_state,
            open_cost,
            trade.initial_risk.map(|v| v.to_string()),
            r_multiple_state,
            r_multiple,
            i64::from(trade.has_missing_fee),
            i64::from(trade.has_missing_cost),
        ])?;

        for (index, leg) in trade.legs.iter().enumerate() {
            let leg_index = i64::try_from(index).map_err(|_| StorageError::CorruptData {
                context: "trade_legs.leg_index",
                detail: "leg index overflow".to_string(),
            })?;
            let seq_i64 = validate_sequence(leg.sequence)?;
            let (alloc_comm_state, alloc_comm) = encode_monetary_amount(leg.allocated_commission);
            let (alloc_fee_state, alloc_fee) = encode_monetary_amount(leg.allocated_fee);
            let (alloc_cost_state, alloc_cost) = encode_monetary_amount(leg.allocated_cost);
            let (matched_entry_cost_state, matched_entry_cost) =
                encode_opt_monetary_amount(leg.matched_entry_cost);
            let (realized_cost_state, realized_cost) =
                encode_opt_monetary_amount(leg.realized_cost);
            let (realized_net_pnl_state, realized_net_pnl) =
                encode_opt_monetary_amount(leg.realized_net_pnl);

            leg_stmt.execute(params![
                trade.trade_id,
                leg_index,
                trade.account_id,
                trade.contract,
                leg.fill_id,
                leg.order_id,
                seq_i64,
                leg.timestamp_utc.to_string(),
                side_as_str(leg.side),
                leg_role_as_str(leg.role),
                leg.quantity.to_string(),
                leg.fill_quantity.to_string(),
                leg.price.to_string(),
                leg.notional_value.to_string(),
                leg.matched_entry_price.map(|v| v.to_string()),
                leg.position_quantity_after.to_string(),
                leg.position_average_entry_price_after
                    .map(|v| v.to_string()),
                leg.commission.map(|v| v.to_string()),
                leg.fee.map(|v| v.to_string()),
                alloc_comm_state,
                alloc_comm,
                alloc_fee_state,
                alloc_fee,
                alloc_cost_state,
                alloc_cost,
                matched_entry_cost_state,
                matched_entry_cost,
                leg.realized_gross_pnl.map(|v| v.to_string()),
                realized_cost_state,
                realized_cost,
                realized_net_pnl_state,
                realized_net_pnl,
            ])?;
        }
    }

    let mut pos_stmt = tx.prepare(
        "INSERT INTO positions (
            account_id, contract, instrument, currency, contract_multiplier,
            trade_id, side, quantity, average_entry_price, notional_value,
            open_commission_state, open_commission,
            open_fee_state, open_fee,
            open_cost_state, open_cost,
            opened_at_utc, last_fill_at_utc,
            has_missing_fee, has_missing_cost
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5,
            ?6, ?7, ?8, ?9, ?10,
            ?11, ?12,
            ?13, ?14,
            ?15, ?16,
            ?17, ?18,
            ?19, ?20
         );",
    )?;

    for pos in &output.positions {
        let (open_comm_state, open_comm) = encode_monetary_amount(pos.open_commission);
        let (open_fee_state, open_fee) = encode_monetary_amount(pos.open_fee);
        let (open_cost_state, open_cost) = encode_monetary_amount(pos.open_cost);

        pos_stmt.execute(params![
            pos.account_id,
            pos.contract,
            pos.instrument,
            pos.currency,
            pos.contract_multiplier.to_string(),
            pos.trade_id,
            position_side_as_str(pos.side),
            pos.quantity.to_string(),
            pos.average_entry_price.to_string(),
            pos.notional_value.to_string(),
            open_comm_state,
            open_comm,
            open_fee_state,
            open_fee,
            open_cost_state,
            open_cost,
            pos.opened_at.to_string(),
            pos.last_fill_at.to_string(),
            i64::from(pos.has_missing_fee),
            i64::from(pos.has_missing_cost),
        ])?;
    }

    Ok(())
}

pub(crate) fn count_table(conn: &Connection, table: &str) -> Result<u64, StorageError> {
    let count: i64 = conn.query_row(&format!("SELECT COUNT(*) FROM {table};"), [], |row| {
        row.get(0)
    })?;
    u64::try_from(count).map_err(|_| StorageError::CorruptData {
        context: "count",
        detail: format!("negative row count {count} in table '{table}'"),
    })
}

pub(crate) fn read_account_row(
    row: &Row<'_>,
) -> rusqlite::Result<Result<AccountRecord, StorageError>> {
    let account_id: String = row.get(0)?;
    let display_name: String = row.get(1)?;
    let kind_raw: String = row.get(2)?;
    let base_currency: String = row.get(3)?;
    let broker: Option<String> = row.get(4)?;
    let is_archived: i64 = row.get(5)?;
    let notes: Option<String> = row.get(6)?;
    let created_at_utc: String = row.get(7)?;
    let updated_at_utc: String = row.get(8)?;

    Ok((|| {
        let account_kind = AccountKind::from_str(&kind_raw)?;
        Ok(AccountRecord {
            account_id,
            display_name,
            account_kind,
            base_currency,
            broker,
            is_archived: is_archived != 0,
            notes,
            created_at_utc,
            updated_at_utc,
        })
    })())
}

pub(crate) fn read_instrument_row(
    row: &Row<'_>,
) -> rusqlite::Result<Result<InstrumentRecord, StorageError>> {
    let symbol: String = row.get(0)?;
    let root_symbol: String = row.get(1)?;
    let name: String = row.get(2)?;
    let asset_class_raw: String = row.get(3)?;
    let currency: String = row.get(4)?;
    let multiplier: String = row.get(5)?;
    let tick_size: Option<String> = row.get(6)?;
    let created_at_utc: String = row.get(7)?;
    let updated_at_utc: String = row.get(8)?;

    Ok((|| {
        let asset_class = AssetClass::from_str(&asset_class_raw)?;
        Ok(InstrumentRecord {
            symbol,
            root_symbol,
            name,
            asset_class,
            currency,
            multiplier,
            tick_size,
            created_at_utc,
            updated_at_utc,
        })
    })())
}

pub(crate) fn read_fill_row(row: &Row<'_>) -> rusqlite::Result<Result<StoredFill, StorageError>> {
    let id: i64 = row.get(0)?;
    let fill_id: String = row.get(1)?;
    let order_id: Option<String> = row.get(2)?;
    let sequence_raw: Option<i64> = row.get(3)?;
    let timestamp_utc: String = row.get(4)?;
    let account_id: String = row.get(5)?;
    let contract: String = row.get(6)?;
    let side_raw: String = row.get(7)?;
    let quantity: String = row.get(8)?;
    let price: String = row.get(9)?;
    let commission: Option<String> = row.get(10)?;
    let fee: Option<String> = row.get(11)?;
    let import_batch_id: Option<String> = row.get(12)?;
    let created_at_utc: String = row.get(13)?;

    Ok((|| {
        let sequence = decode_opt_sequence("fills.sequence", sequence_raw)?;
        let side = parse_side(&side_raw)?;
        Ok(StoredFill {
            id,
            fill_id,
            order_id,
            sequence,
            timestamp_utc,
            account_id,
            contract,
            side,
            quantity,
            price,
            commission,
            fee,
            import_batch_id,
            created_at_utc,
        })
    })())
}

pub(crate) fn read_trade_row(row: &Row<'_>) -> rusqlite::Result<Result<Trade, StorageError>> {
    let trade_id: String = row.get(0)?;
    let account_id: String = row.get(1)?;
    let contract: String = row.get(2)?;
    let instrument: String = row.get(3)?;
    let currency: String = row.get(4)?;
    let contract_multiplier_raw: String = row.get(5)?;
    let side_raw: String = row.get(6)?;
    let status_raw: String = row.get(7)?;
    let opened_at_raw: String = row.get(8)?;
    let closed_at_raw: Option<String> = row.get(9)?;
    let entry_qty_raw: String = row.get(10)?;
    let exit_qty_raw: String = row.get(11)?;
    let open_qty_raw: String = row.get(12)?;
    let max_qty_raw: String = row.get(13)?;
    let avg_entry_raw: String = row.get(14)?;
    let open_avg_entry_raw: Option<String> = row.get(15)?;
    let avg_exit_raw: Option<String> = row.get(16)?;
    let entry_notional_raw: String = row.get(17)?;
    let exit_notional_raw: String = row.get(18)?;
    let realized_gross_raw: String = row.get(19)?;
    let realized_comm_state: String = row.get(20)?;
    let realized_comm_val: Option<String> = row.get(21)?;
    let realized_fee_state: String = row.get(22)?;
    let realized_fee_val: Option<String> = row.get(23)?;
    let realized_cost_state: String = row.get(24)?;
    let realized_cost_val: Option<String> = row.get(25)?;
    let realized_net_state: String = row.get(26)?;
    let realized_net_val: Option<String> = row.get(27)?;
    let open_comm_state: String = row.get(28)?;
    let open_comm_val: Option<String> = row.get(29)?;
    let open_fee_state: String = row.get(30)?;
    let open_fee_val: Option<String> = row.get(31)?;
    let open_cost_state: String = row.get(32)?;
    let open_cost_val: Option<String> = row.get(33)?;
    let initial_risk_raw: Option<String> = row.get(34)?;
    let r_state: String = row.get(35)?;
    let r_val: Option<String> = row.get(36)?;
    let has_missing_fee: i64 = row.get(37)?;
    let has_missing_cost: i64 = row.get(38)?;

    Ok((|| {
        Ok(Trade {
            trade_id,
            account_id,
            contract,
            instrument,
            currency,
            contract_multiplier: parse_stored_decimal(
                "trades.contract_multiplier",
                &contract_multiplier_raw,
            )?,
            side: parse_position_side(&side_raw)?,
            status: parse_trade_status(&status_raw)?,
            opened_at: parse_stored_ts("trades.opened_at_utc", &opened_at_raw)?,
            closed_at: closed_at_raw
                .as_deref()
                .map(|raw| parse_stored_ts("trades.closed_at_utc", raw))
                .transpose()?,
            entry_quantity: parse_stored_decimal("trades.entry_quantity", &entry_qty_raw)?,
            exit_quantity: parse_stored_decimal("trades.exit_quantity", &exit_qty_raw)?,
            open_quantity: parse_stored_decimal("trades.open_quantity", &open_qty_raw)?,
            max_quantity: parse_stored_decimal("trades.max_quantity", &max_qty_raw)?,
            average_entry_price: parse_stored_decimal(
                "trades.average_entry_price",
                &avg_entry_raw,
            )?,
            open_average_entry_price: open_avg_entry_raw
                .as_deref()
                .map(|raw| parse_stored_decimal("trades.open_average_entry_price", raw))
                .transpose()?,
            average_exit_price: avg_exit_raw
                .as_deref()
                .map(|raw| parse_stored_decimal("trades.average_exit_price", raw))
                .transpose()?,
            entry_notional: parse_stored_decimal("trades.entry_notional", &entry_notional_raw)?,
            exit_notional: parse_stored_decimal("trades.exit_notional", &exit_notional_raw)?,
            realized_gross_pnl: parse_stored_decimal(
                "trades.realized_gross_pnl",
                &realized_gross_raw,
            )?,
            realized_commission: decode_monetary_amount(
                "trades.realized_commission",
                &realized_comm_state,
                realized_comm_val.as_deref(),
            )?,
            realized_fee: decode_monetary_amount(
                "trades.realized_fee",
                &realized_fee_state,
                realized_fee_val.as_deref(),
            )?,
            realized_cost: decode_monetary_amount(
                "trades.realized_cost",
                &realized_cost_state,
                realized_cost_val.as_deref(),
            )?,
            realized_net_pnl: decode_monetary_amount(
                "trades.realized_net_pnl",
                &realized_net_state,
                realized_net_val.as_deref(),
            )?,
            open_commission: decode_monetary_amount(
                "trades.open_commission",
                &open_comm_state,
                open_comm_val.as_deref(),
            )?,
            open_fee: decode_monetary_amount(
                "trades.open_fee",
                &open_fee_state,
                open_fee_val.as_deref(),
            )?,
            open_cost: decode_monetary_amount(
                "trades.open_cost",
                &open_cost_state,
                open_cost_val.as_deref(),
            )?,
            initial_risk: initial_risk_raw
                .as_deref()
                .map(|raw| parse_stored_decimal("trades.initial_risk", raw))
                .transpose()?,
            r_multiple: decode_r_multiple("trades.r_multiple", &r_state, r_val.as_deref())?,
            has_missing_fee: has_missing_fee != 0,
            has_missing_cost: has_missing_cost != 0,
            legs: Vec::new(),
        })
    })())
}

pub(crate) struct SortableTradeLogRow {
    pub(crate) entry: TradeLogEntry,
    pub(crate) opening_sequence: Option<u64>,
}

pub(crate) fn read_trade_log_row(
    row: &Row<'_>,
) -> rusqlite::Result<Result<SortableTradeLogRow, StorageError>> {
    let trade_res = read_trade_row(row)?;
    let opening_sequence_raw: Option<i64> = row.get(39)?;
    let opening_fill_id: String = row.get(40)?;
    let execution_count_raw: i64 = row.get(41)?;
    let opening_role_raw: Option<String> = row.get(42)?;
    let opening_quantity_raw: Option<String> = row.get(43)?;

    Ok((|| {
        let trade = trade_res?;
        let opening_sequence =
            decode_opt_sequence("trades.opening_sequence", opening_sequence_raw)?;
        let execution_count = decode_non_negative_u64("trade_legs.count", execution_count_raw)?;
        let opening_role_str = opening_role_raw.ok_or_else(|| StorageError::CorruptData {
            context: "trade_legs.role",
            detail: format!("trade '{}' is missing opening leg index 0", trade.trade_id),
        })?;
        let opening_quantity_str =
            opening_quantity_raw.ok_or_else(|| StorageError::CorruptData {
                context: "trade_legs.quantity",
                detail: format!("trade '{}' is missing opening leg index 0", trade.trade_id),
            })?;
        let opening_role = parse_leg_role(&opening_role_str)?;
        let opening_quantity_dec =
            parse_stored_decimal("trade_legs.quantity", &opening_quantity_str)?;
        let trade_identity = TradeIdentity {
            account_id: trade.account_id.clone(),
            contract: trade.contract.clone(),
            opening_fill_id: opening_fill_id.clone(),
            opening_side: trade.side,
            opening_role,
            opening_quantity: canonical_decimal_string(opening_quantity_dec),
            currency: trade.currency.clone(),
        };
        Ok(SortableTradeLogRow {
            entry: TradeLogEntry {
                trade_id: trade.trade_id,
                account_id: trade.account_id,
                contract: trade.contract,
                instrument: trade.instrument,
                currency: trade.currency,
                contract_multiplier: trade.contract_multiplier,
                side: trade.side,
                status: trade.status,
                opened_at: trade.opened_at,
                closed_at: trade.closed_at,
                opening_fill_id,
                trade_identity,
                entry_quantity: trade.entry_quantity,
                exit_quantity: trade.exit_quantity,
                open_quantity: trade.open_quantity,
                max_quantity: trade.max_quantity,
                average_entry_price: trade.average_entry_price,
                open_average_entry_price: trade.open_average_entry_price,
                average_exit_price: trade.average_exit_price,
                entry_notional: trade.entry_notional,
                exit_notional: trade.exit_notional,
                realized_gross_pnl: trade.realized_gross_pnl,
                realized_commission: trade.realized_commission,
                realized_fee: trade.realized_fee,
                realized_cost: trade.realized_cost,
                realized_net_pnl: trade.realized_net_pnl,
                open_commission: trade.open_commission,
                open_fee: trade.open_fee,
                open_cost: trade.open_cost,
                initial_risk: trade.initial_risk,
                r_multiple: trade.r_multiple,
                has_missing_fee: trade.has_missing_fee,
                has_missing_cost: trade.has_missing_cost,
                execution_count,
                tags: Vec::new(),
                has_note: false,
            },
            opening_sequence,
        })
    })())
}

fn apply_sort_direction(ordering: Ordering, direction: SortDirection) -> Ordering {
    match direction {
        SortDirection::Asc => ordering,
        SortDirection::Desc => ordering.reverse(),
    }
}

fn compare_opt_ord<T: Ord>(lhs: Option<&T>, rhs: Option<&T>, direction: SortDirection) -> Ordering {
    match (lhs, rhs) {
        (Some(a), Some(b)) => apply_sort_direction(a.cmp(b), direction),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn compare_monetary_amount(
    lhs: MonetaryAmount,
    rhs: MonetaryAmount,
    direction: SortDirection,
) -> Ordering {
    match (lhs, rhs) {
        (MonetaryAmount::Known(a), MonetaryAmount::Known(b)) => {
            apply_sort_direction(a.cmp(&b), direction)
        }
        (MonetaryAmount::Known(_), MonetaryAmount::Unknown) => Ordering::Less,
        (MonetaryAmount::Unknown, MonetaryAmount::Known(_)) => Ordering::Greater,
        (MonetaryAmount::Unknown, MonetaryAmount::Unknown) => Ordering::Equal,
    }
}

fn compare_r_multiple(lhs: RMultiple, rhs: RMultiple, direction: SortDirection) -> Ordering {
    match (lhs, rhs) {
        (RMultiple::Calculated(a), RMultiple::Calculated(b)) => {
            apply_sort_direction(a.cmp(&b), direction)
        }
        (RMultiple::Calculated(_), _) => Ordering::Less,
        (_, RMultiple::Calculated(_)) => Ordering::Greater,
        (RMultiple::Unknown, RMultiple::NotCalculable) => Ordering::Less,
        (RMultiple::NotCalculable, RMultiple::Unknown) => Ordering::Greater,
        (RMultiple::Unknown, RMultiple::Unknown)
        | (RMultiple::NotCalculable, RMultiple::NotCalculable) => Ordering::Equal,
    }
}

pub(crate) fn compare_trade_log_rows(
    lhs: &SortableTradeLogRow,
    rhs: &SortableTradeLogRow,
    sort_by: TradeSortField,
    direction: SortDirection,
) -> Ordering {
    let primary = match sort_by {
        TradeSortField::OpenedAt => {
            apply_sort_direction(lhs.entry.opened_at.cmp(&rhs.entry.opened_at), direction)
        }
        TradeSortField::ClosedAt => compare_opt_ord(
            lhs.entry.closed_at.as_ref(),
            rhs.entry.closed_at.as_ref(),
            direction,
        ),
        TradeSortField::AccountId => {
            apply_sort_direction(lhs.entry.account_id.cmp(&rhs.entry.account_id), direction)
        }
        TradeSortField::Contract => {
            apply_sort_direction(lhs.entry.contract.cmp(&rhs.entry.contract), direction)
        }
        TradeSortField::Side => {
            apply_sort_direction(lhs.entry.side.cmp(&rhs.entry.side), direction)
        }
        TradeSortField::Status => apply_sort_direction(
            trade_status_as_str(lhs.entry.status).cmp(trade_status_as_str(rhs.entry.status)),
            direction,
        ),
        TradeSortField::EntryQuantity => apply_sort_direction(
            lhs.entry.entry_quantity.cmp(&rhs.entry.entry_quantity),
            direction,
        ),
        TradeSortField::RealizedGrossPnl => apply_sort_direction(
            lhs.entry
                .realized_gross_pnl
                .cmp(&rhs.entry.realized_gross_pnl),
            direction,
        )
        .then_with(|| lhs.entry.currency.cmp(&rhs.entry.currency)),
        TradeSortField::RealizedCost => {
            compare_monetary_amount(lhs.entry.realized_cost, rhs.entry.realized_cost, direction)
                .then_with(|| lhs.entry.currency.cmp(&rhs.entry.currency))
        }
        TradeSortField::RealizedNetPnl => compare_monetary_amount(
            lhs.entry.realized_net_pnl,
            rhs.entry.realized_net_pnl,
            direction,
        )
        .then_with(|| lhs.entry.currency.cmp(&rhs.entry.currency)),
        TradeSortField::RMultiple => {
            compare_r_multiple(lhs.entry.r_multiple, rhs.entry.r_multiple, direction)
        }
    };

    primary
        .then_with(|| lhs.entry.opened_at.cmp(&rhs.entry.opened_at))
        .then_with(|| lhs.entry.account_id.cmp(&rhs.entry.account_id))
        .then_with(|| lhs.entry.contract.cmp(&rhs.entry.contract))
        .then_with(|| match (lhs.opening_sequence, rhs.opening_sequence) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        })
        .then_with(|| lhs.entry.opening_fill_id.cmp(&rhs.entry.opening_fill_id))
        .then_with(|| lhs.entry.trade_id.cmp(&rhs.entry.trade_id))
}

pub(crate) struct ValidatedTradeFilter<'a> {
    pub(crate) account_id: Option<&'a str>,
    pub(crate) instrument: Option<&'a str>,
    pub(crate) status_str: Option<&'static str>,
    pub(crate) from_secs: Option<i64>,
    pub(crate) from_nanos: Option<i64>,
    pub(crate) to_secs: Option<i64>,
    pub(crate) to_nanos: Option<i64>,
    pub(crate) tag_ids: BTreeSet<i64>,
    pub(crate) tag_match_mode: TagFilterMode,
}

pub(crate) fn validate_trade_filter<'a>(
    account_id: Option<&'a str>,
    instrument: Option<&'a str>,
    status: Option<TradeStatus>,
    date_from: Option<&'a str>,
    date_to: Option<&'a str>,
    tag_ids: &[i64],
    tag_match_mode: TagFilterMode,
) -> Result<ValidatedTradeFilter<'a>, StorageError> {
    if let Some(id) = account_id {
        validate_identifier("account_id", id)?;
    }
    if let Some(inst) = instrument {
        validate_identifier("instrument", inst)?;
    }
    let mut filter_tag_ids = BTreeSet::new();
    for &tag_id in tag_ids {
        filter_tag_ids.insert(validate_tag_id("tag_ids", tag_id)?);
    }

    let from_ts = date_from
        .map(|raw| parse_utc_date_bound("date_from", raw, false))
        .transpose()?;
    let to_ts = date_to
        .map(|raw| parse_utc_date_bound("date_to", raw, true))
        .transpose()?;
    if let (Some(from), Some(to)) = (from_ts, to_ts) {
        if from > to {
            return Err(StorageError::Validation {
                field: "date_from",
                detail: "date_from must not be after date_to".to_string(),
            });
        }
    }

    let (from_secs, from_nanos) = match from_ts {
        Some(ts) => (
            Some(
                i64::try_from(ts.as_unix_secs()).map_err(|_| StorageError::Validation {
                    field: "date_from",
                    detail: "date_from seconds outside 64-bit signed integer range".to_string(),
                })?,
            ),
            Some(i64::from(ts.subsec_nanos())),
        ),
        None => (None, None),
    };
    let (to_secs, to_nanos) = match to_ts {
        Some(ts) => (
            Some(
                i64::try_from(ts.as_unix_secs()).map_err(|_| StorageError::Validation {
                    field: "date_to",
                    detail: "date_to seconds outside 64-bit signed integer range".to_string(),
                })?,
            ),
            Some(i64::from(ts.subsec_nanos())),
        ),
        None => (None, None),
    };

    Ok(ValidatedTradeFilter {
        account_id,
        instrument,
        status_str: status.map(trade_status_as_str),
        from_secs,
        from_nanos,
        to_secs,
        to_nanos,
        tag_ids: filter_tag_ids,
        tag_match_mode,
    })
}

pub(crate) fn trade_matches_tag_filter(
    trade_tags: &[TagSummary],
    filter_tag_ids: &BTreeSet<i64>,
    mode: TagFilterMode,
) -> bool {
    if filter_tag_ids.is_empty() {
        return true;
    }
    match mode {
        TagFilterMode::All => filter_tag_ids
            .iter()
            .all(|req_id| trade_tags.iter().any(|tag| tag.tag_id == *req_id)),
        TagFilterMode::Any => filter_tag_ids
            .iter()
            .any(|req_id| trade_tags.iter().any(|tag| tag.tag_id == *req_id)),
    }
}

fn read_report_trade_row(
    row: &Row<'_>,
) -> rusqlite::Result<Result<(ReportTradeInput, String), StorageError>> {
    let trade_id: String = row.get(0)?;
    let account_id: String = row.get(1)?;
    let account_display_name: String = row.get(2)?;
    let account_kind_raw: String = row.get(3)?;
    let contract: String = row.get(4)?;
    let instrument: String = row.get(5)?;
    let currency: String = row.get(6)?;
    let status_raw: String = row.get(7)?;
    let opened_at_raw: String = row.get(8)?;
    let closed_at_raw: Option<String> = row.get(9)?;
    let last_exit_at_raw: Option<String> = row.get(10)?;
    let exit_qty_raw: String = row.get(11)?;
    let realized_gross_raw: String = row.get(12)?;
    let realized_comm_state: String = row.get(13)?;
    let realized_comm_val: Option<String> = row.get(14)?;
    let realized_fee_state: String = row.get(15)?;
    let realized_fee_val: Option<String> = row.get(16)?;
    let realized_cost_state: String = row.get(17)?;
    let realized_cost_val: Option<String> = row.get(18)?;
    let realized_net_state: String = row.get(19)?;
    let realized_net_val: Option<String> = row.get(20)?;
    let open_comm_state: String = row.get(21)?;
    let open_comm_val: Option<String> = row.get(22)?;
    let open_fee_state: String = row.get(23)?;
    let open_fee_val: Option<String> = row.get(24)?;
    let open_cost_state: String = row.get(25)?;
    let open_cost_val: Option<String> = row.get(26)?;
    let r_state: String = row.get(27)?;
    let r_val: Option<String> = row.get(28)?;
    let has_missing_fee: i64 = row.get(29)?;
    let has_missing_cost: i64 = row.get(30)?;
    let opening_fill_id: String = row.get(31)?;

    Ok((|| {
        let account_kind = AccountKind::from_str(&account_kind_raw)
            .map_err(|_| StorageError::CorruptData {
                context: "accounts.account_kind",
                detail: format!("invalid stored account_kind '{account_kind_raw}'"),
            })?
            .to_report_account_kind();

        let input = ReportTradeInput {
            trade_id,
            account_id,
            account_display_name,
            account_kind,
            contract,
            instrument,
            currency,
            status: parse_trade_status(&status_raw)?,
            opened_at: parse_stored_ts("trades.opened_at_utc", &opened_at_raw)?,
            closed_at: closed_at_raw
                .as_deref()
                .map(|raw| parse_stored_ts("trades.closed_at_utc", raw))
                .transpose()?,
            last_exit_at: last_exit_at_raw
                .as_deref()
                .map(|raw| parse_stored_ts("trade_legs.timestamp_utc", raw))
                .transpose()?,
            exit_quantity: parse_stored_decimal("trades.exit_quantity", &exit_qty_raw)?,
            realized_gross_pnl: parse_stored_decimal(
                "trades.realized_gross_pnl",
                &realized_gross_raw,
            )?,
            realized_commission: decode_monetary_amount(
                "trades.realized_commission",
                &realized_comm_state,
                realized_comm_val.as_deref(),
            )?,
            realized_fee: decode_monetary_amount(
                "trades.realized_fee",
                &realized_fee_state,
                realized_fee_val.as_deref(),
            )?,
            realized_cost: decode_monetary_amount(
                "trades.realized_cost",
                &realized_cost_state,
                realized_cost_val.as_deref(),
            )?,
            realized_net_pnl: decode_monetary_amount(
                "trades.realized_net_pnl",
                &realized_net_state,
                realized_net_val.as_deref(),
            )?,
            open_commission: decode_monetary_amount(
                "trades.open_commission",
                &open_comm_state,
                open_comm_val.as_deref(),
            )?,
            open_fee: decode_monetary_amount(
                "trades.open_fee",
                &open_fee_state,
                open_fee_val.as_deref(),
            )?,
            open_cost: decode_monetary_amount(
                "trades.open_cost",
                &open_cost_state,
                open_cost_val.as_deref(),
            )?,
            r_multiple: decode_r_multiple("trades.r_multiple", &r_state, r_val.as_deref())?,
            has_missing_fee: has_missing_fee != 0,
            has_missing_cost: has_missing_cost != 0,
            tags: Vec::new(),
            realized_events: Vec::new(),
        };
        Ok((input, opening_fill_id))
    })())
}

fn read_report_leg_row(
    row: &Row<'_>,
) -> rusqlite::Result<Result<(String, ReportLegInput), StorageError>> {
    let trade_id: String = row.get(0)?;
    let leg_index_raw: i64 = row.get(1)?;
    let fill_id: String = row.get(2)?;
    let sequence_raw: Option<i64> = row.get(3)?;
    let timestamp_raw: String = row.get(4)?;
    let role_raw: String = row.get(5)?;
    let quantity_raw: String = row.get(6)?;
    let alloc_comm_state: String = row.get(7)?;
    let alloc_comm_val: Option<String> = row.get(8)?;
    let alloc_fee_state: String = row.get(9)?;
    let alloc_fee_val: Option<String> = row.get(10)?;
    let realized_gross_raw: Option<String> = row.get(11)?;
    let realized_cost_state: Option<String> = row.get(12)?;
    let realized_cost_val: Option<String> = row.get(13)?;
    let realized_net_state: Option<String> = row.get(14)?;
    let realized_net_val: Option<String> = row.get(15)?;

    Ok((|| {
        let leg_index = u64::try_from(leg_index_raw).map_err(|_| StorageError::CorruptData {
            context: "trade_legs.leg_index",
            detail: format!("negative leg_index {leg_index_raw}"),
        })?;
        let leg = ReportLegInput {
            leg_index,
            fill_id,
            sequence: decode_opt_sequence("trade_legs.sequence", sequence_raw)?,
            timestamp_utc: parse_stored_ts("trade_legs.timestamp_utc", &timestamp_raw)?,
            role: parse_leg_role(&role_raw)?,
            quantity: parse_stored_decimal("trade_legs.quantity", &quantity_raw)?,
            allocated_commission: decode_monetary_amount(
                "trade_legs.allocated_commission",
                &alloc_comm_state,
                alloc_comm_val.as_deref(),
            )?,
            allocated_fee: decode_monetary_amount(
                "trade_legs.allocated_fee",
                &alloc_fee_state,
                alloc_fee_val.as_deref(),
            )?,
            realized_gross_pnl: realized_gross_raw
                .as_deref()
                .map(|raw| parse_stored_decimal("trade_legs.realized_gross_pnl", raw))
                .transpose()?,
            realized_cost: decode_opt_monetary_amount(
                "trade_legs.realized_cost",
                realized_cost_state.as_deref(),
                realized_cost_val.as_deref(),
            )?,
            realized_net_pnl: decode_opt_monetary_amount(
                "trade_legs.realized_net_pnl",
                realized_net_state.as_deref(),
                realized_net_val.as_deref(),
            )?,
        };
        Ok((trade_id, leg))
    })())
}

pub(crate) fn read_trade_leg_row(
    row: &Row<'_>,
) -> rusqlite::Result<Result<(String, TradeLeg), StorageError>> {
    let trade_id: String = row.get(0)?;
    let fill_id: String = row.get(1)?;
    let order_id: Option<String> = row.get(2)?;
    let sequence_raw: Option<i64> = row.get(3)?;
    let timestamp_raw: String = row.get(4)?;
    let side_raw: String = row.get(5)?;
    let role_raw: String = row.get(6)?;
    let quantity_raw: String = row.get(7)?;
    let fill_quantity_raw: String = row.get(8)?;
    let price_raw: String = row.get(9)?;
    let notional_raw: String = row.get(10)?;
    let matched_entry_raw: Option<String> = row.get(11)?;
    let pos_qty_after_raw: String = row.get(12)?;
    let pos_avg_after_raw: Option<String> = row.get(13)?;
    let commission_raw: Option<String> = row.get(14)?;
    let fee_raw: Option<String> = row.get(15)?;
    let alloc_comm_state: String = row.get(16)?;
    let alloc_comm_val: Option<String> = row.get(17)?;
    let alloc_fee_state: String = row.get(18)?;
    let alloc_fee_val: Option<String> = row.get(19)?;
    let alloc_cost_state: String = row.get(20)?;
    let alloc_cost_val: Option<String> = row.get(21)?;
    let matched_entry_cost_state: Option<String> = row.get(22)?;
    let matched_entry_cost_val: Option<String> = row.get(23)?;
    let realized_gross_raw: Option<String> = row.get(24)?;
    let realized_cost_state: Option<String> = row.get(25)?;
    let realized_cost_val: Option<String> = row.get(26)?;
    let realized_net_state: Option<String> = row.get(27)?;
    let realized_net_val: Option<String> = row.get(28)?;

    Ok((|| {
        let leg = TradeLeg {
            fill_id,
            order_id,
            sequence: decode_opt_sequence("trade_legs.sequence", sequence_raw)?,
            timestamp_utc: parse_stored_ts("trade_legs.timestamp_utc", &timestamp_raw)?,
            side: parse_side(&side_raw)?,
            role: parse_leg_role(&role_raw)?,
            quantity: parse_stored_decimal("trade_legs.quantity", &quantity_raw)?,
            fill_quantity: parse_stored_decimal("trade_legs.fill_quantity", &fill_quantity_raw)?,
            price: parse_stored_decimal("trade_legs.price", &price_raw)?,
            notional_value: parse_stored_decimal("trade_legs.notional_value", &notional_raw)?,
            matched_entry_price: matched_entry_raw
                .as_deref()
                .map(|raw| parse_stored_decimal("trade_legs.matched_entry_price", raw))
                .transpose()?,
            position_quantity_after: parse_stored_decimal(
                "trade_legs.position_quantity_after",
                &pos_qty_after_raw,
            )?,
            position_average_entry_price_after: pos_avg_after_raw
                .as_deref()
                .map(|raw| {
                    parse_stored_decimal("trade_legs.position_average_entry_price_after", raw)
                })
                .transpose()?,
            commission: commission_raw
                .as_deref()
                .map(|raw| parse_stored_decimal("trade_legs.commission", raw))
                .transpose()?,
            fee: fee_raw
                .as_deref()
                .map(|raw| parse_stored_decimal("trade_legs.fee", raw))
                .transpose()?,
            allocated_commission: decode_monetary_amount(
                "trade_legs.allocated_commission",
                &alloc_comm_state,
                alloc_comm_val.as_deref(),
            )?,
            allocated_fee: decode_monetary_amount(
                "trade_legs.allocated_fee",
                &alloc_fee_state,
                alloc_fee_val.as_deref(),
            )?,
            allocated_cost: decode_monetary_amount(
                "trade_legs.allocated_cost",
                &alloc_cost_state,
                alloc_cost_val.as_deref(),
            )?,
            matched_entry_cost: decode_opt_monetary_amount(
                "trade_legs.matched_entry_cost",
                matched_entry_cost_state.as_deref(),
                matched_entry_cost_val.as_deref(),
            )?,
            realized_gross_pnl: realized_gross_raw
                .as_deref()
                .map(|raw| parse_stored_decimal("trade_legs.realized_gross_pnl", raw))
                .transpose()?,
            realized_cost: decode_opt_monetary_amount(
                "trade_legs.realized_cost",
                realized_cost_state.as_deref(),
                realized_cost_val.as_deref(),
            )?,
            realized_net_pnl: decode_opt_monetary_amount(
                "trade_legs.realized_net_pnl",
                realized_net_state.as_deref(),
                realized_net_val.as_deref(),
            )?,
        };
        Ok((trade_id, leg))
    })())
}

pub(crate) fn read_position_row(row: &Row<'_>) -> rusqlite::Result<Result<Position, StorageError>> {
    let account_id: String = row.get(0)?;
    let contract: String = row.get(1)?;
    let instrument: String = row.get(2)?;
    let currency: String = row.get(3)?;
    let multiplier_raw: String = row.get(4)?;
    let trade_id: String = row.get(5)?;
    let side_raw: String = row.get(6)?;
    let quantity_raw: String = row.get(7)?;
    let avg_entry_raw: String = row.get(8)?;
    let notional_raw: String = row.get(9)?;
    let open_comm_state: String = row.get(10)?;
    let open_comm_val: Option<String> = row.get(11)?;
    let open_fee_state: String = row.get(12)?;
    let open_fee_val: Option<String> = row.get(13)?;
    let open_cost_state: String = row.get(14)?;
    let open_cost_val: Option<String> = row.get(15)?;
    let opened_at_raw: String = row.get(16)?;
    let last_fill_at_raw: String = row.get(17)?;
    let has_missing_fee: i64 = row.get(18)?;
    let has_missing_cost: i64 = row.get(19)?;

    Ok((|| {
        Ok(Position {
            account_id,
            contract,
            instrument,
            currency,
            contract_multiplier: parse_stored_decimal(
                "positions.contract_multiplier",
                &multiplier_raw,
            )?,
            trade_id,
            side: parse_position_side(&side_raw)?,
            quantity: parse_stored_decimal("positions.quantity", &quantity_raw)?,
            average_entry_price: parse_stored_decimal(
                "positions.average_entry_price",
                &avg_entry_raw,
            )?,
            notional_value: parse_stored_decimal("positions.notional_value", &notional_raw)?,
            open_commission: decode_monetary_amount(
                "positions.open_commission",
                &open_comm_state,
                open_comm_val.as_deref(),
            )?,
            open_fee: decode_monetary_amount(
                "positions.open_fee",
                &open_fee_state,
                open_fee_val.as_deref(),
            )?,
            open_cost: decode_monetary_amount(
                "positions.open_cost",
                &open_cost_state,
                open_cost_val.as_deref(),
            )?,
            opened_at: parse_stored_ts("positions.opened_at_utc", &opened_at_raw)?,
            last_fill_at: parse_stored_ts("positions.last_fill_at_utc", &last_fill_at_raw)?,
            has_missing_fee: has_missing_fee != 0,
            has_missing_cost: has_missing_cost != 0,
        })
    })())
}

fn encode_monetary_amount(amount: MonetaryAmount) -> (&'static str, Option<String>) {
    match amount {
        MonetaryAmount::Known(val) => ("known", Some(val.to_string())),
        MonetaryAmount::Unknown => ("unknown", None),
    }
}

fn encode_opt_monetary_amount(
    amount: Option<MonetaryAmount>,
) -> (Option<&'static str>, Option<String>) {
    match amount {
        None => (None, None),
        Some(value) => {
            let (state, text) = encode_monetary_amount(value);
            (Some(state), text)
        }
    }
}

fn decode_monetary_amount(
    context: &'static str,
    state: &str,
    value: Option<&str>,
) -> Result<MonetaryAmount, StorageError> {
    match (state, value) {
        ("known", Some(raw)) => Ok(MonetaryAmount::Known(parse_stored_decimal(context, raw)?)),
        ("unknown", None) => Ok(MonetaryAmount::Unknown),
        _ => Err(StorageError::CorruptData {
            context,
            detail: format!("invalid monetary amount encoding state='{state}', value={value:?}"),
        }),
    }
}

fn decode_opt_monetary_amount(
    context: &'static str,
    state: Option<&str>,
    value: Option<&str>,
) -> Result<Option<MonetaryAmount>, StorageError> {
    match state {
        None => {
            if value.is_some() {
                return Err(StorageError::CorruptData {
                    context,
                    detail: "non-null monetary value paired with null state".to_string(),
                });
            }
            Ok(None)
        }
        Some(s) => Ok(Some(decode_monetary_amount(context, s, value)?)),
    }
}

fn encode_r_multiple(value: RMultiple) -> (&'static str, Option<String>) {
    match value {
        RMultiple::Calculated(val) => ("calculated", Some(val.to_string())),
        RMultiple::NotCalculable => ("notCalculable", None),
        RMultiple::Unknown => ("unknown", None),
    }
}

fn decode_r_multiple(
    context: &'static str,
    state: &str,
    value: Option<&str>,
) -> Result<RMultiple, StorageError> {
    match (state, value) {
        ("calculated", Some(raw)) => Ok(RMultiple::Calculated(parse_stored_decimal(context, raw)?)),
        ("notCalculable", None) => Ok(RMultiple::NotCalculable),
        ("unknown", None) => Ok(RMultiple::Unknown),
        _ => Err(StorageError::CorruptData {
            context,
            detail: format!("invalid R-multiple encoding state='{state}', value={value:?}"),
        }),
    }
}

fn parse_stored_decimal(context: &'static str, raw: &str) -> Result<Decimal, StorageError> {
    Decimal::from_str_exact(raw).map_err(|err| StorageError::CorruptData {
        context,
        detail: format!("invalid stored base-10 decimal '{raw}': {err}"),
    })
}

fn parse_stored_ts(context: &'static str, raw: &str) -> Result<UtcTimestamp, StorageError> {
    UtcTimestamp::parse_rfc3339_utc(raw).map_err(|err| StorageError::CorruptData {
        context,
        detail: format!("invalid stored UTC timestamp '{raw}': {err}"),
    })
}

fn decode_opt_sequence(
    context: &'static str,
    value: Option<i64>,
) -> Result<Option<u64>, StorageError> {
    match value {
        None => Ok(None),
        Some(raw) => {
            let parsed = u64::try_from(raw).map_err(|_| StorageError::CorruptData {
                context,
                detail: format!("negative sequence value {raw}"),
            })?;
            if parsed > MAX_SAFE_SEQUENCE {
                return Err(StorageError::CorruptData {
                    context,
                    detail: format!(
                        "sequence value {parsed} exceeds maximum safe IPC integer {MAX_SAFE_SEQUENCE}"
                    ),
                });
            }
            Ok(Some(parsed))
        }
    }
}

fn side_as_str(side: Side) -> &'static str {
    match side {
        Side::Buy => "buy",
        Side::Sell => "sell",
    }
}

fn parse_side(raw: &str) -> Result<Side, StorageError> {
    match raw {
        "buy" => Ok(Side::Buy),
        "sell" => Ok(Side::Sell),
        other => Err(StorageError::CorruptData {
            context: "side",
            detail: format!("invalid side '{other}'"),
        }),
    }
}

fn position_side_as_str(side: PositionSide) -> &'static str {
    match side {
        PositionSide::Long => "long",
        PositionSide::Short => "short",
    }
}

fn parse_position_side(raw: &str) -> Result<PositionSide, StorageError> {
    match raw {
        "long" => Ok(PositionSide::Long),
        "short" => Ok(PositionSide::Short),
        other => Err(StorageError::CorruptData {
            context: "position_side",
            detail: format!("invalid position side '{other}'"),
        }),
    }
}

fn trade_status_as_str(status: TradeStatus) -> &'static str {
    match status {
        TradeStatus::Open => "open",
        TradeStatus::Closed => "closed",
    }
}

fn parse_trade_status(raw: &str) -> Result<TradeStatus, StorageError> {
    match raw {
        "open" => Ok(TradeStatus::Open),
        "closed" => Ok(TradeStatus::Closed),
        other => Err(StorageError::CorruptData {
            context: "trade_status",
            detail: format!("invalid trade status '{other}'"),
        }),
    }
}

fn leg_role_as_str(role: LegRole) -> &'static str {
    match role {
        LegRole::Open => "open",
        LegRole::Add => "add",
        LegRole::PartialClose => "partialClose",
        LegRole::Close => "close",
        LegRole::ReversalClose => "reversalClose",
        LegRole::ReversalOpen => "reversalOpen",
    }
}

fn parse_leg_role(raw: &str) -> Result<LegRole, StorageError> {
    match raw {
        "open" => Ok(LegRole::Open),
        "add" => Ok(LegRole::Add),
        "partialClose" => Ok(LegRole::PartialClose),
        "close" => Ok(LegRole::Close),
        "reversalClose" => Ok(LegRole::ReversalClose),
        "reversalOpen" => Ok(LegRole::ReversalOpen),
        other => Err(StorageError::CorruptData {
            context: "leg_role",
            detail: format!("invalid trade leg role '{other}'"),
        }),
    }
}

fn is_unique_or_pk_violation(err: &rusqlite::Error) -> bool {
    matches!(
        err,
        rusqlite::Error::SqliteFailure(ffi_err, _)
            if ffi_err.extended_code.get() == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
                || ffi_err.extended_code.get() == rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY
    )
}

fn map_sqlite_error(err: rusqlite::Error) -> StorageError {
    if let rusqlite::Error::SqliteFailure(ffi_err, ref msg) = err {
        if ffi_err.extended_code.get() == rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY {
            return StorageError::ForeignKeyViolation {
                detail: msg
                    .clone()
                    .unwrap_or_else(|| "foreign key constraint failed".to_string()),
            };
        }
    }
    StorageError::Sqlite(err)
}
