use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use filljournal_calc::UtcTimestamp;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};

use crate::error::StorageError;

/// Current SQLite schema version supported by this release of FillJournal.
pub const CURRENT_SCHEMA_VERSION: u32 = 4;

/// SQLite `PRAGMA application_id` marker (`0x464A524E`, ASCII `"FJRN"`) used to
/// distinguish FillJournal databases from unrelated SQLite files.
pub const FILLJOURNAL_APPLICATION_ID: i32 = 0x464A_524E;

/// Definition of a single forward-only SQLite schema migration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

impl Migration {
    /// Returns the deterministic SHA-256 hex digest of this migration's SQL body
    /// after normalizing CRLF (`\r\n`) line endings to LF (`\n`) so checksums
    /// remain identical across Windows and Unix checkouts.
    pub fn checksum(&self) -> String {
        if self.sql.contains("\r\n") {
            let normalized = self.sql.replace("\r\n", "\n");
            sha256_hex(normalized.as_bytes())
        } else {
            sha256_hex(self.sql.as_bytes())
        }
    }
}

/// Record stored in `schema_migrations` for each applied migration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedMigration {
    pub version: u32,
    pub name: String,
    pub checksum: String,
    pub applied_at_utc: String,
}

/// Built-in schema migrations shipped with FillJournal.
pub const BUILTIN_MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial_reduced_journal_schema",
        sql: include_str!("schema.sql"),
    },
    Migration {
        version: 2,
        name: "add_import_mappings",
        sql: include_str!("migrations/v2_import_mappings.sql"),
    },
    Migration {
        version: 3,
        name: "add_import_batches",
        sql: include_str!("migrations/v3_import_batches.sql"),
    },
    Migration {
        version: 4,
        name: "add_tags_and_notes",
        sql: include_str!("migrations/v4_tags_and_notes.sql"),
    },
];

/// Probe summary gathered from an existing database on a strictly read-only
/// connection before opening read-write or applying any PRAGMA writes.
#[derive(Debug)]
pub(crate) struct ExistingDbProbe {
    pub(crate) detected_version: u32,
}

pub(crate) fn validate_migration_list(migrations: &[Migration]) -> Result<u32, StorageError> {
    if migrations.is_empty() {
        return Err(StorageError::InvalidMigrationDefinition {
            detail: "migration list must not be empty".to_string(),
        });
    }

    let mut expected_version: u32 = 1;
    for migration in migrations {
        if migration.version != expected_version {
            return Err(StorageError::InvalidMigrationDefinition {
                detail: format!(
                    "expected contiguous migration version {expected_version}, got {}",
                    migration.version
                ),
            });
        }
        if migration.name.trim().is_empty() {
            return Err(StorageError::InvalidMigrationDefinition {
                detail: format!("migration v{} name must not be empty", migration.version),
            });
        }
        if migration.sql.trim().is_empty() {
            return Err(StorageError::InvalidMigrationDefinition {
                detail: format!("migration v{} SQL must not be empty", migration.version),
            });
        }
        expected_version = expected_version.checked_add(1).ok_or_else(|| {
            StorageError::InvalidMigrationDefinition {
                detail: "migration version overflow".to_string(),
            }
        })?;
    }

    Ok(migrations.last().map(|m| m.version).unwrap_or(0))
}

/// Builds a SQLite `file:` URI with `?mode=ro&immutable=1` so SQLite reads
/// only the main database file without modifying any bytes or creating `-wal`
/// or `-shm` sidecar files.
///
/// Correctly encodes Unix paths, Windows drive paths (`C:\...`), Windows
/// verbatim extended paths (`\\?\...`), Windows UNC paths (`\\server\share\...`),
/// relative paths, spaces, non-ASCII UTF-8 bytes, and URI-reserved characters
/// (`?`, `#`, `%`, `&`, `=`, etc.).
pub(crate) fn build_readonly_immutable_uri(path: &Path) -> Result<String, StorageError> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        build_readonly_immutable_uri_unix_bytes(path.as_os_str().as_bytes())
    }
    #[cfg(not(unix))]
    {
        let raw = path.to_str().ok_or_else(|| StorageError::Validation {
            field: "database_path",
            detail: "database path contains invalid UTF-8".to_string(),
        })?;
        build_readonly_immutable_uri_windows_str(raw)
    }
}

fn push_percent_encoded_byte(out: &mut String, byte: u8) {
    let _ = write!(out, "%{byte:02X}");
}

#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) fn build_readonly_immutable_uri_unix_bytes(
    bytes: &[u8],
) -> Result<String, StorageError> {
    if bytes.is_empty() || bytes.contains(&0) {
        return Err(StorageError::Validation {
            field: "database_path",
            detail: "database path must be non-empty and contain no NUL bytes".to_string(),
        });
    }

    let mut uri = String::with_capacity(bytes.len() + 32);
    if bytes.starts_with(b"/") {
        // `bytes` begins with `/`, yielding `file:///...` (empty authority).
        uri.push_str("file://");
    } else {
        uri.push_str("file:");
    }

    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            uri.push(byte as char);
        } else {
            push_percent_encoded_byte(&mut uri, byte);
        }
    }

    uri.push_str("?mode=ro&immutable=1");
    Ok(uri)
}

#[cfg_attr(unix, allow(dead_code))]
pub(crate) fn build_readonly_immutable_uri_windows_str(raw: &str) -> Result<String, StorageError> {
    if raw.is_empty() || raw.as_bytes().contains(&0) {
        return Err(StorageError::Validation {
            field: "database_path",
            detail: "database path must be non-empty and contain no NUL bytes".to_string(),
        });
    }

    let bytes = raw.as_bytes();
    let mut uri = String::with_capacity(bytes.len() + 40);

    if raw.starts_with(r"\\?\") {
        // Extended-length verbatim path (`\\?\C:\...` or `\\?\UNC\...`):
        // SQLite's Windows VFS strips a single leading `/` before `\\?\`.
        uri.push_str("file:///");
        for (idx, &byte) in bytes.iter().enumerate() {
            let is_drive_colon = idx == 5
                && bytes.len() >= 7
                && bytes[4].is_ascii_alphabetic()
                && bytes[5] == b':'
                && bytes[6] == b'\\';
            if byte.is_ascii_alphanumeric()
                || matches!(byte, b'-' | b'_' | b'.' | b'~')
                || is_drive_colon
            {
                uri.push(byte as char);
            } else {
                push_percent_encoded_byte(&mut uri, byte);
            }
        }
    } else if raw.starts_with(r"\\") || raw.starts_with("//") {
        // Standard UNC path (`\\server\share\...` or `//server/share/...`):
        // avoid `file://server/...` because SQLite rejects non-localhost URI
        // authorities by default. Leading `%5C%5C` decodes to `\\` while
        // bypassing URI authority parsing.
        uri.push_str("file:%5C%5C");
        for &byte in &bytes[2..] {
            if byte == b'\\' || byte == b'/' {
                uri.push_str("%5C");
            } else if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                uri.push(byte as char);
            } else {
                push_percent_encoded_byte(&mut uri, byte);
            }
        }
    } else if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        // Drive-letter absolute path (`C:\...` or `C:/...`):
        // SQLite's Windows VFS strips the leading `/` before `X:`.
        uri.push_str("file:///");
        uri.push(bytes[0] as char);
        uri.push_str(":/");
        for &byte in &bytes[3..] {
            if byte == b'\\' || byte == b'/' {
                uri.push('/');
            } else if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                uri.push(byte as char);
            } else {
                push_percent_encoded_byte(&mut uri, byte);
            }
        }
    } else if bytes[0] == b'\\' || bytes[0] == b'/' {
        // Root-relative path (`\dir\db` or `/dir/db`).
        uri.push_str("file:///");
        for &byte in &bytes[1..] {
            if byte == b'\\' || byte == b'/' {
                uri.push('/');
            } else if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                uri.push(byte as char);
            } else {
                push_percent_encoded_byte(&mut uri, byte);
            }
        }
    } else {
        // Relative path (`sub\dir\db` or drive-relative `C:sub\db`).
        uri.push_str("file:");
        let start = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            uri.push(bytes[0] as char);
            uri.push(':');
            2
        } else {
            0
        };
        for &byte in &bytes[start..] {
            if byte == b'\\' || byte == b'/' {
                uri.push('/');
            } else if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                uri.push(byte as char);
            } else {
                push_percent_encoded_byte(&mut uri, byte);
            }
        }
    }

    uri.push_str("?mode=ro&immutable=1");
    Ok(uri)
}

pub(crate) fn sidecar_path(db_path: &Path, suffix: &str) -> PathBuf {
    let mut os: OsString = db_path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

/// Inspects an existing non-empty database file strictly via a read-only
/// immutable URI (`file:<path>?mode=ro&immutable=1`).
///
/// Because `immutable=1` instructs SQLite to treat the file as strictly
/// read-only and ignore locking/sidecar files, this probe guarantees zero
/// writes and zero `-wal`/`-shm` creation for rejected or unrelated databases.
pub(crate) fn probe_existing_database_immutable(
    path: &Path,
    migrations: &[Migration],
) -> Result<ExistingDbProbe, StorageError> {
    let max_supported = validate_migration_list(migrations)?;
    let uri = build_readonly_immutable_uri(path)?;
    let conn = Connection::open_with_flags(
        &uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    inspect_database_state(&conn, migrations, max_supported, false)
}

/// When an existing database has already been verified as a FillJournal
/// database via [`probe_existing_database_immutable`] AND both `-wal` and
/// `-shm` sidecar files currently exist (indicating an active WAL writer),
/// inspects the live WAL state in read-only mode before opening read-write so
/// an uncheckpointed newer schema version is rejected without opening RW.
pub(crate) fn probe_active_wal_readonly_if_present(
    path: &Path,
    migrations: &[Migration],
) -> Result<(), StorageError> {
    let wal_path = sidecar_path(path, "-wal");
    let shm_path = sidecar_path(path, "-shm");
    let has_active_wal_and_shm = std::fs::metadata(&wal_path)
        .map(|m| m.len() > 0)
        .unwrap_or(false)
        && shm_path.exists();
    if !has_active_wal_and_shm {
        return Ok(());
    }

    let max_supported = validate_migration_list(migrations)?;
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    inspect_database_state(&conn, migrations, max_supported, false)?;
    Ok(())
}

pub(crate) fn inspect_database_state(
    conn: &Connection,
    migrations: &[Migration],
    max_supported: u32,
    allow_empty_new_db: bool,
) -> Result<ExistingDbProbe, StorageError> {
    let app_id: i32 = conn.query_row("PRAGMA application_id;", [], |row| row.get(0))?;
    let raw_user_version: i64 = conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?;
    if raw_user_version < 0 {
        return Err(StorageError::CorruptMigrationState {
            detail: format!("negative PRAGMA user_version ({raw_user_version})"),
        });
    }
    let user_version = raw_user_version as u64;

    if allow_empty_new_db && app_id == 0 && user_version == 0 {
        let user_object_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name NOT LIKE 'sqlite\\_%' ESCAPE '\\';",
            [],
            |row| row.get(0),
        )?;
        if user_object_count == 0 {
            return Ok(ExistingDbProbe {
                detected_version: 0,
            });
        }
    }

    // Gate 1: Every existing FillJournal database must carry FillJournal's own
    // `PRAGMA application_id`. Reject all unrelated databases immediately
    // (including databases with empty `schema_migrations`, `sqliteData`,
    // unrelated WAL databases, or foreign nonzero `application_id` values).
    if app_id != FILLJOURNAL_APPLICATION_ID {
        return Err(StorageError::UnrecognizedDatabase {
            reason: format!(
                "SQLite application_id 0x{app_id:08X} does not match FillJournal (0x{FILLJOURNAL_APPLICATION_ID:08X})"
            ),
        });
    }

    // Gate 2: Reject newer `PRAGMA user_version` immediately, before querying
    // `schema_migrations` columns that a future schema version may have evolved.
    if user_version > u64::from(max_supported) {
        return Err(StorageError::UnsupportedNewerSchemaVersion {
            found: user_version,
            max_supported,
        });
    }

    let has_migrations_table: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations');",
        [],
        |row| row.get::<_, i64>(0).map(|v| v != 0),
    )?;

    if !has_migrations_table {
        return Err(StorageError::UnrecognizedDatabase {
            reason: "database carries FillJournal application_id without a schema_migrations table"
                .to_string(),
        });
    }

    let mut applied_rows: Vec<(u64, String, String)> = Vec::new();
    let mut max_table_version: u64 = 0;

    let mut stmt = conn
        .prepare("SELECT version, name, checksum FROM schema_migrations ORDER BY version ASC;")?;
    let rows = stmt.query_map([], |row| {
        let version: i64 = row.get(0)?;
        let name: String = row.get(1)?;
        let checksum: String = row.get(2)?;
        Ok((version, name, checksum))
    })?;
    for row in rows {
        let (version, name, checksum) = row?;
        if version <= 0 {
            return Err(StorageError::CorruptMigrationState {
                detail: format!("non-positive version {version} in schema_migrations"),
            });
        }
        let version_u64 = version as u64;
        if version_u64 > max_table_version {
            max_table_version = version_u64;
        }
        applied_rows.push((version_u64, name, checksum));
    }

    let detected_version_u64 = user_version.max(max_table_version);

    // Gate 2b: Never touch or overwrite a database with a newer schema_migrations row.
    if detected_version_u64 > u64::from(max_supported) {
        return Err(StorageError::UnsupportedNewerSchemaVersion {
            found: detected_version_u64,
            max_supported,
        });
    }

    // Gate 3: Verify recorded migration history matches user_version and checksums.
    if user_version == 0 || user_version != max_table_version {
        return Err(StorageError::CorruptMigrationState {
            detail: format!(
                "PRAGMA user_version ({user_version}) does not match MAX(schema_migrations.version) ({max_table_version})"
            ),
        });
    }

    let detected_version =
        u32::try_from(detected_version_u64).map_err(|_| StorageError::CorruptMigrationState {
            detail: format!("detected version {detected_version_u64} exceeds u32"),
        })?;

    if applied_rows.len() != detected_version as usize {
        return Err(StorageError::CorruptMigrationState {
            detail: format!(
                "expected {detected_version} applied migration record(s), found {}",
                applied_rows.len()
            ),
        });
    }

    for (index, (recorded_version, recorded_name, recorded_checksum)) in
        applied_rows.iter().enumerate()
    {
        let expected = &migrations[index];
        if *recorded_version != u64::from(expected.version) {
            return Err(StorageError::CorruptMigrationState {
                detail: format!(
                    "expected migration v{} at position {}, found v{recorded_version}",
                    expected.version,
                    index + 1
                ),
            });
        }
        if recorded_name != expected.name {
            return Err(StorageError::CorruptMigrationState {
                detail: format!(
                    "migration v{} name mismatch (expected '{}', found '{recorded_name}')",
                    expected.version, expected.name
                ),
            });
        }
        let expected_checksum = expected.checksum();
        if recorded_checksum != &expected_checksum {
            return Err(StorageError::MigrationChecksumMismatch {
                version: expected.version,
                expected: expected_checksum,
                actual: recorded_checksum.clone(),
            });
        }
    }

    Ok(ExistingDbProbe { detected_version })
}

/// Configures required connection-level PRAGMAs (`busy_timeout`, `foreign_keys`,
/// `journal_mode = WAL`, `synchronous = FULL`) and verifies them.
pub(crate) fn configure_and_verify_pragmas(
    conn: &Connection,
    expect_wal: bool,
) -> Result<String, StorageError> {
    conn.execute_batch(
        "PRAGMA busy_timeout = 5000;
         PRAGMA foreign_keys = ON;
         PRAGMA synchronous = FULL;",
    )?;

    let fk_enabled: i64 = conn.query_row("PRAGMA foreign_keys;", [], |row| row.get(0))?;
    if fk_enabled != 1 {
        return Err(StorageError::PragmaVerificationFailed {
            pragma: "foreign_keys",
            expected: "1".to_string(),
            actual: fk_enabled.to_string(),
        });
    }

    let journal_mode: String = if expect_wal {
        let current_mode: String = conn.query_row("PRAGMA journal_mode;", [], |row| row.get(0))?;
        let mode = if current_mode.eq_ignore_ascii_case("wal") {
            current_mode
        } else {
            conn.query_row("PRAGMA journal_mode = WAL;", [], |row| row.get(0))?
        };
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StorageError::PragmaVerificationFailed {
                pragma: "journal_mode",
                expected: "wal".to_string(),
                actual: mode,
            });
        }
        mode.to_ascii_lowercase()
    } else {
        let mode: String = conn.query_row("PRAGMA journal_mode;", [], |row| row.get(0))?;
        mode.to_ascii_lowercase()
    };

    Ok(journal_mode)
}

struct MigrationTxGuard<'a> {
    conn: &'a mut Connection,
    finished: bool,
}

impl<'a> MigrationTxGuard<'a> {
    fn begin_immediate(conn: &'a mut Connection) -> Result<Self, StorageError> {
        conn.execute_batch("BEGIN IMMEDIATE;")?;
        Ok(Self {
            conn,
            finished: false,
        })
    }

    fn clear_authorizer(&mut self) {
        let _ = self
            .conn
            .authorizer(None::<fn(AuthContext<'_>) -> Authorization>);
    }

    fn commit(mut self) -> Result<(), StorageError> {
        self.clear_authorizer();
        if self.conn.is_autocommit() {
            return Err(StorageError::CorruptMigrationState {
                detail: "enclosing migration transaction was closed unexpectedly before commit"
                    .to_string(),
            });
        }
        self.conn.execute_batch("COMMIT;")?;
        self.finished = true;
        Ok(())
    }

    fn rollback(mut self) {
        self.clear_authorizer();
        if !self.conn.is_autocommit() {
            let _ = self.conn.execute_batch("ROLLBACK;");
        }
        self.finished = true;
    }
}

impl Drop for MigrationTxGuard<'_> {
    fn drop(&mut self) {
        self.clear_authorizer();
        if !self.finished && !self.conn.is_autocommit() {
            let _ = self.conn.execute_batch("ROLLBACK;");
        }
    }
}

/// SQLite authorizer active while executing migration SQL bodies.
///
/// Denies transaction-control (`BEGIN`, `COMMIT`, `END`, `ROLLBACK`), savepoint
/// (`SAVEPOINT`, `RELEASE`), database attachment (`ATTACH`, `DETACH`), and
/// state-changing `PRAGMA` statements while permitting SQLite's read-only
/// inspection pragmas (such as `quick_check`, invoked internally by
/// `ALTER TABLE ... ADD COLUMN ... CHECK(...)`).
fn migration_authorizer(ctx: AuthContext<'_>) -> Authorization {
    match ctx.action {
        AuthAction::Transaction { .. }
        | AuthAction::Savepoint { .. }
        | AuthAction::Attach { .. }
        | AuthAction::Detach { .. } => Authorization::Deny,
        AuthAction::Pragma { pragma_name, .. } => {
            if is_allowed_readonly_migration_pragma(pragma_name) {
                Authorization::Allow
            } else {
                Authorization::Deny
            }
        }
        _ => Authorization::Allow,
    }
}

fn is_allowed_readonly_migration_pragma(pragma_name: &str) -> bool {
    pragma_name.eq_ignore_ascii_case("quick_check")
        || pragma_name.eq_ignore_ascii_case("integrity_check")
        || pragma_name.eq_ignore_ascii_case("foreign_key_check")
        || pragma_name.eq_ignore_ascii_case("table_info")
        || pragma_name.eq_ignore_ascii_case("table_xinfo")
        || pragma_name.eq_ignore_ascii_case("table_list")
        || pragma_name.eq_ignore_ascii_case("index_list")
        || pragma_name.eq_ignore_ascii_case("index_info")
        || pragma_name.eq_ignore_ascii_case("index_xinfo")
        || pragma_name.eq_ignore_ascii_case("foreign_key_list")
}

/// Applies every pending migration in `migrations` transactionally (`BEGIN IMMEDIATE`).
///
/// If any statement in a migration fails—or attempts transaction control,
/// savepoints, `ATTACH`/`DETACH`, or `PRAGMA` statements—SQLite denies the
/// statement and rolls back the entire migration transaction, including DDL,
/// DML, `schema_migrations`, `PRAGMA user_version`, and `PRAGMA application_id`,
/// leaving the database uncorrupted at its prior version.
pub(crate) fn apply_pending_migrations(
    conn: &mut Connection,
    migrations: &[Migration],
    allow_empty_new_db: bool,
) -> Result<u32, StorageError> {
    let max_supported = validate_migration_list(migrations)?;

    // Re-check state before mutating to guard against concurrent upgrades.
    let probe = inspect_database_state(conn, migrations, max_supported, allow_empty_new_db)?;
    let mut current_version = probe.detected_version;

    let mut applied_any = false;
    for migration in migrations {
        if migration.version <= current_version {
            continue;
        }
        let checksum = migration.checksum();
        let applied_at = current_utc_timestamp_string();
        let mut guard = MigrationTxGuard::begin_immediate(conn)?;

        // Defense-in-depth check under the IMMEDIATE write lock.
        let lock_user_version: i64 = guard
            .conn
            .query_row("PRAGMA user_version;", [], |row| row.get(0))?;
        if lock_user_version < 0 || (lock_user_version as u64) > u64::from(max_supported) {
            guard.rollback();
            return Err(StorageError::UnsupportedNewerSchemaVersion {
                found: lock_user_version.max(0) as u64,
                max_supported,
            });
        }
        if (lock_user_version as u32) >= migration.version {
            guard.commit()?;
            current_version = lock_user_version as u32;
            continue;
        }

        if migration.version == 1 {
            if let Err(source) = guard.conn.execute_batch(&format!(
                "PRAGMA application_id = {FILLJOURNAL_APPLICATION_ID};"
            )) {
                guard.rollback();
                return Err(StorageError::MigrationFailed {
                    version: migration.version,
                    name: migration.name.to_string(),
                    source,
                });
            }
        }

        guard.conn.authorizer(Some(migration_authorizer))?;
        let sql_result = guard.conn.execute_batch(migration.sql);
        guard.clear_authorizer();

        if let Err(source) = sql_result {
            guard.rollback();
            return Err(StorageError::MigrationFailed {
                version: migration.version,
                name: migration.name.to_string(),
                source,
            });
        }

        if guard.conn.is_autocommit() {
            guard.rollback();
            return Err(StorageError::CorruptMigrationState {
                detail: format!(
                    "migration v{} ('{}') exited enclosing transaction unexpectedly",
                    migration.version, migration.name
                ),
            });
        }

        let meta_result: Result<(), rusqlite::Error> = (|| {
            guard.conn.execute(
                "INSERT INTO schema_migrations (version, name, checksum, applied_at_utc) VALUES (?1, ?2, ?3, ?4);",
                rusqlite::params![migration.version, migration.name, checksum, applied_at],
            )?;
            guard
                .conn
                .execute_batch(&format!("PRAGMA user_version = {};", migration.version))?;
            Ok(())
        })();

        if let Err(source) = meta_result {
            guard.rollback();
            return Err(StorageError::MigrationFailed {
                version: migration.version,
                name: migration.name.to_string(),
                source,
            });
        }

        // Verify foreign-key consistency before committing the migration.
        let fk_violation_count: i64 = {
            let mut stmt = guard.conn.prepare("PRAGMA foreign_key_check;")?;
            let mut rows = stmt.query([])?;
            let mut count = 0_i64;
            while rows.next()?.is_some() {
                count += 1;
            }
            count
        };
        if fk_violation_count > 0 {
            guard.rollback();
            return Err(StorageError::ForeignKeyViolation {
                detail: format!(
                    "migration v{} ('{}') left {fk_violation_count} foreign key violation(s) and was rolled back",
                    migration.version, migration.name
                ),
            });
        }

        guard.commit()?;
        current_version = migration.version;
        applied_any = true;
    }

    if applied_any {
        // Best-effort passive checkpoint so upgraded `user_version` /
        // `schema_migrations` frames are flushed into the main database file
        // immediately whenever uncontested.
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
    }

    Ok(current_version)
}

/// Returns the current system wall-clock time formatted as canonical RFC 3339 UTC.
///
/// Used exclusively for storage row audit metadata (`created_at_utc`,
/// `updated_at_utc`, `applied_at_utc`). Trade and position calculations never
/// depend on the system clock.
pub(crate) fn current_utc_timestamp_string() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i128::try_from(duration.as_nanos()).unwrap_or(0))
        .unwrap_or(0);
    UtcTimestamp::from_unix_nanos(nanos)
        .unwrap_or_else(|_| UtcTimestamp::from_unix_secs(0).expect("unix epoch is valid"))
        .to_string()
}

/// Pure-Rust streaming FIPS 180-4 SHA-256 hasher using O(1) memory for
/// deterministic migration checksums and database state fingerprints without
/// external crypto dependencies.
pub(crate) struct Sha256Hasher {
    state: [u32; 8],
    buffer: [u8; 64],
    buffer_len: usize,
    total_len: u64,
}

impl Sha256Hasher {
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

    pub(crate) const fn new() -> Self {
        Self {
            state: [
                0x6a09_e667,
                0xbb67_ae85,
                0x3c6e_f372,
                0xa54f_f53a,
                0x510e_527f,
                0x9b05_688c,
                0x1f83_d9ab,
                0x5be0_cd19,
            ],
            buffer: [0; 64],
            buffer_len: 0,
            total_len: 0,
        }
    }

    pub(crate) fn update(&mut self, mut input: &[u8]) {
        self.total_len = self.total_len.wrapping_add(input.len() as u64);

        if self.buffer_len > 0 {
            let needed = 64 - self.buffer_len;
            if input.len() < needed {
                self.buffer[self.buffer_len..self.buffer_len + input.len()].copy_from_slice(input);
                self.buffer_len += input.len();
                return;
            }
            self.buffer[self.buffer_len..64].copy_from_slice(&input[..needed]);
            let block = self.buffer;
            self.compress_block(&block);
            self.buffer_len = 0;
            input = &input[needed..];
        }

        let (chunks, remainder) = input.as_chunks::<64>();
        for chunk in chunks {
            self.compress_block(chunk);
        }

        if !remainder.is_empty() {
            self.buffer[..remainder.len()].copy_from_slice(remainder);
            self.buffer_len = remainder.len();
        }
    }

    pub(crate) fn update_tag(&mut self, tag: &[u8]) {
        self.update(&[0xFF]);
        let len = u64::try_from(tag.len()).unwrap_or(u64::MAX);
        self.update(&len.to_be_bytes());
        self.update(tag);
    }

    pub(crate) fn update_i64(&mut self, value: i64) {
        self.update(&[2]);
        self.update(&value.to_be_bytes());
    }

    pub(crate) fn update_u32(&mut self, value: u32) {
        self.update(&[3]);
        self.update(&value.to_be_bytes());
    }

    fn compress_block(&mut self, chunk: &[u8; 64]) {
        let mut w = [0_u32; 64];
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;

        for (&k_i, &w_i) in Self::K.iter().zip(w.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k_i)
                .wrapping_add(w_i);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }

    pub(crate) fn finalize(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        let mut block = [0_u8; 64];
        block[..self.buffer_len].copy_from_slice(&self.buffer[..self.buffer_len]);
        block[self.buffer_len] = 0x80;
        if self.buffer_len >= 56 {
            self.compress_block(&block);
            block = [0_u8; 64];
        }
        block[56..64].copy_from_slice(&bit_len.to_be_bytes());
        self.compress_block(&block);

        let mut hex = String::with_capacity(64);
        for word in self.state {
            let _ = write!(&mut hex, "{word:08x}");
        }
        hex
    }
}

/// Pure-Rust FIPS 180-4 SHA-256 hex digest for deterministic migration checksums
/// without external crypto crate dependencies.
pub fn sha256_hex(input: &[u8]) -> String {
    let mut hasher = Sha256Hasher::new();
    hasher.update(input);
    hasher.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_fips_test_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // Verify streaming chunked updates match single-shot hashing across block boundaries.
        let sample = b"FillJournal streaming SHA-256 verification payload crossing 64-byte block boundaries cleanly!";
        let mut streamed = Sha256Hasher::new();
        for chunk in sample.chunks(7) {
            streamed.update(chunk);
        }
        assert_eq!(streamed.finalize(), sha256_hex(sample));
    }

    #[test]
    fn migration_checksum_normalizes_crlf_to_lf_and_detects_content_changes() {
        let lf = Migration {
            version: 1,
            name: "sample_schema",
            sql: "CREATE TABLE sample (\n    id INTEGER PRIMARY KEY NOT NULL\n) STRICT;\n",
        };
        let crlf = Migration {
            version: 1,
            name: "sample_schema",
            sql: "CREATE TABLE sample (\r\n    id INTEGER PRIMARY KEY NOT NULL\r\n) STRICT;\r\n",
        };
        let changed = Migration {
            version: 1,
            name: "sample_schema",
            sql: "CREATE TABLE sample (\n    id INTEGER PRIMARY KEY NOT NULL,\n    note TEXT\n) STRICT;\n",
        };

        assert_eq!(lf.checksum(), crlf.checksum());
        assert_ne!(lf.checksum(), changed.checksum());
    }

    #[test]
    fn builds_readonly_immutable_uris_for_unix_and_windows_paths_with_special_chars() {
        assert_eq!(
            build_readonly_immutable_uri_unix_bytes(b"/tmp/dir #1/a?b&c=1%20/db.sqlite3")
                .expect("unix abs"),
            "file:///tmp/dir%20%231/a%3Fb%26c%3D1%2520/db.sqlite3?mode=ro&immutable=1"
        );
        assert_eq!(
            build_readonly_immutable_uri_unix_bytes(b"rel/caf\xC3\xA9 #1.sqlite3")
                .expect("unix rel"),
            "file:rel/caf%C3%A9%20%231.sqlite3?mode=ro&immutable=1"
        );
        assert_eq!(
            build_readonly_immutable_uri_unix_bytes(b"/tmp/tricky?mode=rwc&immutable=0#frag.db")
                .expect("unix query injection"),
            "file:///tmp/tricky%3Fmode%3Drwc%26immutable%3D0%23frag.db?mode=ro&immutable=1"
        );

        // Windows drive-letter path with spaces, #, ?, %, &, =, and Unicode.
        assert_eq!(
            build_readonly_immutable_uri_windows_str(r"C:\Temp\dir #1\a?b&c=1%20\café.sqlite3")
                .expect("win drive"),
            "file:///C:/Temp/dir%20%231/a%3Fb%26c%3D1%2520/caf%C3%A9.sqlite3?mode=ro&immutable=1"
        );

        // Windows extended-length verbatim paths (`\\?\C:\...` and `\\?\UNC\...`).
        assert_eq!(
            build_readonly_immutable_uri_windows_str(r"\\?\C:\dir #1\a%20b.sqlite3")
                .expect("win verbatim"),
            "file:///%5C%5C%3F%5CC:%5Cdir%20%231%5Ca%2520b.sqlite3?mode=ro&immutable=1"
        );
        assert_eq!(
            build_readonly_immutable_uri_windows_str(r"\\?\UNC\server\share\dir #1\db.sqlite3")
                .expect("win verbatim unc"),
            "file:///%5C%5C%3F%5CUNC%5Cserver%5Cshare%5Cdir%20%231%5Cdb.sqlite3?mode=ro&immutable=1"
        );

        // Windows UNC paths (`\\server\share\...` and `//server/share/...`) avoid invalid URI authority error.
        assert_eq!(
            build_readonly_immutable_uri_windows_str(r"\\server\share\dir #1\db.sqlite3")
                .expect("win unc"),
            "file:%5C%5Cserver%5Cshare%5Cdir%20%231%5Cdb.sqlite3?mode=ro&immutable=1"
        );
        assert_eq!(
            build_readonly_immutable_uri_windows_str("//server/share/dir #1/db.sqlite3")
                .expect("win forward unc"),
            "file:%5C%5Cserver%5Cshare%5Cdir%20%231%5Cdb.sqlite3?mode=ro&immutable=1"
        );

        // Windows relative and drive-relative paths.
        assert_eq!(
            build_readonly_immutable_uri_windows_str(r"sub\dir #1\db.sqlite3").expect("win rel"),
            "file:sub/dir%20%231/db.sqlite3?mode=ro&immutable=1"
        );
        assert_eq!(
            build_readonly_immutable_uri_windows_str(r"C:sub\dir #1\db.sqlite3")
                .expect("win drive-rel"),
            "file:C:sub/dir%20%231/db.sqlite3?mode=ro&immutable=1"
        );
    }
}
