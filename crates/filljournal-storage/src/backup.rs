use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use filljournal_calc::{parse_initial_risk, UtcTimestamp};
use filljournal_import::CsvMappingProfile;
use rusqlite::backup::{Backup, StepResult};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::error::StorageError;
use crate::migrations::{
    apply_pending_migrations, build_readonly_immutable_uri, configure_and_verify_pragmas,
    current_utc_timestamp_string, inspect_database_state, sidecar_path, Migration, Sha256Hasher,
    BUILTIN_MIGRATIONS, CURRENT_SCHEMA_VERSION, FILLJOURNAL_APPLICATION_ID,
};
use crate::models::{parse_tick_size, validate_currency, validate_trade_note_body, JournalInfo};
use crate::store::{
    compute_database_state_fingerprint_conn, count_table, decode_non_negative_u64,
    read_account_row, read_fill_row, read_import_batch_account_row, read_import_batch_row,
    read_import_mapping_row, read_instrument_row, read_position_row, read_stored_trade_risk_row,
    read_trade_leg_row, read_trade_note_row, read_trade_row, recalculate_all_in_tx,
};

/// Standard 16-byte SQLite 3 database header magic bytes.
pub const SQLITE_HEADER_MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// Minimum byte size of a valid SQLite 3 database file header.
pub const SQLITE_MIN_HEADER_BYTES: usize = 100;

/// Subdirectory name created alongside the journal database for managed backups.
pub const MANAGED_BACKUPS_DIR_NAME: &str = "backups";

/// Default maximum size (`100 MiB`) enforced on user-imported external backup
/// files (via path or inline bytes). Existing valid journals and app-managed
/// backups (including automatic pre-upgrade and pre-restore snapshots) are not
/// blocked by this external import ceiling.
pub const DEFAULT_MAX_BACKUP_BYTES: u64 = 100 * 1024 * 1024;

/// Maximum configurable explicit `max_file_bytes` ceiling (`100 MiB`) for
/// bounded external backup inspection and restore requests.
pub const MAX_CONFIGURABLE_BACKUP_BYTES: u64 = DEFAULT_MAX_BACKUP_BYTES;

const MAX_BACKUP_ID_LEN: usize = 160;
const BACKUP_PAGES_PER_STEP: i32 = 250;
const MAX_BUSY_RETRIES: u32 = 50;

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(1);
static REFERENCE_SCHEMAS: OnceLock<BTreeMap<u32, SchemaSnapshot>> = OnceLock::new();

/// Reason a managed backup snapshot was created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum BackupReason {
    Manual,
    PreRestore,
    #[serde(rename_all = "camelCase")]
    PreSchemaUpgrade {
        from_version: u32,
        to_version: u32,
    },
}

/// Verified metadata describing a single SQLite backup snapshot.
///
/// Only exposes a safe managed filename (`backup_id`) and never raw host
/// filesystem paths across IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupRecord {
    pub backup_id: String,
    pub reason: BackupReason,
    pub schema_version: u32,
    pub created_at_utc: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub database_state_fingerprint: String,
    pub account_count: u64,
    pub instrument_count: u64,
    pub fill_count: u64,
    pub trade_count: u64,
    pub open_position_count: u64,
    pub tag_count: u64,
    pub note_count: u64,
}

/// Portable backup payload bundling verified [`BackupRecord`] metadata with
/// the standalone SQLite file bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupExportArtifact {
    pub backup: BackupRecord,
    pub bytes: Vec<u8>,
}

/// Options controlling read-only backup inspection and restore.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackupRestoreOptions {
    /// Optional maximum allowed backup file size in bytes (defaults to
    /// [`DEFAULT_MAX_BACKUP_BYTES`], bounded by [`MAX_CONFIGURABLE_BACKUP_BYTES`]).
    #[serde(default)]
    pub max_file_bytes: Option<u64>,
    /// Optional lowercase hex SHA-256 digest observed during prior inspection.
    /// If provided, restore rejects the file if its digest differs.
    #[serde(default)]
    pub expected_sha256: Option<String>,
}

/// Read-only inspection summary of a candidate backup file before restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInspection {
    pub source_label: String,
    pub schema_version: u32,
    pub current_schema_version: u32,
    pub will_upgrade_schema: bool,
    pub size_bytes: u64,
    pub sha256: String,
    pub database_state_fingerprint: String,
    pub account_count: u64,
    pub instrument_count: u64,
    pub fill_count: u64,
    pub trade_count: u64,
    pub open_position_count: u64,
    pub tag_count: u64,
    pub note_count: u64,
    pub import_batch_count: u64,
}

/// Deterministic result returned after atomically restoring a validated backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreBackupResult {
    pub restored_from_schema_version: u32,
    pub active_schema_version: u32,
    pub upgraded_during_restore: bool,
    pub restored_backup_sha256: String,
    pub pre_restore_backup: BackupRecord,
    pub journal_info: JournalInfo,
    pub database_state_fingerprint: String,
}

/// Resolves the backend-managed backups directory located alongside `db_path`.
pub fn resolve_backups_dir(db_path: &Path) -> PathBuf {
    match db_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(MANAGED_BACKUPS_DIR_NAME),
        _ => PathBuf::from(MANAGED_BACKUPS_DIR_NAME),
    }
}

/// Validates that `backup_id` is a safe plain `.sqlite3` filename containing
/// no path separators, drive letters, parent-directory traversal, hidden
/// prefix, or control characters.
pub fn validate_managed_backup_id(backup_id: &str) -> Result<(), StorageError> {
    if backup_id.is_empty() {
        return Err(StorageError::InvalidBackupId {
            backup_id: backup_id.to_string(),
            detail: "backup identifier must not be empty".to_string(),
        });
    }
    if backup_id.len() > MAX_BACKUP_ID_LEN {
        return Err(StorageError::InvalidBackupId {
            backup_id: backup_id.to_string(),
            detail: format!("backup identifier exceeds {MAX_BACKUP_ID_LEN} bytes"),
        });
    }
    if backup_id.starts_with('.') {
        return Err(StorageError::InvalidBackupId {
            backup_id: backup_id.to_string(),
            detail: "backup identifier must not start with '.'".to_string(),
        });
    }
    if !backup_id.ends_with(".sqlite3") {
        return Err(StorageError::InvalidBackupId {
            backup_id: backup_id.to_string(),
            detail: "backup identifier must end with '.sqlite3'".to_string(),
        });
    }
    if backup_id.contains("..") {
        return Err(StorageError::InvalidBackupId {
            backup_id: backup_id.to_string(),
            detail: "backup identifier must not contain '..'".to_string(),
        });
    }
    if !backup_id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(StorageError::InvalidBackupId {
            backup_id: backup_id.to_string(),
            detail: "backup identifier may only contain ASCII letters, digits, '.', '_', and '-'"
                .to_string(),
        });
    }
    let mut components = Path::new(backup_id).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(StorageError::InvalidBackupId {
            backup_id: backup_id.to_string(),
            detail: "backup identifier must be a single plain filename".to_string(),
        }),
    }
}

/// Resolves a validated managed backup identifier strictly inside `backups_dir`,
/// rejecting symlinks and any path escaping `backups_dir`.
pub(crate) fn resolve_managed_backup_path(
    backups_dir: &Path,
    backup_id: &str,
) -> Result<PathBuf, StorageError> {
    validate_managed_backup_id(backup_id)?;
    let candidate = backups_dir.join(backup_id);

    let meta = match fs::symlink_metadata(&candidate) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(StorageError::BackupNotFound {
                backup_id: backup_id.to_string(),
            });
        }
        Err(err) => return Err(StorageError::Io(err)),
    };
    if meta.file_type().is_symlink() {
        return Err(StorageError::InvalidBackupId {
            backup_id: backup_id.to_string(),
            detail: "symlinks are not permitted in managed backups".to_string(),
        });
    }
    if !meta.is_file() {
        return Err(StorageError::InvalidBackupId {
            backup_id: backup_id.to_string(),
            detail: "managed backup entry is not a regular file".to_string(),
        });
    }

    let canonical_dir = fs::canonicalize(backups_dir)?;
    let canonical_candidate = fs::canonicalize(&candidate)?;
    if canonical_candidate.parent() != Some(canonical_dir.as_path()) {
        return Err(StorageError::InvalidBackupId {
            backup_id: backup_id.to_string(),
            detail: "managed backup path resolved outside the backups directory".to_string(),
        });
    }

    Ok(canonical_candidate)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BackupSizePolicy {
    /// Enforce a strict maximum byte ceiling (used for user-imported external
    /// backup files and any request with an explicit `max_file_bytes` limit).
    EnforceLimit(u64),
    /// Allow any valid app-owned managed backup size without imposing the
    /// external import ceiling so existing large journals can always open,
    /// upgrade, list, inspect, download, and restore their managed backups.
    UnboundedManaged,
}

pub(crate) fn resolve_backup_size_limit(max_file_bytes: Option<u64>) -> Result<u64, StorageError> {
    let limit = max_file_bytes.unwrap_or(DEFAULT_MAX_BACKUP_BYTES);
    if limit == 0 || limit > MAX_CONFIGURABLE_BACKUP_BYTES {
        return Err(StorageError::InvalidBackupSizeLimit {
            detail: format!(
                "maxFileBytes ({limit}) must be between 1 and {MAX_CONFIGURABLE_BACKUP_BYTES} bytes"
            ),
        });
    }
    Ok(limit)
}

pub(crate) fn managed_backup_size_policy(
    max_file_bytes: Option<u64>,
) -> Result<BackupSizePolicy, StorageError> {
    match max_file_bytes {
        None => Ok(BackupSizePolicy::UnboundedManaged),
        Some(limit) => Ok(BackupSizePolicy::EnforceLimit(resolve_backup_size_limit(
            Some(limit),
        )?)),
    }
}

/// Copies `src` into a brand-new writable regular file at `dst` without
/// copying read-only file permissions from `src` and without modifying `src`.
fn copy_to_writable_file(src: &Path, dst: &Path) -> Result<(), StorageError> {
    let mut src_file = File::open(src)?;
    let mut dst_file = OpenOptions::new().write(true).create_new(true).open(dst)?;
    std::io::copy(&mut src_file, &mut dst_file)?;
    dst_file.sync_all()?;
    Ok(())
}

/// Private transient staging directory removed automatically on drop.
pub(crate) struct TempStagingDir {
    path: PathBuf,
}

impl TempStagingDir {
    pub(crate) fn new_in(parent: &Path) -> Result<Self, StorageError> {
        fs::create_dir_all(parent)?;
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        for _ in 0..1000 {
            let seq = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir_name = format!(".filljournal-staging-{pid}-{nanos}-{seq}");
            let path = parent.join(dir_name);
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(StorageError::Io(err)),
            }
        }
        Err(StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "failed to allocate unique temporary staging directory",
        )))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempStagingDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn compact_utc_timestamp(rfc3339: &str) -> String {
    let base = rfc3339
        .split('.')
        .next()
        .unwrap_or(rfc3339)
        .trim_end_matches('Z');
    let mut compact = String::with_capacity(16);
    for ch in base.chars() {
        if ch.is_ascii_alphanumeric() {
            compact.push(ch);
        }
    }
    compact.push('Z');
    if compact.len() == 16 {
        compact
    } else {
        "19700101T000000Z".to_string()
    }
}

fn parse_compact_utc_timestamp(token: &str) -> Option<String> {
    let bytes = token.as_bytes();
    if bytes.len() != 16 || bytes[8] != b'T' || bytes[15] != b'Z' {
        return None;
    }
    if !bytes[0..8].iter().all(u8::is_ascii_digit) || !bytes[9..15].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let formatted = format!(
        "{}-{}-{}T{}:{}:{}Z",
        &token[0..4],
        &token[4..6],
        &token[6..8],
        &token[9..11],
        &token[11..13],
        &token[13..15],
    );
    UtcTimestamp::parse_rfc3339_utc(&formatted)
        .ok()
        .map(|ts| ts.to_string())
}

fn build_managed_backup_prefix(
    reason: &BackupReason,
    schema_version: u32,
    ts_compact: &str,
) -> String {
    match reason {
        BackupReason::Manual => format!("filljournal-backup-v{schema_version}-{ts_compact}"),
        BackupReason::PreRestore => {
            format!("filljournal-auto-pre-restore-v{schema_version}-{ts_compact}")
        }
        BackupReason::PreSchemaUpgrade {
            from_version,
            to_version,
        } => {
            format!("filljournal-auto-pre-upgrade-v{from_version}-to-v{to_version}-{ts_compact}")
        }
    }
}

fn parse_backup_filename_metadata(file_name: &str) -> (BackupReason, Option<String>) {
    let stem = file_name.strip_suffix(".sqlite3").unwrap_or(file_name);

    if let Some(rest) = stem.strip_prefix("filljournal-auto-pre-upgrade-v") {
        if let Some((from_str, after_from)) = rest.split_once("-to-v") {
            let mut parts = after_from.split('-');
            if let (Some(to_str), Some(ts_token)) = (parts.next(), parts.next()) {
                if let (Ok(from_version), Ok(to_version)) =
                    (from_str.parse::<u32>(), to_str.parse::<u32>())
                {
                    return (
                        BackupReason::PreSchemaUpgrade {
                            from_version,
                            to_version,
                        },
                        parse_compact_utc_timestamp(ts_token),
                    );
                }
            }
        }
    }

    if let Some(rest) = stem.strip_prefix("filljournal-auto-pre-restore-v") {
        let mut parts = rest.split('-');
        let _ver = parts.next();
        let ts = parts.next().and_then(parse_compact_utc_timestamp);
        return (BackupReason::PreRestore, ts);
    }

    if let Some(rest) = stem.strip_prefix("filljournal-backup-v") {
        let mut parts = rest.split('-');
        let _ver = parts.next();
        let ts = parts.next().and_then(parse_compact_utc_timestamp);
        return (BackupReason::Manual, ts);
    }

    (BackupReason::Manual, None)
}

/// Runs SQLite's WAL-compatible Online Backup API (`sqlite3_backup_init` /
/// `sqlite3_backup_step`) to copy every committed page (including
/// uncheckpointed WAL frames) from `src` into `dst`.
pub(crate) fn run_online_backup(
    src: &Connection,
    dst: &mut Connection,
) -> Result<(), StorageError> {
    let backup = Backup::new(src, dst)?;
    let mut busy_retries = 0_u32;
    loop {
        match backup.step(BACKUP_PAGES_PER_STEP)? {
            StepResult::Done => return Ok(()),
            StepResult::More => continue,
            StepResult::Busy | StepResult::Locked => {
                busy_retries += 1;
                if busy_retries > MAX_BUSY_RETRIES {
                    return Err(StorageError::Io(std::io::Error::new(
                        std::io::ErrorKind::WouldBlock,
                        "SQLite online backup timed out waiting for database lock",
                    )));
                }
                thread::sleep(Duration::from_millis(25));
            }
            _ => continue,
        }
    }
}

fn check_sqlite_integrity_and_fks(conn: &Connection) -> Result<(), StorageError> {
    let mut stmt = conn.prepare("PRAGMA integrity_check;")?;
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

    let mut fk_stmt = conn.prepare("PRAGMA foreign_key_check;")?;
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

struct TableCounts {
    account_count: u64,
    instrument_count: u64,
    fill_count: u64,
    trade_count: u64,
    open_position_count: u64,
    tag_count: u64,
    note_count: u64,
    import_batch_count: u64,
}

fn read_table_counts(conn: &Connection, schema_version: u32) -> Result<TableCounts, StorageError> {
    let account_count = count_table(conn, "accounts")?;
    let instrument_count = count_table(conn, "instruments")?;
    let fill_count = count_table(conn, "fills")?;
    let trade_count = count_table(conn, "trades")?;
    let open_position_count = count_table(conn, "positions")?;
    let import_batch_count = if schema_version >= 3 {
        count_table(conn, "import_batches")?
    } else {
        0
    };
    let (tag_count, note_count) = if schema_version >= 4 {
        (
            count_table(conn, "tags")?,
            count_table(conn, "trade_notes")?,
        )
    } else {
        (0, 0)
    };
    Ok(TableCounts {
        account_count,
        instrument_count,
        fill_count,
        trade_count,
        open_position_count,
        tag_count,
        note_count,
        import_batch_count,
    })
}

fn stream_file_sha256_and_validate_header(
    path: &Path,
    size_policy: BackupSizePolicy,
) -> Result<(u64, String), StorageError> {
    let meta = fs::metadata(path)?;
    if meta.is_dir() {
        return Err(StorageError::InvalidBackupFile {
            reason: "backup path points to a directory".to_string(),
        });
    }
    if meta.len() == 0 {
        return Err(StorageError::InvalidBackupFile {
            reason: "backup file is empty (0 bytes)".to_string(),
        });
    }
    if let BackupSizePolicy::EnforceLimit(max_bytes) = size_policy {
        if meta.len() > max_bytes {
            return Err(StorageError::BackupFileTooLarge {
                actual_bytes: meta.len(),
                max_bytes,
            });
        }
    }

    let mut file = File::open(path)?;
    let mut hasher = Sha256Hasher::new();
    let mut header = Vec::with_capacity(SQLITE_MIN_HEADER_BYTES);
    let mut total_bytes: u64 = 0;
    let mut buf = [0_u8; 64 * 1024];

    loop {
        let to_read = match size_policy {
            BackupSizePolicy::EnforceLimit(max_bytes) => {
                let remaining_plus_one = max_bytes.saturating_add(1).saturating_sub(total_bytes);
                if remaining_plus_one == 0 {
                    return Err(StorageError::BackupFileTooLarge {
                        actual_bytes: total_bytes,
                        max_bytes,
                    });
                }
                usize::try_from(remaining_plus_one.min(buf.len() as u64)).unwrap_or(buf.len())
            }
            BackupSizePolicy::UnboundedManaged => buf.len(),
        };
        let read_n = file.read(&mut buf[..to_read])?;
        if read_n == 0 {
            break;
        }
        total_bytes = total_bytes.saturating_add(read_n as u64);
        if let BackupSizePolicy::EnforceLimit(max_bytes) = size_policy {
            if total_bytes > max_bytes {
                return Err(StorageError::BackupFileTooLarge {
                    actual_bytes: total_bytes,
                    max_bytes,
                });
            }
        }
        if header.len() < SQLITE_MIN_HEADER_BYTES {
            let need = (SQLITE_MIN_HEADER_BYTES - header.len()).min(read_n);
            header.extend_from_slice(&buf[..need]);
        }
        hasher.update(&buf[..read_n]);
    }

    validate_sqlite_header_bytes(&header, total_bytes)?;
    Ok((total_bytes, hasher.finalize()))
}

pub(crate) fn validate_sqlite_header_bytes(
    header: &[u8],
    total_bytes: u64,
) -> Result<(), StorageError> {
    if total_bytes == 0 {
        return Err(StorageError::InvalidBackupFile {
            reason: "backup file is empty (0 bytes)".to_string(),
        });
    }
    if header.len() < SQLITE_MIN_HEADER_BYTES || total_bytes < SQLITE_MIN_HEADER_BYTES as u64 {
        return Err(StorageError::InvalidBackupFile {
            reason: format!(
                "file is too small ({total_bytes} bytes) to be a valid SQLite 3 database"
            ),
        });
    }
    if &header[..SQLITE_HEADER_MAGIC.len()] != SQLITE_HEADER_MAGIC {
        return Err(StorageError::InvalidBackupFile {
            reason: "file does not have a valid SQLite 3 header magic signature".to_string(),
        });
    }
    Ok(())
}

fn stream_file_sha256_unbounded(path: &Path) -> Result<(u64, String), StorageError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256Hasher::new();
    let mut total_bytes: u64 = 0;
    let mut buf = [0_u8; 64 * 1024];
    loop {
        let read_n = file.read(&mut buf)?;
        if read_n == 0 {
            break;
        }
        total_bytes = total_bytes.saturating_add(read_n as u64);
        hasher.update(&buf[..read_n]);
    }
    Ok((total_bytes, hasher.finalize()))
}

/// Canonical SQLite DDL normalizer used to compare candidate `sqlite_master`
/// DDL against the real migration-built reference schema across CRLF and LF
/// platforms without changing quoted string literals or identifiers.
fn normalize_sqlite_ddl(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0;
    let mut pending_space = false;

    while i < bytes.len() {
        let b = bytes[i];

        // Preserve single-quoted string literals verbatim (including `''` escapes).
        if b == b'\'' {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            out.push('\'');
            i += 1;
            while i < bytes.len() {
                let ch = sql[i..].chars().next().unwrap_or('\0');
                out.push(ch);
                i += ch.len_utf8();
                if ch == '\'' {
                    if i < bytes.len() && bytes[i] == b'\'' {
                        out.push('\'');
                        i += 1;
                    } else {
                        break;
                    }
                }
            }
            continue;
        }

        // Preserve double-quoted identifiers verbatim (including `""` escapes).
        if b == b'"' {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            out.push('"');
            i += 1;
            while i < bytes.len() {
                let ch = sql[i..].chars().next().unwrap_or('\0');
                out.push(ch);
                i += ch.len_utf8();
                if ch == '"' {
                    if i < bytes.len() && bytes[i] == b'"' {
                        out.push('"');
                        i += 1;
                    } else {
                        break;
                    }
                }
            }
            continue;
        }

        // Skip `--` line comments as whitespace.
        if b == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' {
            pending_space = true;
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        // Skip `/* ... */` block comments as whitespace.
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            pending_space = true;
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }

        if b.is_ascii_whitespace() {
            pending_space = true;
            i += 1;
            continue;
        }

        if pending_space && !out.is_empty() {
            out.push(' ');
        }
        pending_space = false;
        let ch = sql[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }

    out.trim().to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ColumnSchema {
    cid: i64,
    name: String,
    declared_type: String,
    not_null: bool,
    default_value: Option<String>,
    primary_key_order: i64,
    hidden: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ForeignKeySchema {
    referenced_table: String,
    column_pairs: Vec<(String, String)>,
    on_update: String,
    on_delete: String,
    match_clause: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct IndexColumnSchema {
    name: Option<String>,
    desc: bool,
    collation: String,
    is_key: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ExplicitIndexSchema {
    name: String,
    unique: bool,
    partial: bool,
    columns: Vec<IndexColumnSchema>,
    normalized_sql: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct AutoIndexSchema {
    origin: String,
    unique: bool,
    partial: bool,
    columns: Vec<IndexColumnSchema>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TableSchema {
    without_rowid: bool,
    strict: bool,
    normalized_sql: String,
    columns: Vec<ColumnSchema>,
    foreign_keys: BTreeSet<ForeignKeySchema>,
    explicit_indexes: BTreeMap<String, ExplicitIndexSchema>,
    auto_indexes: BTreeMap<AutoIndexSchema, usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SchemaSnapshot {
    tables: BTreeMap<String, TableSchema>,
    triggers_and_views: BTreeSet<(String, String, String, String)>,
}

fn quote_sqlite_ident(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

fn extract_schema_snapshot(conn: &Connection) -> Result<SchemaSnapshot, StorageError> {
    let mut triggers_and_views = BTreeSet::new();
    {
        let mut stmt = conn.prepare(
            "SELECT type, name, tbl_name, COALESCE(sql, '')
             FROM sqlite_master
             WHERE type IN ('trigger', 'view')
             ORDER BY type ASC, name ASC;",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;
        for row in rows {
            let (obj_type, name, tbl_name, sql) = row?;
            triggers_and_views.insert((obj_type, name, tbl_name, normalize_sqlite_ddl(&sql)));
        }
    }

    let mut table_ddls: BTreeMap<String, String> = BTreeMap::new();
    let mut index_ddls: BTreeMap<String, String> = BTreeMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT type, name, sql
             FROM sqlite_master
             WHERE type IN ('table', 'index')
               AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\';",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;
        for row in rows {
            let (obj_type, name, sql) = row?;
            let normalized = sql.as_deref().map(normalize_sqlite_ddl).unwrap_or_default();
            match obj_type.as_str() {
                "table" => {
                    table_ddls.insert(name, normalized);
                }
                "index" => {
                    index_ddls.insert(name, normalized);
                }
                _ => {}
            }
        }
    }

    let mut tables = BTreeMap::new();
    {
        let mut stmt = conn.prepare("PRAGMA table_list;")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let schema: String = row.get(0)?;
            let name: String = row.get(1)?;
            let table_type: String = row.get(2)?;
            let wr: i64 = row.get(4)?;
            let strict: i64 = row.get(5)?;
            if schema != "main" || name.starts_with("sqlite_") {
                continue;
            }
            if table_type != "table" {
                return Err(StorageError::BackupSchemaMismatch {
                    detail: format!(
                        "unexpected non-table object '{name}' (type '{table_type}') in database schema"
                    ),
                });
            }

            let quoted_table = quote_sqlite_ident(&name);
            let mut columns = Vec::new();
            {
                let mut col_stmt = conn.prepare(&format!("PRAGMA table_xinfo({quoted_table});"))?;
                let mut col_rows = col_stmt.query([])?;
                while let Some(col_row) = col_rows.next()? {
                    let cid: i64 = col_row.get(0)?;
                    let col_name: String = col_row.get(1)?;
                    let col_type: String = col_row.get(2)?;
                    let not_null: i64 = col_row.get(3)?;
                    let dflt_value: Option<String> = col_row.get(4)?;
                    let pk: i64 = col_row.get(5)?;
                    let hidden: i64 = col_row.get(6)?;
                    columns.push(ColumnSchema {
                        cid,
                        name: col_name,
                        declared_type: col_type.trim().to_ascii_uppercase(),
                        not_null: not_null != 0,
                        default_value: dflt_value.map(|v| normalize_sqlite_ddl(&v)),
                        primary_key_order: pk,
                        hidden,
                    });
                }
            }

            struct RawForeignKeyGroup {
                referenced_table: String,
                seq_cols: Vec<(i64, String, String)>,
                on_update: String,
                on_delete: String,
                match_clause: String,
            }

            let mut fk_groups: BTreeMap<i64, RawForeignKeyGroup> = BTreeMap::new();
            {
                let mut fk_stmt =
                    conn.prepare(&format!("PRAGMA foreign_key_list({quoted_table});"))?;
                let mut fk_rows = fk_stmt.query([])?;
                while let Some(fk_row) = fk_rows.next()? {
                    let id: i64 = fk_row.get(0)?;
                    let seq: i64 = fk_row.get(1)?;
                    let ref_table: String = fk_row.get(2)?;
                    let from_col: String = fk_row.get(3)?;
                    let to_col: Option<String> = fk_row.get(4)?;
                    let on_update: String = fk_row.get(5)?;
                    let on_delete: String = fk_row.get(6)?;
                    let match_clause: String = fk_row.get(7)?;

                    let entry = fk_groups.entry(id).or_insert_with(|| RawForeignKeyGroup {
                        referenced_table: ref_table,
                        seq_cols: Vec::new(),
                        on_update: on_update.to_ascii_uppercase(),
                        on_delete: on_delete.to_ascii_uppercase(),
                        match_clause: match_clause.to_ascii_uppercase(),
                    });
                    entry
                        .seq_cols
                        .push((seq, from_col, to_col.unwrap_or_default()));
                }
            }
            let mut foreign_keys = BTreeSet::new();
            for mut group in fk_groups.into_values() {
                group.seq_cols.sort_by_key(|(seq, _, _)| *seq);
                let column_pairs = group
                    .seq_cols
                    .into_iter()
                    .map(|(_, from_col, to_col)| (from_col, to_col))
                    .collect();
                foreign_keys.insert(ForeignKeySchema {
                    referenced_table: group.referenced_table,
                    column_pairs,
                    on_update: group.on_update,
                    on_delete: group.on_delete,
                    match_clause: group.match_clause,
                });
            }

            let mut explicit_indexes = BTreeMap::new();
            let mut auto_indexes: BTreeMap<AutoIndexSchema, usize> = BTreeMap::new();
            {
                let mut idx_stmt = conn.prepare(&format!("PRAGMA index_list({quoted_table});"))?;
                let mut idx_rows = idx_stmt.query([])?;
                while let Some(idx_row) = idx_rows.next()? {
                    let idx_name: String = idx_row.get(1)?;
                    let unique: i64 = idx_row.get(2)?;
                    let origin: String = idx_row.get(3)?;
                    let partial: i64 = idx_row.get(4)?;

                    let quoted_idx = quote_sqlite_ident(&idx_name);
                    let mut idx_cols = Vec::new();
                    {
                        let mut xinfo_stmt =
                            conn.prepare(&format!("PRAGMA index_xinfo({quoted_idx});"))?;
                        let mut xinfo_rows = xinfo_stmt.query([])?;
                        while let Some(xrow) = xinfo_rows.next()? {
                            let col_name: Option<String> = xrow.get(2)?;
                            let desc: i64 = xrow.get(3)?;
                            let coll: String = xrow.get(4)?;
                            let key: i64 = xrow.get(5)?;
                            idx_cols.push(IndexColumnSchema {
                                name: col_name,
                                desc: desc != 0,
                                collation: coll.to_ascii_uppercase(),
                                is_key: key != 0,
                            });
                        }
                    }

                    if origin == "c" {
                        let normalized_sql = index_ddls.get(&idx_name).cloned().unwrap_or_default();
                        explicit_indexes.insert(
                            idx_name.clone(),
                            ExplicitIndexSchema {
                                name: idx_name,
                                unique: unique != 0,
                                partial: partial != 0,
                                columns: idx_cols,
                                normalized_sql,
                            },
                        );
                    } else {
                        let key = AutoIndexSchema {
                            origin,
                            unique: unique != 0,
                            partial: partial != 0,
                            columns: idx_cols,
                        };
                        *auto_indexes.entry(key).or_insert(0) += 1;
                    }
                }
            }

            let normalized_sql = table_ddls.get(&name).cloned().unwrap_or_default();
            tables.insert(
                name,
                TableSchema {
                    without_rowid: wr != 0,
                    strict: strict != 0,
                    normalized_sql,
                    columns,
                    foreign_keys,
                    explicit_indexes,
                    auto_indexes,
                },
            );
        }
    }

    Ok(SchemaSnapshot {
        tables,
        triggers_and_views,
    })
}

/// Builds and caches the exact canonical [`SchemaSnapshot`] produced by running
/// the real `BUILTIN_MIGRATIONS[..version]` for every supported schema version
/// `1..=CURRENT_SCHEMA_VERSION`.
fn reference_schema_for_version(
    schema_version: u32,
) -> Result<&'static SchemaSnapshot, StorageError> {
    let all = REFERENCE_SCHEMAS.get_or_init(|| {
        let mut map = BTreeMap::new();
        for version in 1..=CURRENT_SCHEMA_VERSION {
            let mut conn =
                Connection::open_in_memory().expect("open in-memory sqlite for reference schema");
            configure_and_verify_pragmas(&conn, false)
                .expect("configure reference schema connection");
            let applied =
                apply_pending_migrations(&mut conn, &BUILTIN_MIGRATIONS[..version as usize], true)
                    .expect("apply builtin migrations to reference schema");
            assert_eq!(applied, version);
            let snapshot =
                extract_schema_snapshot(&conn).expect("extract canonical reference schema");
            map.insert(version, snapshot);
        }
        map
    });

    all.get(&schema_version)
        .ok_or_else(|| StorageError::BackupSchemaMismatch {
            detail: format!("unsupported FillJournal schema version v{schema_version}"),
        })
}

/// Verifies that `conn`'s schema matches the exact schema produced by the real
/// FillJournal migrations for `schema_version`, including tables, `STRICT`
/// status, exact column names and declared types (forbidding `REAL`/`BLOB`),
/// `CHECK` constraints, `PRIMARY KEY` / `UNIQUE` constraints, explicit indexes,
/// foreign-key definitions, and absence of unexpected triggers or views.
fn verify_backup_schema_structure(
    conn: &Connection,
    schema_version: u32,
) -> Result<(), StorageError> {
    let expected = reference_schema_for_version(schema_version)?;
    let actual = extract_schema_snapshot(conn)?;

    if actual.triggers_and_views != expected.triggers_and_views {
        return Err(StorageError::BackupSchemaMismatch {
            detail: format!(
                "backup contains unexpected trigger(s) or view(s): found {}",
                actual.triggers_and_views.len()
            ),
        });
    }

    for actual_name in actual.tables.keys() {
        if !expected.tables.contains_key(actual_name) {
            return Err(StorageError::BackupSchemaMismatch {
                detail: format!(
                    "backup contains unexpected table '{actual_name}' for schema v{schema_version}"
                ),
            });
        }
    }

    for (table_name, expected_table) in &expected.tables {
        let Some(actual_table) = actual.tables.get(table_name) else {
            return Err(StorageError::BackupSchemaMismatch {
                detail: format!(
                    "backup is missing required table '{table_name}' for schema v{schema_version}"
                ),
            });
        };

        if actual_table.strict != expected_table.strict {
            return Err(StorageError::BackupSchemaMismatch {
                detail: format!(
                    "table '{table_name}' STRICT status does not match schema v{schema_version}"
                ),
            });
        }
        if actual_table.without_rowid != expected_table.without_rowid {
            return Err(StorageError::BackupSchemaMismatch {
                detail: format!("table '{table_name}' WITHOUT ROWID status does not match schema v{schema_version}"),
            });
        }
        for col in &actual_table.columns {
            if col.declared_type != "TEXT" && col.declared_type != "INTEGER" {
                return Err(StorageError::BackupSchemaMismatch {
                    detail: format!(
                        "column '{table_name}.{}' has disallowed type '{}' (only STRICT TEXT and INTEGER are permitted)",
                        col.name, col.declared_type
                    ),
                });
            }
        }
        if actual_table.columns != expected_table.columns {
            return Err(StorageError::BackupSchemaMismatch {
                detail: format!(
                    "table '{table_name}' column definitions do not match FillJournal schema v{schema_version}"
                ),
            });
        }
        if actual_table.foreign_keys != expected_table.foreign_keys {
            return Err(StorageError::BackupSchemaMismatch {
                detail: format!(
                    "table '{table_name}' foreign-key definitions do not match FillJournal schema v{schema_version}"
                ),
            });
        }
        if actual_table.explicit_indexes != expected_table.explicit_indexes {
            return Err(StorageError::BackupSchemaMismatch {
                detail: format!(
                    "table '{table_name}' index definitions do not match FillJournal schema v{schema_version}"
                ),
            });
        }
        if actual_table.auto_indexes != expected_table.auto_indexes {
            return Err(StorageError::BackupSchemaMismatch {
                detail: format!(
                    "table '{table_name}' UNIQUE / PRIMARY KEY constraints do not match FillJournal schema v{schema_version}"
                ),
            });
        }
        if actual_table.normalized_sql != expected_table.normalized_sql {
            return Err(StorageError::BackupSchemaMismatch {
                detail: format!(
                    "table '{table_name}' DDL constraints do not match FillJournal schema v{schema_version}"
                ),
            });
        }
    }

    Ok(())
}

fn validate_rfc3339_utc(context: &'static str, raw: &str) -> Result<UtcTimestamp, StorageError> {
    UtcTimestamp::parse_rfc3339_utc(raw).map_err(|err| StorageError::CorruptData {
        context,
        detail: format!("invalid UTC timestamp '{raw}': {err}"),
    })
}

fn validate_split_timestamp(
    context: &'static str,
    utc_raw: &str,
    parsed: UtcTimestamp,
    stored_secs: i64,
    stored_subsec_nanos: i64,
) -> Result<(), StorageError> {
    let expected_secs =
        i64::try_from(parsed.as_unix_secs()).map_err(|_| StorageError::CorruptData {
            context,
            detail: format!("UTC timestamp '{utc_raw}' unix seconds overflow i64"),
        })?;
    let expected_nanos = i64::from(parsed.subsec_nanos());
    if stored_secs != expected_secs || stored_subsec_nanos != expected_nanos {
        return Err(StorageError::CorruptData {
            context,
            detail: format!(
                "stored timestamp components ({stored_secs}s, {stored_subsec_nanos}ns) disagree with UTC timestamp '{utc_raw}' (expected {expected_secs}s, {expected_nanos}ns)"
            ),
        });
    }
    Ok(())
}

/// Verifies every stored row in the candidate backup contains zero `REAL` or
/// `BLOB` values, has consistent split timestamp columns across every table
/// storing both RFC 3339 UTC strings and integer second/nanosecond components,
/// and deserializes cleanly as valid FillJournal accounts, instruments, exact
/// `TEXT` decimals, trades, tags, and notes.
fn verify_backup_data_integrity(
    conn: &Connection,
    schema_version: u32,
) -> Result<(), StorageError> {
    let reference = reference_schema_for_version(schema_version)?;

    // Gate A: Ensure zero REAL or BLOB runtime storage values exist in any table.
    for table_name in reference.tables.keys() {
        let quoted = quote_sqlite_ident(table_name);
        let mut stmt = conn.prepare(&format!("SELECT * FROM {quoted};"))?;
        let col_count = stmt.column_count();
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            for col_idx in 0..col_count {
                match row.get_ref(col_idx)? {
                    ValueRef::Real(_) => {
                        return Err(StorageError::BackupSchemaMismatch {
                            detail: format!(
                                "table '{table_name}' contains a floating-point REAL value; FillJournal requires exact TEXT decimals"
                            ),
                        });
                    }
                    ValueRef::Blob(_) => {
                        return Err(StorageError::BackupSchemaMismatch {
                            detail: format!(
                                "table '{table_name}' contains an unexpected BLOB value"
                            ),
                        });
                    }
                    ValueRef::Null | ValueRef::Integer(_) | ValueRef::Text(_) => {}
                }
            }
        }
    }

    // Gate B: Validate domain rows, audit timestamps, and split timestamp consistency.
    {
        let mut stmt = conn.prepare("SELECT applied_at_utc FROM schema_migrations;")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        for row in rows {
            let applied_at = row?;
            validate_rfc3339_utc("schema_migrations.applied_at_utc", &applied_at)?;
        }
    }

    {
        let mut stmt = conn.prepare(
            "SELECT account_id, display_name, account_kind, base_currency,
                    broker, is_archived, notes, created_at_utc, updated_at_utc
             FROM accounts;",
        )?;
        let rows = stmt.query_map([], read_account_row)?;
        for row in rows {
            let acc = row??;
            validate_currency("accounts.base_currency", &acc.base_currency)?;
            validate_rfc3339_utc("accounts.created_at_utc", &acc.created_at_utc)?;
            validate_rfc3339_utc("accounts.updated_at_utc", &acc.updated_at_utc)?;
        }
    }

    {
        let mut stmt = conn.prepare(
            "SELECT symbol, root_symbol, name, asset_class, currency,
                    multiplier, tick_size, created_at_utc, updated_at_utc
             FROM instruments;",
        )?;
        let rows = stmt.query_map([], read_instrument_row)?;
        for row in rows {
            let inst = row??;
            validate_currency("instruments.currency", &inst.currency)?;
            let _ = inst.to_contract_spec()?;
            if let Some(tick) = inst.tick_size.as_deref() {
                parse_tick_size(tick).map_err(|err| StorageError::CorruptData {
                    context: "instruments.tick_size",
                    detail: format!("instrument '{}': {err}", inst.symbol),
                })?;
            }
            validate_rfc3339_utc("instruments.created_at_utc", &inst.created_at_utc)?;
            validate_rfc3339_utc("instruments.updated_at_utc", &inst.updated_at_utc)?;
        }
    }

    {
        let fills_sql = if schema_version >= 3 {
            "SELECT id, fill_id, order_id, sequence, timestamp_utc, account_id, contract,
                    side, quantity, price, commission, fee, import_batch_id, created_at_utc,
                    timestamp_secs, timestamp_subsec_nanos
             FROM fills;"
        } else {
            "SELECT id, fill_id, order_id, sequence, timestamp_utc, account_id, contract,
                    side, quantity, price, commission, fee, NULL AS import_batch_id, created_at_utc,
                    timestamp_secs, timestamp_subsec_nanos
             FROM fills;"
        };
        let mut stmt = conn.prepare(fills_sql)?;
        let rows = stmt.query_map([], |row| {
            let fill_res = read_fill_row(row)?;
            let ts_secs: i64 = row.get(14)?;
            let ts_nanos: i64 = row.get(15)?;
            Ok((fill_res, ts_secs, ts_nanos))
        })?;
        for row in rows {
            let (fill_res, ts_secs, ts_nanos) = row?;
            let fill = fill_res?;
            let calc_fill = fill.to_calc_fill()?;
            validate_split_timestamp(
                "fills.timestamp_secs",
                &fill.timestamp_utc,
                calc_fill.timestamp_utc,
                ts_secs,
                ts_nanos,
            )?;
            validate_rfc3339_utc("fills.created_at_utc", &fill.created_at_utc)?;
        }
    }

    {
        let mut stmt = conn.prepare(
            "SELECT trade_id, account_id, contract, opening_fill_id,
                    opening_side, opening_role, opening_quantity,
                    currency, initial_risk, updated_at_utc
             FROM trade_risks;",
        )?;
        let rows = stmt.query_map([], read_stored_trade_risk_row)?;
        for row in rows {
            let risk = row??;
            let _ = risk.trade_identity.validate_and_parse_quantity()?;
            if let Some(initial_risk) = risk.initial_risk.as_deref() {
                parse_initial_risk(initial_risk).map_err(|err| StorageError::CorruptData {
                    context: "trade_risks.initial_risk",
                    detail: format!("{err}"),
                })?;
            }
            validate_rfc3339_utc("trade_risks.updated_at_utc", &risk.updated_at_utc)?;
        }
    }

    {
        let mut stmt = conn.prepare(
            "SELECT trade_id, account_id, contract, instrument, currency,
                    contract_multiplier, side, status, opened_at_utc, closed_at_utc,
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
                    has_missing_fee, has_missing_cost,
                    opened_at_secs, opened_at_subsec_nanos
             FROM trades;",
        )?;
        let rows = stmt.query_map([], |row| {
            let opened_at_utc_raw: String = row.get(8)?;
            let trade_res = read_trade_row(row)?;
            let opened_at_secs: i64 = row.get(39)?;
            let opened_at_subsec_nanos: i64 = row.get(40)?;
            Ok((
                opened_at_utc_raw,
                trade_res,
                opened_at_secs,
                opened_at_subsec_nanos,
            ))
        })?;
        for row in rows {
            let (opened_at_utc_raw, trade_res, opened_at_secs, opened_at_subsec_nanos) = row?;
            let trade = trade_res?;
            validate_split_timestamp(
                "trades.opened_at_secs",
                &opened_at_utc_raw,
                trade.opened_at,
                opened_at_secs,
                opened_at_subsec_nanos,
            )?;
            if let Some(closed_at) = trade.closed_at {
                if closed_at < trade.opened_at {
                    return Err(StorageError::CorruptData {
                        context: "trades.closed_at_utc",
                        detail: format!(
                            "trade '{}' closed_at ({closed_at}) precedes opened_at ({})",
                            trade.trade_id, trade.opened_at
                        ),
                    });
                }
            }
        }
    }

    {
        let mut stmt = conn.prepare(
            "SELECT trade_id, fill_id, order_id, sequence, timestamp_utc, side, role,
                    quantity, fill_quantity, price, notional_value, matched_entry_price,
                    position_quantity_after, position_average_entry_price_after,
                    commission, fee,
                    allocated_commission_state, allocated_commission,
                    allocated_fee_state, allocated_fee,
                    allocated_cost_state, allocated_cost,
                    matched_entry_cost_state, matched_entry_cost,
                    realized_gross_pnl,
                    realized_cost_state, realized_cost,
                    realized_net_pnl_state, realized_net_pnl
             FROM trade_legs;",
        )?;
        let rows = stmt.query_map([], read_trade_leg_row)?;
        for row in rows {
            let _ = row??;
        }
    }

    {
        let missing_opening_legs: i64 = conn.query_row(
            "SELECT COUNT(*) FROM trades t
             WHERE NOT EXISTS (
                 SELECT 1 FROM trade_legs tl
                 WHERE tl.trade_id = t.trade_id AND tl.leg_index = 0
             );",
            [],
            |row| row.get(0),
        )?;
        if missing_opening_legs > 0 {
            return Err(StorageError::CorruptData {
                context: "trade_legs",
                detail: format!(
                    "{missing_opening_legs} trade(s) in backup are missing opening leg index 0"
                ),
            });
        }
    }

    {
        let mut stmt = conn.prepare(
            "SELECT account_id, contract, instrument, currency, contract_multiplier,
                    trade_id, side, quantity, average_entry_price, notional_value,
                    open_commission_state, open_commission,
                    open_fee_state, open_fee,
                    open_cost_state, open_cost,
                    opened_at_utc, last_fill_at_utc,
                    has_missing_fee, has_missing_cost
             FROM positions;",
        )?;
        let rows = stmt.query_map([], read_position_row)?;
        for row in rows {
            let _ = row??;
        }
    }

    if schema_version >= 2 {
        let mut stmt = conn.prepare(
            "SELECT mapping_id, name, description, source_format, row_mode,
                    mapping_schema_version, mapping_json, created_at_utc, updated_at_utc
             FROM import_mappings;",
        )?;
        let rows = stmt.query_map([], read_import_mapping_row)?;
        for row in rows {
            let mapping = row??;
            let _ = CsvMappingProfile::from_json_str(&mapping.mapping_json)?;
            if let Some(ts) = mapping.created_at_utc.as_deref() {
                validate_rfc3339_utc("import_mappings.created_at_utc", ts)?;
            }
            if let Some(ts) = mapping.updated_at_utc.as_deref() {
                validate_rfc3339_utc("import_mappings.updated_at_utc", ts)?;
            }
        }
    }

    if schema_version >= 3 {
        let mut batch_stmt = conn.prepare(
            "SELECT batch_id, importer_id, mapping_id, mapping_name, row_mode,
                    source_label, source_sha256, file_size_bytes, total_data_rows,
                    imported_executions, duplicate_in_database_executions,
                    duplicate_in_file_executions, status, imported_at_utc, undone_at_utc
             FROM import_batches;",
        )?;
        let batch_rows = batch_stmt.query_map([], read_import_batch_row)?;
        for row in batch_rows {
            let batch = row??;
            validate_rfc3339_utc("import_batches.imported_at_utc", &batch.imported_at_utc)?;
            if let Some(undone) = batch.undone_at_utc.as_deref() {
                validate_rfc3339_utc("import_batches.undone_at_utc", undone)?;
            }
        }

        let mut acc_stmt = conn.prepare(
            "SELECT batch_id, account_id, imported_executions FROM import_batch_accounts;",
        )?;
        let acc_rows = acc_stmt.query_map([], read_import_batch_account_row)?;
        for row in acc_rows {
            let _ = row??;
        }
    }

    if schema_version >= 4 {
        let mut tag_stmt = conn.prepare(
            "SELECT tag_id, name, normalized_name, created_at_utc, updated_at_utc FROM tags;",
        )?;
        let tag_rows = tag_stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;
        for row in tag_rows {
            let (tag_id, name, normalized_name, created_at_utc, updated_at_utc) = row?;
            let _ = decode_non_negative_u64("tags.tag_id", tag_id)?;
            if name.trim().is_empty() || normalized_name != name.trim().to_lowercase() {
                return Err(StorageError::CorruptData {
                    context: "tags",
                    detail: format!("invalid tag row {tag_id}"),
                });
            }
            validate_rfc3339_utc("tags.created_at_utc", &created_at_utc)?;
            validate_rfc3339_utc("tags.updated_at_utc", &updated_at_utc)?;
        }

        let mut trade_tag_stmt = conn.prepare("SELECT attached_at_utc FROM trade_tags;")?;
        let trade_tag_rows = trade_tag_stmt.query_map([], |row| row.get::<_, String>(0))?;
        for row in trade_tag_rows {
            let attached_at_utc = row?;
            validate_rfc3339_utc("trade_tags.attached_at_utc", &attached_at_utc)?;
        }

        let mut note_stmt = conn.prepare(
            "SELECT account_id, contract, opening_fill_id, body, created_at_utc, updated_at_utc
             FROM trade_notes;",
        )?;
        let note_rows = note_stmt.query_map([], read_trade_note_row)?;
        for row in note_rows {
            let note = row?;
            validate_trade_note_body("trade_notes.body", &note.body)?;
            validate_rfc3339_utc("trade_notes.created_at_utc", &note.created_at_utc)?;
            validate_rfc3339_utc("trade_notes.updated_at_utc", &note.updated_at_utc)?;
        }
    }

    Ok(())
}

/// Validates and inspects a candidate SQLite backup file strictly in read-only
/// immutable mode (`file:...?mode=ro&immutable=1`), guaranteeing zero writes
/// and zero `-wal`/`-shm` sidecars on foreign or rejected databases.
pub(crate) fn validate_and_inspect_backup_file_readonly(
    path: &Path,
    source_label: &str,
    options: &BackupRestoreOptions,
) -> Result<BackupInspection, StorageError> {
    let max_bytes = resolve_backup_size_limit(options.max_file_bytes)?;
    validate_and_inspect_backup_file_readonly_with_policy(
        path,
        source_label,
        options,
        BackupSizePolicy::EnforceLimit(max_bytes),
    )
}

pub(crate) fn validate_and_inspect_backup_file_readonly_with_policy(
    path: &Path,
    source_label: &str,
    options: &BackupRestoreOptions,
    size_policy: BackupSizePolicy,
) -> Result<BackupInspection, StorageError> {
    let (size_bytes, sha256) = stream_file_sha256_and_validate_header(path, size_policy)?;

    if let Some(expected) = options.expected_sha256.as_deref() {
        let trimmed = expected.trim();
        if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(StorageError::Validation {
                field: "expected_sha256",
                detail: "expected_sha256 must be a 64-character hex SHA-256 digest".to_string(),
            });
        }
        if !sha256.eq_ignore_ascii_case(trimmed) {
            return Err(StorageError::InvalidBackupFile {
                reason: format!(
                    "backup SHA-256 changed since inspection (expected {}, found {sha256})",
                    trimmed.to_ascii_lowercase()
                ),
            });
        }
    }

    let uri = build_readonly_immutable_uri(path)?;
    let conn = Connection::open_with_flags(
        &uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|err| StorageError::InvalidBackupFile {
        reason: format!("unable to open SQLite database: {err}"),
    })?;

    // Phase 7 identification gate (PRAGMA application_id, PRAGMA user_version,
    // and schema_migrations SHA-256 checksums).
    let probe = inspect_database_state(&conn, BUILTIN_MIGRATIONS, CURRENT_SCHEMA_VERSION, false)?;
    let detected_version = probe.detected_version;

    // Integrity and foreign-key verification.
    check_sqlite_integrity_and_fks(&conn)?;

    // Full migration-derived schema verification and exact-TEXT data validation.
    verify_backup_schema_structure(&conn, detected_version)?;
    verify_backup_data_integrity(&conn, detected_version)?;

    let fingerprint = compute_database_state_fingerprint_conn(&conn, detected_version)?;
    let counts = read_table_counts(&conn, detected_version)?;

    Ok(BackupInspection {
        source_label: source_label.to_string(),
        schema_version: detected_version,
        current_schema_version: CURRENT_SCHEMA_VERSION,
        will_upgrade_schema: detected_version < CURRENT_SCHEMA_VERSION,
        size_bytes,
        sha256,
        database_state_fingerprint: fingerprint,
        account_count: counts.account_count,
        instrument_count: counts.instrument_count,
        fill_count: counts.fill_count,
        trade_count: counts.trade_count,
        open_position_count: counts.open_position_count,
        tag_count: counts.tag_count,
        note_count: counts.note_count,
        import_batch_count: counts.import_batch_count,
    })
}

/// Validates and inspects candidate backup bytes by staging them into a
/// private transient directory (cleaned up automatically on drop).
pub(crate) fn validate_and_inspect_backup_bytes(
    staging_parent: &Path,
    source_label: &str,
    bytes: &[u8],
    options: &BackupRestoreOptions,
) -> Result<BackupInspection, StorageError> {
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

    let staging = TempStagingDir::new_in(staging_parent)?;
    let staged_path = staging.path().join("candidate.sqlite3");
    {
        let mut f = File::create(&staged_path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }

    validate_and_inspect_backup_file_readonly(&staged_path, source_label, options)
}

/// Publishes `staged_path` into `dest_path` strictly WITHOUT deleting or
/// overwriting any existing file or symlink at `dest_path`.
fn publish_file_no_overwrite(staged_path: &Path, dest_path: &Path) -> Result<(), StorageError> {
    match fs::hard_link(staged_path, dest_path) {
        Ok(()) => {
            let _ = fs::remove_file(staged_path);
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(StorageError::BackupDestinationExists {
                path: dest_path.display().to_string(),
            })
        }
        Err(_) => {
            // Fallback for filesystems that do not support hard links (e.g. FAT32/exFAT):
            // `create_new(true)` uses atomic `O_CREAT | O_EXCL` / `CREATE_NEW` so an
            // existing destination file is never overwritten or deleted.
            let mut dest_file = match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dest_path)
            {
                Ok(file) => file,
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    return Err(StorageError::BackupDestinationExists {
                        path: dest_path.display().to_string(),
                    });
                }
                Err(err) => return Err(StorageError::Io(err)),
            };

            let copy_res: Result<(), std::io::Error> = (|| {
                let mut src_file = File::open(staged_path)?;
                std::io::copy(&mut src_file, &mut dest_file)?;
                dest_file.sync_all()?;
                Ok(())
            })();

            if let Err(err) = copy_res {
                drop(dest_file);
                let _ = fs::remove_file(dest_path);
                return Err(StorageError::Io(err));
            }
            let _ = fs::remove_file(staged_path);
            Ok(())
        }
    }
}

/// Creates a WAL-compatible standalone SQLite backup of `src_conn` at
/// `dest_path`, preserving `PRAGMA application_id` and `PRAGMA user_version`
/// (schema version), switching the copy cleanly to standalone `DELETE` journal
/// mode, compacting freelist pages, and verifying integrity before publishing.
///
/// Never deletes or overwrites an existing file or symlink at `dest_path`.
pub(crate) fn create_wal_safe_backup_to_path(
    src_conn: &Connection,
    expected_schema_version: u32,
    migrations: &[Migration],
    dest_path: &Path,
    reason: BackupReason,
    max_backup_bytes: Option<u64>,
) -> Result<BackupRecord, StorageError> {
    if dest_path.as_os_str().is_empty() {
        return Err(StorageError::Validation {
            field: "dest_path",
            detail: "backup destination path must not be empty".to_string(),
        });
    }
    match fs::symlink_metadata(dest_path) {
        Ok(meta) => {
            if meta.is_dir() {
                return Err(StorageError::Validation {
                    field: "dest_path",
                    detail: "backup destination path points to a directory".to_string(),
                });
            }
            return Err(StorageError::BackupDestinationExists {
                path: dest_path.display().to_string(),
            });
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(StorageError::Io(err)),
    }

    let parent = dest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let created_at_utc = current_utc_timestamp_string();
    let staging = TempStagingDir::new_in(parent)?;
    let staged_path = staging.path().join("backup.sqlite3");

    let (fingerprint, counts) = {
        let mut dst_conn = Connection::open_with_flags(
            &staged_path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        dst_conn.execute_batch("PRAGMA busy_timeout = 5000;")?;

        // Online backup reads all committed pages including uncheckpointed WAL frames.
        run_online_backup(src_conn, &mut dst_conn)?;

        // Convert the backup copy into a self-contained single-file SQLite DB
        // (no -wal/-shm sidecars required) and purge freelist pages.
        let mode: String =
            dst_conn.query_row("PRAGMA journal_mode = DELETE;", [], |row| row.get(0))?;
        if !mode.eq_ignore_ascii_case("delete") {
            return Err(StorageError::PragmaVerificationFailed {
                pragma: "journal_mode",
                expected: "delete".to_string(),
                actual: mode,
            });
        }
        dst_conn.execute_batch("VACUUM; PRAGMA foreign_keys = ON; PRAGMA synchronous = FULL;")?;

        // Verify schema version, application_id, migration checksums, integrity, and FKs.
        let max_supported = migrations
            .last()
            .map(|m| m.version)
            .unwrap_or(expected_schema_version);
        let probe = inspect_database_state(&dst_conn, migrations, max_supported, false)?;
        if probe.detected_version != expected_schema_version {
            return Err(StorageError::CorruptMigrationState {
                detail: format!(
                    "backup schema version {} did not match source schema version {}",
                    probe.detected_version, expected_schema_version
                ),
            });
        }
        let app_id: i32 = dst_conn.query_row("PRAGMA application_id;", [], |row| row.get(0))?;
        if app_id != FILLJOURNAL_APPLICATION_ID {
            return Err(StorageError::UnrecognizedDatabase {
                reason: format!("backup application_id 0x{app_id:08X} does not match FillJournal"),
            });
        }
        check_sqlite_integrity_and_fks(&dst_conn)?;

        let fingerprint =
            compute_database_state_fingerprint_conn(&dst_conn, expected_schema_version)?;
        let counts = read_table_counts(&dst_conn, expected_schema_version)?;
        (fingerprint, counts)
    };

    // Ensure no SQLite sidecar files were left next to the staged standalone backup.
    for suffix in ["-wal", "-shm", "-journal"] {
        let sc = sidecar_path(&staged_path, suffix);
        if sc.exists() {
            let _ = fs::remove_file(&sc);
        }
    }

    let (size_bytes, sha256) = stream_file_sha256_unbounded(&staged_path)?;
    if let Some(limit) = max_backup_bytes {
        if size_bytes > limit {
            return Err(StorageError::BackupFileTooLarge {
                actual_bytes: size_bytes,
                max_bytes: limit,
            });
        }
    }

    // Publish without deleting or overwriting any existing file at `dest_path`.
    publish_file_no_overwrite(&staged_path, dest_path)?;

    let backup_id = dest_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("backup.sqlite3")
        .to_string();

    Ok(BackupRecord {
        backup_id,
        reason,
        schema_version: expected_schema_version,
        created_at_utc,
        size_bytes,
        sha256,
        database_state_fingerprint: fingerprint,
        account_count: counts.account_count,
        instrument_count: counts.instrument_count,
        fill_count: counts.fill_count,
        trade_count: counts.trade_count,
        open_position_count: counts.open_position_count,
        tag_count: counts.tag_count,
        note_count: counts.note_count,
    })
}

/// Creates a uniquely named WAL-compatible SQLite backup inside the
/// backend-managed `backups_dir`, embedding the schema version and reason in
/// the filename without imposing the external import size ceiling so existing
/// large journals can always open, upgrade, and create safety backups.
pub(crate) fn create_managed_backup_in_dir(
    src_conn: &Connection,
    expected_schema_version: u32,
    migrations: &[Migration],
    backups_dir: &Path,
    reason: BackupReason,
) -> Result<BackupRecord, StorageError> {
    fs::create_dir_all(backups_dir)?;
    let now_utc = current_utc_timestamp_string();
    let ts_compact = compact_utc_timestamp(&now_utc);
    let prefix = build_managed_backup_prefix(&reason, expected_schema_version, &ts_compact);

    for seq in 1_u32..=9999 {
        let candidate_name = format!("{prefix}-{seq:04}.sqlite3");
        validate_managed_backup_id(&candidate_name)?;
        let dest_path = backups_dir.join(&candidate_name);
        if dest_path.exists() {
            continue;
        }
        match create_wal_safe_backup_to_path(
            src_conn,
            expected_schema_version,
            migrations,
            &dest_path,
            reason.clone(),
            None,
        ) {
            Ok(mut record) => {
                record.created_at_utc = now_utc;
                return Ok(record);
            }
            Err(StorageError::BackupDestinationExists { .. }) => continue,
            Err(err) => return Err(err),
        }
    }

    Err(StorageError::Io(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "exhausted managed backup filename sequence slots",
    )))
}

/// Lists valid managed SQLite backups in `backups_dir` strictly in read-only
/// immutable mode without imposing the external import size ceiling, ordered
/// newest-first (`created_at_utc DESC, backup_id DESC`).
pub(crate) fn list_managed_backups_in_dir(
    backups_dir: &Path,
) -> Result<Vec<BackupRecord>, StorageError> {
    let entries = match fs::read_dir(backups_dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(StorageError::Io(err)),
    };

    let mut records = Vec::new();
    for entry in entries {
        let entry = entry?;
        let file_name_os = entry.file_name();
        let Some(file_name) = file_name_os.to_str() else {
            continue;
        };
        if validate_managed_backup_id(file_name).is_err() {
            continue;
        }
        let path = entry.path();
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }

        let inspect_opts = BackupRestoreOptions::default();
        let Ok(inspection) = validate_and_inspect_backup_file_readonly_with_policy(
            &path,
            file_name,
            &inspect_opts,
            BackupSizePolicy::UnboundedManaged,
        ) else {
            continue;
        };

        let (reason, parsed_ts) = parse_backup_filename_metadata(file_name);
        let created_at_utc = parsed_ts.unwrap_or_else(|| {
            meta.modified()
                .ok()
                .and_then(|mtime| mtime.duration_since(UNIX_EPOCH).ok())
                .and_then(|d| i128::try_from(d.as_nanos()).ok())
                .and_then(|nanos| UtcTimestamp::from_unix_nanos(nanos).ok())
                .map(|ts| ts.to_string())
                .unwrap_or_else(|| "1970-01-01T00:00:00Z".to_string())
        });

        records.push(BackupRecord {
            backup_id: file_name.to_string(),
            reason,
            schema_version: inspection.schema_version,
            created_at_utc,
            size_bytes: inspection.size_bytes,
            sha256: inspection.sha256,
            database_state_fingerprint: inspection.database_state_fingerprint,
            account_count: inspection.account_count,
            instrument_count: inspection.instrument_count,
            fill_count: inspection.fill_count,
            trade_count: inspection.trade_count,
            open_position_count: inspection.open_position_count,
            tag_count: inspection.tag_count,
            note_count: inspection.note_count,
        });
    }

    records.sort_by(|a, b| {
        b.created_at_utc
            .cmp(&a.created_at_utc)
            .then_with(|| b.backup_id.cmp(&a.backup_id))
    });
    Ok(records)
}

/// Reads the raw bytes of a validated managed backup. When `max_file_bytes` is
/// `None`, any valid managed backup created by the app can be read regardless
/// of the external import file size limit.
pub(crate) fn read_managed_backup_artifact(
    backups_dir: &Path,
    backup_id: &str,
    max_file_bytes: Option<u64>,
) -> Result<BackupExportArtifact, StorageError> {
    let size_policy = managed_backup_size_policy(max_file_bytes)?;
    let path = resolve_managed_backup_path(backups_dir, backup_id)?;

    let inspection = validate_and_inspect_backup_file_readonly_with_policy(
        &path,
        backup_id,
        &BackupRestoreOptions::default(),
        size_policy,
    )?;

    let mut file = File::open(&path)?;
    let mut bytes = Vec::with_capacity(usize::try_from(inspection.size_bytes).unwrap_or(0));
    match size_policy {
        BackupSizePolicy::EnforceLimit(max_bytes) => {
            let read_n = file
                .take(max_bytes.saturating_add(1))
                .read_to_end(&mut bytes)?;
            let actual_bytes = u64::try_from(read_n).unwrap_or(u64::MAX);
            if actual_bytes > max_bytes {
                return Err(StorageError::BackupFileTooLarge {
                    actual_bytes,
                    max_bytes,
                });
            }
        }
        BackupSizePolicy::UnboundedManaged => {
            file.read_to_end(&mut bytes)?;
        }
    }

    let (reason, parsed_ts) = parse_backup_filename_metadata(backup_id);
    let created_at_utc = parsed_ts.unwrap_or_else(current_utc_timestamp_string);

    Ok(BackupExportArtifact {
        backup: BackupRecord {
            backup_id: backup_id.to_string(),
            reason,
            schema_version: inspection.schema_version,
            created_at_utc,
            size_bytes: inspection.size_bytes,
            sha256: inspection.sha256,
            database_state_fingerprint: inspection.database_state_fingerprint,
            account_count: inspection.account_count,
            instrument_count: inspection.instrument_count,
            fill_count: inspection.fill_count,
            trade_count: inspection.trade_count,
            open_position_count: inspection.open_position_count,
            tag_count: inspection.tag_count,
            note_count: inspection.note_count,
        },
        bytes,
    })
}

fn rollback_live_connection_from_open_conn(
    live_conn: &mut Connection,
    previous_schema_version: u32,
    rollback_src: &Connection,
    expected_previous_fingerprint: &str,
) -> Result<(), StorageError> {
    if !live_conn.is_autocommit() {
        let _ = live_conn.execute_batch("ROLLBACK;");
    }
    let _ = live_conn.execute_batch("PRAGMA query_only = OFF;");
    run_online_backup(rollback_src, live_conn)?;

    let _ = configure_and_verify_pragmas(live_conn, true)?;
    let _ = live_conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
    check_sqlite_integrity_and_fks(live_conn)?;
    let restored_fp = compute_database_state_fingerprint_conn(live_conn, previous_schema_version)?;
    if restored_fp != expected_previous_fingerprint {
        return Err(StorageError::IntegrityCheckFailed {
            detail: format!(
                "automatic rollback fingerprint mismatch (expected {expected_previous_fingerprint}, got {restored_fp})"
            ),
        });
    }
    Ok(())
}

/// Validates a backup file, finishes all staging/upgrade/page-size normalization
/// and full validation on a writable staged copy BEFORE taking a pre-restore
/// backup or modifying `live_conn`, holds an already-open rollback snapshot
/// independent of `backups_dir`, and automatically rolls back `live_conn` if
/// any step during or after replacement fails.
#[allow(clippy::too_many_arguments)]
pub(crate) fn restore_validated_file_into_live_connection(
    live_conn: &mut Connection,
    live_schema_version: u32,
    db_parent: &Path,
    backups_dir: &Path,
    candidate_path: &Path,
    source_label: &str,
    options: &BackupRestoreOptions,
    size_policy: BackupSizePolicy,
) -> Result<(RestoreBackupResult, u32), StorageError> {
    restore_validated_file_into_live_connection_with_hook(
        live_conn,
        live_schema_version,
        db_parent,
        backups_dir,
        candidate_path,
        source_label,
        options,
        size_policy,
        |_| Ok(()),
    )
}

#[allow(clippy::too_many_arguments)]
fn restore_validated_file_into_live_connection_with_hook<F>(
    live_conn: &mut Connection,
    live_schema_version: u32,
    db_parent: &Path,
    backups_dir: &Path,
    candidate_path: &Path,
    source_label: &str,
    options: &BackupRestoreOptions,
    size_policy: BackupSizePolicy,
    post_replace_hook: F,
) -> Result<(RestoreBackupResult, u32), StorageError>
where
    F: FnOnce(&mut Connection) -> Result<(), StorageError>,
{
    // Step 1: Strictly read-only validation of the candidate file BEFORE
    // creating any staging files, pre-restore backups, or modifying live DB.
    let inspection = validate_and_inspect_backup_file_readonly_with_policy(
        candidate_path,
        source_label,
        options,
        size_policy,
    )?;

    // Step 2: Copy the validated backup into a brand-new writable file inside
    // a private transient staging dir so read-only source backups migrate
    // cleanly without ever modifying the caller's original file, and finish ALL
    // upgrades, page-size normalization, and complete validation on the staged
    // copy BEFORE touching the live database.
    let staging = TempStagingDir::new_in(db_parent)?;
    let staged_path = staging.path().join("restore_staged.sqlite3");
    copy_to_writable_file(candidate_path, &staged_path)?;

    let live_page_size: i64 = live_conn.query_row("PRAGMA page_size;", [], |row| row.get(0))?;

    let (staged_conn, active_schema_version, upgraded_during_restore, expected_fingerprint) = {
        let mut staged = Connection::open_with_flags(
            &staged_path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        configure_and_verify_pragmas(&staged, false)?;

        let mut active_version = inspection.schema_version;
        let mut upgraded = false;
        if active_version < CURRENT_SCHEMA_VERSION {
            active_version = apply_pending_migrations(&mut staged, BUILTIN_MIGRATIONS, false)?;
            upgraded = true;
        }

        // Ignore derived tables stored in the backup (`trades`, `trade_legs`,
        // `positions`) and rebuild them strictly from the backup's source data
        // (`accounts`, `instruments`, `fills`, `trade_risks`) using the current
        // `filljournal-calc` engine while preserving source tables (`tags`,
        // `trade_tags`, `trade_notes`, `import_mappings`, `import_batches`,
        // `import_batch_accounts`, and `trade_risks`).
        {
            let tx = staged.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute("DELETE FROM positions;", [])?;
            tx.execute("DELETE FROM trade_legs;", [])?;
            tx.execute("DELETE FROM trades;", [])?;
            let _ = recalculate_all_in_tx(&tx, active_version)?;
            tx.commit()?;
        }

        // Normalize journal mode & page size on the private staged copy so
        // SQLite Online Backup API succeeds into the live WAL destination even
        // if the backup originated from a different page size.
        let staged_page_size: i64 = staged.query_row("PRAGMA page_size;", [], |row| row.get(0))?;
        if staged_page_size != live_page_size {
            staged.execute_batch(&format!(
                "PRAGMA journal_mode = DELETE; PRAGMA page_size = {live_page_size}; VACUUM;"
            ))?;
        } else {
            let _ = staged.execute_batch("PRAGMA journal_mode = DELETE;");
        }

        // Final complete validation of the exact staged database that will be
        // copied into `live_conn` (integrity, FKs, migration state, full schema
        // equivalence, exact-TEXT and timestamp integrity, counts, and fingerprint).
        let probe =
            inspect_database_state(&staged, BUILTIN_MIGRATIONS, CURRENT_SCHEMA_VERSION, false)?;
        if probe.detected_version != active_version {
            return Err(StorageError::CorruptMigrationState {
                detail: format!(
                    "staged backup schema version {} did not match expected v{active_version}",
                    probe.detected_version
                ),
            });
        }
        check_sqlite_integrity_and_fks(&staged)?;
        verify_backup_schema_structure(&staged, active_version)?;
        verify_backup_data_integrity(&staged, active_version)?;
        let _ = read_table_counts(&staged, active_version)?;
        let expected_fingerprint =
            compute_database_state_fingerprint_conn(&staged, active_version)?;

        (staged, active_version, upgraded, expected_fingerprint)
    };

    // Step 3a: Take an automatic WAL-compatible backup of the CURRENT live
    // database into `backups_dir` BEFORE replacing it. If this fails, abort
    // cleanly without touching the live database.
    let pre_restore_backup = create_managed_backup_in_dir(
        live_conn,
        live_schema_version,
        BUILTIN_MIGRATIONS,
        backups_dir,
        BackupReason::PreRestore,
    )?;
    let pre_restore_backup_path = backups_dir.join(&pre_restore_backup.backup_id);

    // Step 3b: Copy the verified pre-restore snapshot into our private staging
    // directory (outside `backups_dir`) and hold an already-open read-only
    // immutable SQLite connection BEFORE replacing `live_conn`. This guarantees
    // rollback succeeds even if `backups_dir` becomes missing, unreadable, or
    // non-writable immediately before or during post-replacement verification.
    let rollback_path = staging.path().join("rollback_original.sqlite3");
    copy_to_writable_file(&pre_restore_backup_path, &rollback_path)?;
    let rollback_uri = build_readonly_immutable_uri(&rollback_path)?;
    let rollback_conn = Connection::open_with_flags(
        &rollback_uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let rollback_page_size: i64 =
        rollback_conn.query_row("PRAGMA page_size;", [], |row| row.get(0))?;
    if rollback_page_size != live_page_size {
        return Err(StorageError::IntegrityCheckFailed {
            detail: format!(
                "rollback snapshot page size ({rollback_page_size}) does not match live database page size ({live_page_size})"
            ),
        });
    }

    // Step 4 & 5: Replace the live connection and verify the live result.
    // If ANY step during or after replacement fails, automatically roll back
    // `live_conn` directly from the already-open `rollback_conn` before
    // returning the error so the original journal remains intact and usable.
    let apply_result: Result<RestoreBackupResult, StorageError> = (|| {
        run_online_backup(&staged_conn, live_conn)?;

        let journal_mode = configure_and_verify_pragmas(live_conn, true)?;
        let _ = live_conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        check_sqlite_integrity_and_fks(live_conn)?;
        verify_backup_schema_structure(live_conn, active_schema_version)?;

        let fk_raw: i64 = live_conn.query_row("PRAGMA foreign_keys;", [], |row| row.get(0))?;
        let counts = read_table_counts(live_conn, active_schema_version)?;
        let database_state_fingerprint =
            compute_database_state_fingerprint_conn(live_conn, active_schema_version)?;
        if database_state_fingerprint != expected_fingerprint {
            return Err(StorageError::IntegrityCheckFailed {
                detail: format!(
                    "restored database fingerprint ({database_state_fingerprint}) did not match verified staged backup ({expected_fingerprint})"
                ),
            });
        }

        post_replace_hook(live_conn)?;

        let journal_info = JournalInfo {
            schema_version: active_schema_version,
            journal_mode,
            foreign_keys_enabled: fk_raw == 1,
            account_count: counts.account_count,
            instrument_count: counts.instrument_count,
            fill_count: counts.fill_count,
            trade_count: counts.trade_count,
            open_position_count: counts.open_position_count,
        };

        Ok(RestoreBackupResult {
            restored_from_schema_version: inspection.schema_version,
            active_schema_version,
            upgraded_during_restore,
            restored_backup_sha256: inspection.sha256,
            pre_restore_backup: pre_restore_backup.clone(),
            journal_info,
            database_state_fingerprint,
        })
    })();

    drop(staged_conn);

    match apply_result {
        Ok(result) => {
            drop(rollback_conn);
            drop(staging);
            Ok((result, active_schema_version))
        }
        Err(primary_err) => {
            let rollback_outcome = rollback_live_connection_from_open_conn(
                live_conn,
                live_schema_version,
                &rollback_conn,
                &pre_restore_backup.database_state_fingerprint,
            );
            drop(rollback_conn);
            drop(staging);
            if let Err(rollback_err) = rollback_outcome {
                return Err(StorageError::CorruptMigrationState {
                    detail: format!(
                        "restore failed ({primary_err}) and automatic rollback from private pre-restore snapshot also failed ({rollback_err})"
                    ),
                });
            }
            Err(primary_err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AccountKind, AssetClass, CreateAccountInput, CreateInstrumentInput, CreateTagInput,
        JournalStore, NewFillInput, SetTradeNoteInput, TradeIdentity, TradeTagMutationInput,
    };
    use filljournal_calc::Side;
    use tempfile::TempDir;

    #[test]
    fn reference_schema_matches_fresh_upgraded_and_vacuumed_databases_for_all_versions() {
        for version in 1..=CURRENT_SCHEMA_VERSION {
            let dir = TempDir::new().expect("temp dir");
            let db_path = dir.path().join(format!("v{version}.sqlite3"));
            let store = JournalStore::open_with_migrations(
                &db_path,
                &BUILTIN_MIGRATIONS[..version as usize],
            )
            .expect("open version db");
            let backup_path = dir.path().join(format!("v{version}_backup.sqlite3"));
            let rec = store
                .create_backup_to_path(&backup_path)
                .expect("backup version db");
            assert_eq!(rec.schema_version, version);
            drop(store);

            let inspection = validate_and_inspect_backup_file_readonly(
                &backup_path,
                "backup.sqlite3",
                &BackupRestoreOptions::default(),
            )
            .expect("backup schema must match reference schema exactly");
            assert_eq!(inspection.schema_version, version);
        }

        // Also verify step-by-step upgrade v1 -> v2 -> v3 -> v4 matches reference v4 exactly.
        let step_dir = TempDir::new().expect("step dir");
        let step_db = step_dir.path().join("stepwise.sqlite3");
        for version in 1..=CURRENT_SCHEMA_VERSION {
            let _store = JournalStore::open_with_migrations(
                &step_db,
                &BUILTIN_MIGRATIONS[..version as usize],
            )
            .expect("step open");
        }
        let store = JournalStore::open(&step_db).expect("reopen v4");
        let step_backup = step_dir.path().join("stepwise_backup.sqlite3");
        store
            .create_backup_to_path(&step_backup)
            .expect("backup stepwise db");
        let inspection = validate_and_inspect_backup_file_readonly(
            &step_backup,
            "stepwise_backup.sqlite3",
            &BackupRestoreOptions::default(),
        )
        .expect("stepwise upgraded DB must match canonical v4 schema");
        assert_eq!(inspection.schema_version, CURRENT_SCHEMA_VERSION);
    }

    #[test]
    fn post_replacement_failure_automatically_rolls_back_live_database_from_pre_restore_backup() {
        let dir_a = TempDir::new().expect("dir A");
        let db_a = dir_a.path().join("filljournal.sqlite3");
        let mut store_a = JournalStore::open(&db_a).expect("open A");
        store_a
            .create_account(&CreateAccountInput {
                account_id: "ORIG-A".to_string(),
                display_name: "Original Alpha".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            })
            .expect("create ORIG-A");
        store_a
            .create_instrument(&CreateInstrumentInput {
                symbol: "SYN-IDX".to_string(),
                root_symbol: Some("SYN-IDX".to_string()),
                name: "Synthetic Index".to_string(),
                asset_class: AssetClass::Future,
                currency: "USD".to_string(),
                multiplier: "5".to_string(),
                tick_size: Some("0.25".to_string()),
            })
            .expect("create SYN-IDX");
        store_a
            .insert_fills(&[
                NewFillInput {
                    fill_id: "A-1".to_string(),
                    order_id: None,
                    sequence: Some(1),
                    timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                    account_id: "ORIG-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Buy,
                    quantity: "1".to_string(),
                    price: "4200".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
                NewFillInput {
                    fill_id: "A-2".to_string(),
                    order_id: None,
                    sequence: Some(2),
                    timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                    account_id: "ORIG-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Sell,
                    quantity: "1".to_string(),
                    price: "4205".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
            ])
            .expect("insert A fills");
        let calc_a = store_a.recalculate_all().expect("recalc A");
        let identity_a = TradeIdentity::from_trade(&calc_a.trades[0]).expect("identity A");
        let tag_a = store_a
            .create_tag(&CreateTagInput {
                name: "KeepOriginal".to_string(),
            })
            .expect("create tag A");
        store_a
            .attach_trade_tag(&TradeTagMutationInput {
                expected_identity: identity_a.clone(),
                tag_id: tag_a.tag_id,
            })
            .expect("attach tag A");
        store_a
            .set_trade_note(&SetTradeNoteInput {
                expected_identity: identity_a.clone(),
                body: "Original note must survive post-replace rollback.".to_string(),
            })
            .expect("set note A");
        let fp_a = store_a.database_state_fingerprint().expect("fp A");
        drop(store_a);

        // Create a valid distinct backup B.
        let dir_b = TempDir::new().expect("dir B");
        let backup_b_path = dir_b.path().join("backup-b.sqlite3");
        {
            let mut store_b =
                JournalStore::open(dir_b.path().join("filljournal.sqlite3")).expect("open B");
            store_b
                .create_account(&CreateAccountInput {
                    account_id: "REPLACE-B".to_string(),
                    display_name: "Replacement Bravo".to_string(),
                    account_kind: AccountKind::Paper,
                    base_currency: "EUR".to_string(),
                    broker: None,
                    notes: None,
                })
                .expect("create REPLACE-B");
            store_b
                .create_backup_to_path(&backup_b_path)
                .expect("backup B");
        }

        // Open raw live connection to A and inject a failure AFTER `run_online_backup`
        // has already overwritten A's pages with B!
        let mut live_conn = Connection::open_with_flags(&db_a, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .expect("open live A");
        configure_and_verify_pragmas(&live_conn, true).expect("configure live A");
        let backups_dir_a = resolve_backups_dir(&db_a);

        let err = restore_validated_file_into_live_connection_with_hook(
            &mut live_conn,
            CURRENT_SCHEMA_VERSION,
            dir_a.path(),
            &backups_dir_a,
            &backup_b_path,
            "backup-b.sqlite3",
            &BackupRestoreOptions::default(),
            BackupSizePolicy::EnforceLimit(DEFAULT_MAX_BACKUP_BYTES),
            |conn| {
                // Confirm B really was committed to `live_conn` before our injected fault fires.
                let acc_id: String =
                    conn.query_row("SELECT account_id FROM accounts;", [], |row| row.get(0))?;
                assert_eq!(acc_id, "REPLACE-B");
                Err(StorageError::IntegrityCheckFailed {
                    detail: "simulated post-replacement verification failure".to_string(),
                })
            },
        )
        .expect_err("injected post-replace failure must return Err");
        assert_eq!(err.code(), "INTEGRITY_CHECK_FAILED");
        drop(live_conn);

        // Reopen A and verify automatic rollback restored A verbatim and left it usable!
        let mut reopened_a = JournalStore::open(&db_a).expect("reopen rolled-back A");
        assert_eq!(
            reopened_a
                .database_state_fingerprint()
                .expect("reopened fp"),
            fp_a
        );
        let accounts = reopened_a.list_accounts(true).expect("accounts");
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].account_id, "ORIG-A");
        let ann = reopened_a
            .get_trade_annotations(&identity_a)
            .expect("annotations")
            .expect("annotations present");
        assert_eq!(ann.tags.len(), 1);
        assert_eq!(ann.tags[0].name, "KeepOriginal");
        assert_eq!(
            ann.note.expect("note").body,
            "Original note must survive post-replace rollback."
        );
        // Confirm database remains writable and usable after rollback.
        let extra_tag = reopened_a
            .create_tag(&CreateTagInput {
                name: "UsableAfterRollback".to_string(),
            })
            .expect("create tag after rollback");
        assert_eq!(extra_tag.name, "UsableAfterRollback");
        reopened_a.integrity_check().expect("integrity check ok");
    }

    #[test]
    fn post_replacement_failure_rolls_back_original_journal_even_when_backups_dir_is_unavailable() {
        let dir_a = TempDir::new().expect("dir A");
        let db_a = dir_a.path().join("filljournal.sqlite3");
        let mut store_a = JournalStore::open(&db_a).expect("open A");
        store_a
            .create_account(&CreateAccountInput {
                account_id: "ORIG-ATOMIC".to_string(),
                display_name: "Original Atomic".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            })
            .expect("create ORIG-ATOMIC");
        store_a
            .create_instrument(&CreateInstrumentInput {
                symbol: "SYN-IDX".to_string(),
                root_symbol: Some("SYN-IDX".to_string()),
                name: "Synthetic Index".to_string(),
                asset_class: AssetClass::Future,
                currency: "USD".to_string(),
                multiplier: "5".to_string(),
                tick_size: Some("0.25".to_string()),
            })
            .expect("create SYN-IDX");
        store_a
            .insert_fills(&[
                NewFillInput {
                    fill_id: "AT-1".to_string(),
                    order_id: None,
                    sequence: Some(1),
                    timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                    account_id: "ORIG-ATOMIC".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Buy,
                    quantity: "1".to_string(),
                    price: "4200".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
                NewFillInput {
                    fill_id: "AT-2".to_string(),
                    order_id: None,
                    sequence: Some(2),
                    timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                    account_id: "ORIG-ATOMIC".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Sell,
                    quantity: "1".to_string(),
                    price: "4205".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
            ])
            .expect("insert atomic fills");
        let calc_a = store_a.recalculate_all().expect("recalc A");
        let identity_a = TradeIdentity::from_trade(&calc_a.trades[0]).expect("identity A");
        let tag_a = store_a
            .create_tag(&CreateTagInput {
                name: "MustSurviveNoBackupsDir".to_string(),
            })
            .expect("create tag A");
        store_a
            .attach_trade_tag(&TradeTagMutationInput {
                expected_identity: identity_a.clone(),
                tag_id: tag_a.tag_id,
            })
            .expect("attach tag A");
        store_a
            .set_trade_note(&SetTradeNoteInput {
                expected_identity: identity_a.clone(),
                body: "Original journal must stay active even if backups dir disappears."
                    .to_string(),
            })
            .expect("set note A");
        let fp_a = store_a.database_state_fingerprint().expect("fp A");
        drop(store_a);

        // Create a valid distinct replacement backup B.
        let dir_b = TempDir::new().expect("dir B");
        let backup_b_path = dir_b.path().join("replacement-b.sqlite3");
        {
            let mut store_b =
                JournalStore::open(dir_b.path().join("filljournal.sqlite3")).expect("open B");
            store_b
                .create_account(&CreateAccountInput {
                    account_id: "REPLACEMENT-ONLY".to_string(),
                    display_name: "Replacement Only".to_string(),
                    account_kind: AccountKind::Paper,
                    base_currency: "EUR".to_string(),
                    broker: None,
                    notes: None,
                })
                .expect("create REPLACEMENT-ONLY");
            store_b
                .create_backup_to_path(&backup_b_path)
                .expect("backup B");
        }

        let mut live_conn = Connection::open_with_flags(&db_a, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .expect("open live A");
        configure_and_verify_pragmas(&live_conn, true).expect("configure live A");
        let backups_dir_a = resolve_backups_dir(&db_a);

        let err = restore_validated_file_into_live_connection_with_hook(
            &mut live_conn,
            CURRENT_SCHEMA_VERSION,
            dir_a.path(),
            &backups_dir_a,
            &backup_b_path,
            "replacement-b.sqlite3",
            &BackupRestoreOptions::default(),
            BackupSizePolicy::EnforceLimit(DEFAULT_MAX_BACKUP_BYTES),
            |conn| {
                // Confirm replacement B is temporarily in `live_conn`.
                let acc_id: String =
                    conn.query_row("SELECT account_id FROM accounts;", [], |row| row.get(0))?;
                assert_eq!(acc_id, "REPLACEMENT-ONLY");

                // Make the entire managed backups directory completely unavailable
                // and non-writable right before verification fails!
                fs::remove_dir_all(&backups_dir_a)?;
                fs::write(&backups_dir_a, b"unavailable-backups-dir-blocker")?;

                Err(StorageError::IntegrityCheckFailed {
                    detail: "injected post-replacement verification failure with unavailable backups dir"
                        .to_string(),
                })
            },
        )
        .expect_err("injected failure must return Err");
        // Must return the primary error (NOT CorruptMigrationState from a failed rollback!).
        assert_eq!(err.code(), "INTEGRITY_CHECK_FAILED");
        drop(live_conn);

        // Remove blocker file so reopening/cleanup works cleanly, then verify live DB
        // still contains the original journal and NOT the replacement.
        let _ = fs::remove_file(&backups_dir_a);
        let mut reopened = JournalStore::open(&db_a).expect("reopen original journal");
        assert_eq!(
            reopened.database_state_fingerprint().expect("reopened fp"),
            fp_a
        );
        let accounts = reopened.list_accounts(true).expect("list accounts");
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].account_id, "ORIG-ATOMIC");
        let ann = reopened
            .get_trade_annotations(&identity_a)
            .expect("annotations")
            .expect("annotations present");
        assert_eq!(ann.tags.len(), 1);
        assert_eq!(ann.tags[0].name, "MustSurviveNoBackupsDir");
        assert_eq!(
            ann.note.expect("note").body,
            "Original journal must stay active even if backups dir disappears."
        );
        let follow_up_tag = reopened
            .create_tag(&CreateTagInput {
                name: "WritableAfterRollbackWithoutBackupsDir".to_string(),
            })
            .expect("original journal remains writable after rollback");
        assert_eq!(follow_up_tag.name, "WritableAfterRollbackWithoutBackupsDir");
        reopened.integrity_check().expect("integrity check ok");
    }
}
