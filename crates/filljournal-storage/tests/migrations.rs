use std::fs;
use std::path::Path;

use filljournal_calc::Side;
use filljournal_storage::{
    sha256_hex, AccountKind, AssetClass, CreateAccountInput, CreateInstrumentInput, JournalStore,
    Migration, NewFillInput, StorageError, TradeRiskInput, BUILTIN_MIGRATIONS,
    CURRENT_SCHEMA_VERSION, FILLJOURNAL_APPLICATION_ID,
};
use rusqlite::{Connection, OpenFlags};
use tempfile::TempDir;

fn temp_db_path(dir: &TempDir) -> std::path::PathBuf {
    dir.path().join("filljournal.sqlite3")
}

fn wal_sidecars_exist(db_path: &Path) -> bool {
    let wal = format!("{}-wal", db_path.display());
    let shm = format!("{}-shm", db_path.display());
    let journal = format!("{}-journal", db_path.display());
    Path::new(&wal).exists() || Path::new(&shm).exists() || Path::new(&journal).exists()
}

fn file_sha256(path: &Path) -> String {
    sha256_hex(&fs::read(path).expect("read file bytes for sha256"))
}

fn readonly_immutable_test_uri(path: &Path) -> String {
    use std::fmt::Write as _;
    let normalized = path.to_str().expect("utf8 test path").replace('\\', "/");
    let mut uri = String::from("file:///");
    for &byte in normalized.trim_start_matches('/').as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/' | b':') {
            uri.push(byte as char);
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri.push_str("?mode=ro&immutable=1");
    uri
}

fn seed_minimal_synthetic_journal(store: &mut JournalStore) {
    store
        .create_account(&CreateAccountInput {
            account_id: "DEMO-A".to_string(),
            display_name: "Demo Primary".to_string(),
            account_kind: AccountKind::Demo,
            base_currency: "USD".to_string(),
            broker: Some("Synthetic Broker".to_string()),
            notes: None,
        })
        .expect("create synthetic account");

    store
        .create_instrument(&CreateInstrumentInput {
            symbol: "SYN-IDX".to_string(),
            root_symbol: Some("SYN-IDX".to_string()),
            name: "Synthetic Index Micro".to_string(),
            asset_class: AssetClass::Future,
            currency: "USD".to_string(),
            multiplier: "5".to_string(),
            tick_size: Some("0.25".to_string()),
        })
        .expect("create synthetic instrument");

    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "FILL-0001".to_string(),
                order_id: Some("ORD-0001".to_string()),
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "2".to_string(),
                price: "4200.25".to_string(),
                commission: Some("1.30".to_string()),
                fee: Some("0.56".to_string()),
            },
            NewFillInput {
                fill_id: "FILL-0002".to_string(),
                order_id: Some("ORD-0002".to_string()),
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Sell,
                quantity: "2".to_string(),
                price: "4204.25".to_string(),
                commission: Some("1.30".to_string()),
                fee: Some("0.56".to_string()),
            },
        ])
        .expect("insert synthetic fills");

    let output = store
        .recalculate_all()
        .expect("recalculate synthetic fills");
    assert_eq!(output.trades.len(), 1);
}

#[test]
fn first_launch_creates_empty_journal_with_wal_and_foreign_keys() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir
        .path()
        .join("nested-app-data")
        .join("filljournal.sqlite3");
    assert!(!db_path.exists());

    let store = JournalStore::open(&db_path).expect("open empty database");
    assert!(db_path.exists());
    assert_eq!(store.schema_version(), CURRENT_SCHEMA_VERSION);

    let info = store.journal_info().expect("journal info");
    assert_eq!(info.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(info.journal_mode, "wal");
    assert!(info.foreign_keys_enabled);
    assert_eq!(info.account_count, 0);
    assert_eq!(info.instrument_count, 0);
    assert_eq!(info.fill_count, 0);
    assert_eq!(info.trade_count, 0);
    assert_eq!(info.open_position_count, 0);

    let applied = store.applied_migrations().expect("applied migrations");
    assert_eq!(applied.len(), 1);
    assert_eq!(applied[0].version, 1);
    assert_eq!(applied[0].name, BUILTIN_MIGRATIONS[0].name);
    assert_eq!(applied[0].checksum, BUILTIN_MIGRATIONS[0].checksum());
    assert_eq!(applied[0].checksum.len(), 64);

    store.integrity_check().expect("integrity check passes");
    drop(store);

    let raw = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open raw readonly");
    let user_version: i64 = raw
        .query_row("PRAGMA user_version;", [], |row| row.get(0))
        .expect("read user_version");
    let app_id: i32 = raw
        .query_row("PRAGMA application_id;", [], |row| row.get(0))
        .expect("read application_id");
    let journal_mode: String = raw
        .query_row("PRAGMA journal_mode;", [], |row| row.get(0))
        .expect("read journal_mode");
    assert_eq!(user_version, i64::from(CURRENT_SCHEMA_VERSION));
    assert_eq!(app_id, FILLJOURNAL_APPLICATION_ID);
    assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
}

#[test]
fn migrations_are_repeatable_and_idempotent() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_db_path(&temp_dir);

    let first_applied = {
        let mut store = JournalStore::open(&db_path).expect("initial open");
        seed_minimal_synthetic_journal(&mut store);
        store.applied_migrations().expect("applied migrations")
    };

    for _ in 0..3 {
        let store = JournalStore::open(&db_path).expect("repeated idempotent open");
        assert_eq!(store.schema_version(), CURRENT_SCHEMA_VERSION);
        assert_eq!(
            store.applied_migrations().expect("applied migrations"),
            first_applied,
            "idempotent reopen must not re-apply or alter migration history"
        );
        let info = store.journal_info().expect("journal info");
        assert_eq!(info.journal_mode, "wal");
        assert!(info.foreign_keys_enabled);
        assert_eq!(info.account_count, 1);
        assert_eq!(info.instrument_count, 1);
        assert_eq!(info.fill_count, 2);
        assert_eq!(info.trade_count, 1);
        store.integrity_check().expect("integrity check passes");
    }
}

#[test]
fn zero_byte_temp_file_initializes_cleanly() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_db_path(&temp_dir);
    fs::write(&db_path, b"").expect("create zero-byte file");
    assert_eq!(fs::metadata(&db_path).expect("metadata").len(), 0);

    let store = JournalStore::open(&db_path).expect("open zero-byte db file");
    assert_eq!(store.schema_version(), CURRENT_SCHEMA_VERSION);
    let info = store.journal_info().expect("info");
    assert_eq!(info.journal_mode, "wal");
    assert!(info.foreign_keys_enabled);
    store.integrity_check().expect("integrity check");
}

#[test]
fn failed_migration_rolls_back_without_corrupting_database() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_db_path(&temp_dir);

    let baseline_trades = {
        let mut store = JournalStore::open(&db_path).expect("open v1");
        seed_minimal_synthetic_journal(&mut store);
        store.list_trades(None).expect("baseline trades")
    };

    let failing_v2 = Migration {
        version: 2,
        name: "failing_migration_midway",
        sql: "
            CREATE TABLE v2_partial_table (
                id INTEGER PRIMARY KEY NOT NULL,
                note TEXT NOT NULL
            ) STRICT;
            INSERT INTO v2_partial_table (id, note) VALUES (1, 'must_roll_back');
            UPDATE accounts SET display_name = 'CORRUPTED_NAME' WHERE account_id = 'DEMO-A';
            INSERT INTO accounts (
                account_id, display_name, account_kind, base_currency,
                created_at_utc, updated_at_utc
            ) VALUES ('', 'invalid', 'demo', 'USD', '2026-01-05T14:30:00Z', '2026-01-05T14:30:00Z');
        ",
    };

    let migrations = [BUILTIN_MIGRATIONS[0], failing_v2];
    let err = JournalStore::open_with_migrations(&db_path, &migrations)
        .expect_err("failing v2 migration must error");
    assert!(
        matches!(
            err,
            StorageError::MigrationFailed {
                version: 2,
                ref name,
                ..
            } if name == "failing_migration_midway"
        ),
        "unexpected error variant: {err}"
    );

    // Inspect raw SQLite state to verify full rollback and zero corruption.
    {
        let raw = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open readonly after failed migration");
        let user_version: i64 = raw
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .expect("user_version");
        assert_eq!(user_version, 1);

        let partial_table_exists: i64 = raw
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'v2_partial_table');",
                [],
                |row| row.get(0),
            )
            .expect("check partial table");
        assert_eq!(
            partial_table_exists, 0,
            "DDL from failed migration must roll back"
        );

        let integrity: String = raw
            .query_row("PRAGMA integrity_check;", [], |row| row.get(0))
            .expect("integrity_check");
        assert_eq!(integrity, "ok");
    }

    // Re-open with normal v1 migrations and confirm all existing data survived intact.
    let mut reopened = JournalStore::open(&db_path).expect("reopen after rolled-back migration");
    assert_eq!(reopened.schema_version(), 1);
    assert_eq!(reopened.applied_migrations().expect("migrations").len(), 1);
    let account = reopened
        .get_account("DEMO-A")
        .expect("get account")
        .expect("DEMO-A still exists");
    assert_eq!(
        account.display_name, "Demo Primary",
        "DML mutation from failed migration must roll back"
    );
    assert_eq!(reopened.list_trades(None).expect("trades"), baseline_trades);
    let recalculated = reopened
        .recalculate_all()
        .expect("recalculate after rollback");
    assert_eq!(recalculated.trades, baseline_trades);
    reopened.integrity_check().expect("integrity check");
}

#[test]
fn failed_initial_v1_migration_rolls_back_cleanly() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_db_path(&temp_dir);

    let broken_v1 = [Migration {
        version: 1,
        name: "broken_v1",
        sql: "
            CREATE TABLE partial_init (id INTEGER PRIMARY KEY NOT NULL) STRICT;
            THIS IS INVALID SQL SYNTAX;
        ",
    }];

    let err =
        JournalStore::open_with_migrations(&db_path, &broken_v1).expect_err("broken v1 must fail");
    assert!(matches!(
        err,
        StorageError::MigrationFailed { version: 1, .. }
    ));

    {
        let raw = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open readonly");
        let user_version: i64 = raw
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .expect("user_version");
        let app_id: i32 = raw
            .query_row("PRAGMA application_id;", [], |row| row.get(0))
            .expect("application_id");
        let object_count: i64 = raw
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name NOT LIKE 'sqlite_%';",
                [],
                |row| row.get(0),
            )
            .expect("object count");
        let integrity: String = raw
            .query_row("PRAGMA integrity_check;", [], |row| row.get(0))
            .expect("integrity_check");
        assert_eq!(user_version, 0);
        assert_eq!(app_id, 0);
        assert_eq!(object_count, 0);
        assert_eq!(integrity, "ok");
    }
    assert_eq!(
        fs::metadata(&db_path).expect("metadata").len(),
        0,
        "rolled-back initial v1 database must remain 0 bytes"
    );

    // Because v1 rolled back cleanly, opening with valid migrations initializes cleanly.
    let store = JournalStore::open(&db_path).expect("recover with valid v1");
    assert_eq!(store.schema_version(), CURRENT_SCHEMA_VERSION);
    store.integrity_check().expect("integrity check");
}

#[test]
fn forward_upgrade_v1_to_v2_is_transactional_and_idempotent() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_db_path(&temp_dir);

    {
        let mut store = JournalStore::open(&db_path).expect("open v1");
        seed_minimal_synthetic_journal(&mut store);
    }

    let v2 = Migration {
        version: 2,
        name: "add_synthetic_tags_table",
        sql: "
            CREATE TABLE synthetic_tags (
                tag TEXT PRIMARY KEY NOT NULL CHECK (length(trim(tag)) > 0)
            ) STRICT;
        ",
    };
    let migrations = [BUILTIN_MIGRATIONS[0], v2];

    let upgraded =
        JournalStore::open_with_migrations(&db_path, &migrations).expect("upgrade to v2");
    assert_eq!(upgraded.schema_version(), 2);
    let applied = upgraded.applied_migrations().expect("applied");
    assert_eq!(applied.len(), 2);
    assert_eq!(applied[1].version, 2);
    assert_eq!(applied[1].name, "add_synthetic_tags_table");
    assert_eq!(upgraded.list_accounts(true).expect("accounts").len(), 1);
    upgraded.integrity_check().expect("integrity check");
    drop(upgraded);

    // Reopening at v2 is idempotent.
    let reopened = JournalStore::open_with_migrations(&db_path, &migrations).expect("reopen v2");
    assert_eq!(reopened.schema_version(), 2);
    assert_eq!(reopened.applied_migrations().expect("applied"), applied);
}

#[test]
fn newer_schema_version_via_user_version_is_not_overwritten() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_db_path(&temp_dir);

    // Create a future-version database in classic DELETE journal mode (not WAL).
    {
        let conn = Connection::open(&db_path).expect("create future db");
        conn.execute_batch(
            "PRAGMA journal_mode = DELETE;
             PRAGMA application_id = 1179275854;
             CREATE TABLE future_schema_v99 (id INTEGER PRIMARY KEY NOT NULL, payload TEXT NOT NULL);
             INSERT INTO future_schema_v99 (id, payload) VALUES (1, 'preserve-me');
             PRAGMA user_version = 99;",
        )
        .expect("populate future db");
    }

    assert!(!wal_sidecars_exist(&db_path));
    let bytes_before = fs::read(&db_path).expect("read bytes before");
    let hash_before = sha256_hex(&bytes_before);

    let err = JournalStore::open(&db_path).expect_err("newer user_version must be rejected");
    assert!(
        matches!(
            err,
            StorageError::UnsupportedNewerSchemaVersion {
                found: 99,
                max_supported: CURRENT_SCHEMA_VERSION,
            }
        ),
        "unexpected error: {err}"
    );

    let bytes_after = fs::read(&db_path).expect("read bytes after");
    assert_eq!(sha256_hex(&bytes_after), hash_before);
    assert_eq!(
        bytes_after, bytes_before,
        "database with newer schema version must remain byte-for-byte untouched"
    );
    assert!(
        !wal_sidecars_exist(&db_path),
        "opening a newer schema version must not create WAL sidecar files"
    );
}

#[test]
fn newer_schema_version_from_upgraded_db_or_migrations_table_is_not_overwritten() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_db_path(&temp_dir);

    let v2 = Migration {
        version: 2,
        name: "future_v2_release",
        sql: "CREATE TABLE future_v2_notes (id INTEGER PRIMARY KEY NOT NULL, body TEXT NOT NULL) STRICT;",
    };
    {
        let mut store = JournalStore::open_with_migrations(&db_path, &[BUILTIN_MIGRATIONS[0], v2])
            .expect("create v2 db");
        seed_minimal_synthetic_journal(&mut store);
    }

    let bytes_before = fs::read(&db_path).expect("read v2 bytes before");
    let hash_before = sha256_hex(&bytes_before);
    assert!(!wal_sidecars_exist(&db_path));
    let err = JournalStore::open(&db_path).expect_err("v1 binary must reject v2 database");
    assert!(matches!(
        err,
        StorageError::UnsupportedNewerSchemaVersion {
            found: 2,
            max_supported: CURRENT_SCHEMA_VERSION,
        }
    ));
    let bytes_after = fs::read(&db_path).expect("read v2 bytes after");
    assert_eq!(sha256_hex(&bytes_after), hash_before);
    assert_eq!(
        bytes_after, bytes_before,
        "v2 database must not be modified by v1 reader"
    );
    assert!(!wal_sidecars_exist(&db_path));

    // Also test a FillJournal database where PRAGMA user_version lags behind a newer row in schema_migrations.
    let db_path_lagging = temp_dir.path().join("lagging_user_version.sqlite3");
    {
        let conn = Connection::open(&db_path_lagging).expect("create db");
        conn.execute_batch(
            "PRAGMA journal_mode = DELETE;
             PRAGMA application_id = 1179275854;
             CREATE TABLE schema_migrations (
                 version INTEGER PRIMARY KEY NOT NULL,
                 name TEXT NOT NULL,
                 checksum TEXT NOT NULL,
                 applied_at_utc TEXT NOT NULL
             );
             INSERT INTO schema_migrations (version, name, checksum, applied_at_utc)
             VALUES (5, 'future_v5', 'abc', '2026-01-05T14:30:00Z');
             PRAGMA user_version = 1;",
        )
        .expect("setup lagging version db");
    }
    let lagging_before = fs::read(&db_path_lagging).expect("read before");
    let lagging_hash_before = sha256_hex(&lagging_before);
    let err = JournalStore::open(&db_path_lagging).expect_err("must reject v5 table row");
    assert!(matches!(
        err,
        StorageError::UnsupportedNewerSchemaVersion {
            found: 5,
            max_supported: CURRENT_SCHEMA_VERSION,
        }
    ));
    let lagging_after = fs::read(&db_path_lagging).expect("read after");
    assert_eq!(sha256_hex(&lagging_after), lagging_hash_before);
    assert_eq!(lagging_after, lagging_before);
    assert!(!wal_sidecars_exist(&db_path_lagging));
}

#[test]
fn unrecognized_external_sqlite_database_is_rejected_without_modification() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let foreign_db = temp_dir.path().join("unrelated_app.sqlite3");

    {
        let conn = Connection::open(&foreign_db).expect("create unrelated db");
        conn.execute_batch(
            "PRAGMA journal_mode = DELETE;
             CREATE TABLE unrelated_records (id INTEGER PRIMARY KEY, label TEXT NOT NULL);
             INSERT INTO unrelated_records (id, label) VALUES (1, 'do-not-touch');",
        )
        .expect("populate unrelated db");
    }

    let before_bytes = fs::read(&foreign_db).expect("read bytes before");
    let before_hash = sha256_hex(&before_bytes);
    let err = JournalStore::open(&foreign_db).expect_err("must reject unrelated sqlite db");
    assert!(
        matches!(err, StorageError::UnrecognizedDatabase { .. }),
        "expected UnrecognizedDatabase, got: {err}"
    );
    let after_bytes = fs::read(&foreign_db).expect("read bytes after");
    assert_eq!(sha256_hex(&after_bytes), before_hash);
    assert_eq!(
        after_bytes, before_bytes,
        "unrelated database must remain byte-for-byte untouched"
    );
    assert!(!wal_sidecars_exist(&foreign_db));

    // Also test a database with a different SQLite application_id.
    let foreign_app_id_db = temp_dir.path().join("foreign_app_id.sqlite3");
    {
        let conn = Connection::open(&foreign_app_id_db).expect("create foreign app_id db");
        conn.execute_batch(
            "PRAGMA journal_mode = DELETE;
             PRAGMA application_id = 305419896;",
        )
        .expect("set foreign app_id");
    }
    let app_id_before = fs::read(&foreign_app_id_db).expect("read before");
    let app_id_hash_before = sha256_hex(&app_id_before);
    let err =
        JournalStore::open(&foreign_app_id_db).expect_err("must reject foreign application_id");
    assert!(matches!(err, StorageError::UnrecognizedDatabase { .. }));
    let app_id_after = fs::read(&foreign_app_id_db).expect("read after");
    assert_eq!(sha256_hex(&app_id_after), app_id_hash_before);
    assert_eq!(app_id_after, app_id_before);
    assert!(!wal_sidecars_exist(&foreign_app_id_db));
}

#[test]
fn unrelated_database_with_sqlite_prefix_table_name_is_rejected_without_modification() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let foreign_db = temp_dir.path().join("unrelated_sqlite_prefix.sqlite3");

    {
        let conn = Connection::open(&foreign_db).expect("create unrelated db");
        conn.execute_batch(
            "PRAGMA journal_mode = DELETE;
             CREATE TABLE sqliteData(v);
             INSERT INTO sqliteData VALUES(42);",
        )
        .expect("populate unrelated db with sqliteData table");
    }

    let before_bytes = fs::read(&foreign_db).expect("read bytes before");
    let before_hash = sha256_hex(&before_bytes);
    let err = JournalStore::open(&foreign_db)
        .expect_err("unrelated database containing sqliteData must be rejected");
    assert!(
        matches!(err, StorageError::UnrecognizedDatabase { .. }),
        "expected UnrecognizedDatabase, got: {err}"
    );
    let after_bytes = fs::read(&foreign_db).expect("read bytes after");
    assert_eq!(sha256_hex(&after_bytes), before_hash);
    assert_eq!(
        after_bytes, before_bytes,
        "unrelated database must remain byte-for-byte unchanged"
    );
    assert!(!wal_sidecars_exist(&foreign_db));

    let raw = Connection::open_with_flags(&foreign_db, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open readonly");
    let table_names: Vec<String> = {
        let mut stmt = raw
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name;")
            .expect("prepare");
        stmt.query_map([], |row| row.get(0))
            .expect("query")
            .map(|r| r.expect("name"))
            .collect()
    };
    assert_eq!(table_names, vec!["sqliteData"]);
    let value: i64 = raw
        .query_row("SELECT v FROM sqliteData;", [], |row| row.get(0))
        .expect("read preserved value");
    assert_eq!(value, 42);
}

#[test]
fn unrelated_database_with_empty_schema_migrations_is_rejected_without_modification() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let foreign_db = temp_dir
        .path()
        .join("unrelated_empty_schema_migrations.sqlite3");

    {
        let conn = Connection::open(&foreign_db).expect("create unrelated db");
        conn.execute_batch(
            "PRAGMA journal_mode = DELETE;
             CREATE TABLE schema_migrations(version INTEGER, name TEXT, checksum TEXT);
             CREATE TABLE unrelated(v);
             INSERT INTO unrelated VALUES(42);",
        )
        .expect("populate unrelated db with empty schema_migrations");
    }

    let before_bytes = fs::read(&foreign_db).expect("read bytes before");
    let before_hash = sha256_hex(&before_bytes);
    assert!(!wal_sidecars_exist(&foreign_db));

    let err = JournalStore::open(&foreign_db)
        .expect_err("unrelated database with empty schema_migrations must be rejected");
    assert!(
        matches!(err, StorageError::UnrecognizedDatabase { .. }),
        "expected UnrecognizedDatabase, got: {err}"
    );

    let after_bytes = fs::read(&foreign_db).expect("read bytes after");
    assert_eq!(sha256_hex(&after_bytes), before_hash);
    assert_eq!(
        after_bytes, before_bytes,
        "unrelated database must remain byte-for-byte unchanged"
    );
    assert!(
        !wal_sidecars_exist(&foreign_db),
        "must not switch to WAL or create sidecar files on rejected DB"
    );

    // Also reject an unrelated DB that contains ONLY an empty schema_migrations table.
    let minimal_foreign_db = temp_dir
        .path()
        .join("unrelated_only_empty_schema_migrations.sqlite3");
    {
        let conn = Connection::open(&minimal_foreign_db).expect("create minimal foreign db");
        conn.execute_batch(
            "PRAGMA journal_mode = DELETE;
             CREATE TABLE schema_migrations(version INTEGER, name TEXT, checksum TEXT);",
        )
        .expect("create empty schema_migrations only");
    }
    let minimal_before = fs::read(&minimal_foreign_db).expect("read minimal before");
    let minimal_hash_before = sha256_hex(&minimal_before);
    let err = JournalStore::open(&minimal_foreign_db)
        .expect_err("unrelated database with only empty schema_migrations must be rejected");
    assert!(matches!(err, StorageError::UnrecognizedDatabase { .. }));
    let minimal_after = fs::read(&minimal_foreign_db).expect("read minimal after");
    assert_eq!(sha256_hex(&minimal_after), minimal_hash_before);
    assert_eq!(minimal_after, minimal_before);
    assert!(!wal_sidecars_exist(&minimal_foreign_db));
}

#[test]
fn unrelated_wal_database_is_rejected_without_modification_or_sidecars() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let foreign_wal_db = temp_dir.path().join("unrelated_wal.sqlite3");

    {
        let conn = Connection::open(&foreign_wal_db).expect("create unrelated WAL db");
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE external_wal_data(v INTEGER NOT NULL);
             INSERT INTO external_wal_data VALUES(99);",
        )
        .expect("populate unrelated WAL db");
    }

    assert!(
        !wal_sidecars_exist(&foreign_wal_db),
        "cleanly closed WAL database should have no sidecars prior to probe"
    );
    let before_bytes = fs::read(&foreign_wal_db).expect("read WAL db bytes before");
    let before_hash = sha256_hex(&before_bytes);

    let err =
        JournalStore::open(&foreign_wal_db).expect_err("unrelated WAL database must be rejected");
    assert!(
        matches!(err, StorageError::UnrecognizedDatabase { .. }),
        "expected UnrecognizedDatabase, got: {err}"
    );

    let after_bytes = fs::read(&foreign_wal_db).expect("read WAL db bytes after");
    assert_eq!(sha256_hex(&after_bytes), before_hash);
    assert_eq!(after_bytes, before_bytes);
    assert!(
        !wal_sidecars_exist(&foreign_wal_db),
        "immutable read-only probe must not create -wal or -shm files on unrelated WAL DB"
    );

    // Also test an unrelated WAL database that already has an uncheckpointed -wal
    // file (without -shm): neither file may change and no -shm may be created.
    let live_foreign_dir = temp_dir.path().join("live_foreign_wal");
    let crashed_foreign_dir = temp_dir.path().join("crashed_foreign_wal");
    fs::create_dir_all(&live_foreign_dir).expect("create live foreign dir");
    fs::create_dir_all(&crashed_foreign_dir).expect("create crashed foreign dir");
    let live_foreign_db = live_foreign_dir.join("external.sqlite3");
    let crashed_foreign_db = crashed_foreign_dir.join("external.sqlite3");
    {
        let conn = Connection::open(&live_foreign_db).expect("open live foreign WAL");
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE ext(v INTEGER NOT NULL);
             INSERT INTO ext VALUES(7);",
        )
        .expect("seed live foreign WAL");
        let live_wal = format!("{}-wal", live_foreign_db.display());
        let crashed_wal = format!("{}-wal", crashed_foreign_db.display());
        fs::copy(&live_foreign_db, &crashed_foreign_db).expect("copy main foreign db");
        fs::copy(&live_wal, &crashed_wal).expect("copy foreign -wal");
    }
    let crashed_wal_path =
        Path::new(&format!("{}-wal", crashed_foreign_db.display())).to_path_buf();
    let crashed_shm_path =
        Path::new(&format!("{}-shm", crashed_foreign_db.display())).to_path_buf();
    assert!(!crashed_shm_path.exists());
    let main_before = file_sha256(&crashed_foreign_db);
    let wal_before = file_sha256(&crashed_wal_path);

    let err = JournalStore::open(&crashed_foreign_db)
        .expect_err("unrelated WAL db with existing -wal must be rejected");
    assert!(matches!(err, StorageError::UnrecognizedDatabase { .. }));
    assert_eq!(file_sha256(&crashed_foreign_db), main_before);
    assert_eq!(file_sha256(&crashed_wal_path), wal_before);
    assert!(
        !crashed_shm_path.exists(),
        "immutable probe must not create -shm even when unrelated -wal exists"
    );
}

#[test]
fn legitimate_filljournal_db_recovers_committed_wal_data_after_crash() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let live_dir = temp_dir.path().join("live");
    let crashed_dir = temp_dir.path().join("crashed");
    fs::create_dir_all(&live_dir).expect("create live dir");
    fs::create_dir_all(&crashed_dir).expect("create crashed dir");

    let live_db = live_dir.join("filljournal.sqlite3");
    let crashed_db = crashed_dir.join("filljournal.sqlite3");

    {
        let mut live_store = JournalStore::open(&live_db).expect("open live filljournal db");
        seed_minimal_synthetic_journal(&mut live_store);
        live_store
            .create_account(&CreateAccountInput {
                account_id: "DEMO-CRASH".to_string(),
                display_name: "Crash Recovery Account".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            })
            .expect("insert DEMO-CRASH in WAL");

        // While `live_store` is still open (no clean shutdown / checkpoint),
        // copy main file + `-wal` (WITHOUT `-shm`) to simulate an abrupt crash.
        let live_wal = format!("{}-wal", live_db.display());
        let crashed_wal = format!("{}-wal", crashed_db.display());
        assert!(
            fs::metadata(&live_wal).expect("live -wal exists").len() > 0,
            "committed writes must be present in -wal before crash snapshot"
        );
        fs::copy(&live_db, &crashed_db).expect("copy main db file");
        fs::copy(&live_wal, &crashed_wal).expect("copy uncheckpointed -wal file");
    }

    // Verify `DEMO-CRASH` is NOT yet in the main file alone (only in `-wal`),
    // proving reopening actually performs WAL crash recovery.
    {
        let immutable_conn = Connection::open_with_flags(
            readonly_immutable_test_uri(&crashed_db),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
        )
        .expect("open crashed main file immutably");
        let in_main_count: i64 = immutable_conn
            .query_row(
                "SELECT COUNT(*) FROM accounts WHERE account_id = 'DEMO-CRASH';",
                [],
                |row| row.get(0),
            )
            .expect("query main file");
        assert_eq!(
            in_main_count, 0,
            "DEMO-CRASH should exist only in the uncheckpointed -wal before recovery"
        );
    }

    // Reopening the crashed FillJournal DB must recover all committed WAL data cleanly.
    let recovered = JournalStore::open(&crashed_db).expect("reopen crashed FillJournal DB");
    assert_eq!(recovered.schema_version(), CURRENT_SCHEMA_VERSION);
    assert!(
        recovered
            .get_account("DEMO-CRASH")
            .expect("get recovered account")
            .is_some(),
        "committed WAL account must survive crash recovery"
    );
    assert_eq!(recovered.list_accounts(true).expect("accounts").len(), 2);
    assert_eq!(recovered.list_fills(None, None).expect("fills").len(), 2);
    assert_eq!(recovered.list_trades(None).expect("trades").len(), 1);
    recovered.integrity_check().expect("integrity check");
}

#[test]
fn special_character_paths_reopen_legitimate_db_and_reject_unrelated_db_cleanly() {
    let temp_dir = TempDir::new().expect("create temp dir");
    // Characters valid on both POSIX and Windows NTFS that require URI encoding.
    let special_dir = temp_dir.path().join("dir #1 %20 &a=1+tëst");
    fs::create_dir_all(&special_dir).expect("create special dir");

    let valid_db = special_dir.join("filljournal #1 %20.sqlite3");
    {
        let mut store = JournalStore::open(&valid_db).expect("create db in special path");
        seed_minimal_synthetic_journal(&mut store);
    }
    {
        let reopened = JournalStore::open(&valid_db).expect("reopen db in special path");
        assert_eq!(reopened.list_accounts(true).expect("accounts").len(), 1);
        assert_eq!(reopened.list_trades(None).expect("trades").len(), 1);
        reopened.integrity_check().expect("integrity check");
    }

    let unrelated_db = special_dir.join("foreign #2 %20 &x=1.sqlite3");
    {
        let conn = Connection::open(&unrelated_db).expect("create foreign db in special path");
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE sqliteData(v);
             INSERT INTO sqliteData VALUES(42);",
        )
        .expect("populate foreign db");
    }
    let before_hash = file_sha256(&unrelated_db);
    assert!(!wal_sidecars_exist(&unrelated_db));
    let err = JournalStore::open(&unrelated_db)
        .expect_err("unrelated db in special-char path must be rejected");
    assert!(matches!(err, StorageError::UnrecognizedDatabase { .. }));
    assert_eq!(file_sha256(&unrelated_db), before_hash);
    assert!(!wal_sidecars_exist(&unrelated_db));

    // On Unix, `?` is also a legal filename character; verify query-like
    // filenames cannot inject URI parameters such as mode=rwc&immutable=0.
    #[cfg(unix)]
    {
        let query_valid_db = special_dir.join("valid?mode=rwc&immutable=0#frag.sqlite3");
        {
            let mut store = JournalStore::open(&query_valid_db).expect("create query-named db");
            seed_minimal_synthetic_journal(&mut store);
        }
        {
            let reopened = JournalStore::open(&query_valid_db).expect("reopen query-named db");
            assert_eq!(reopened.list_accounts(true).expect("accounts").len(), 1);
            reopened.integrity_check().expect("integrity check");
        }

        let query_foreign_db = special_dir.join("foreign?mode=rwc&immutable=0#frag.sqlite3");
        {
            let conn = Connection::open(&query_foreign_db).expect("create query-named foreign db");
            conn.execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE unrelated(v);
                 INSERT INTO unrelated VALUES(42);",
            )
            .expect("populate query-named foreign db");
        }
        let query_before_hash = file_sha256(&query_foreign_db);
        assert!(!wal_sidecars_exist(&query_foreign_db));
        let err = JournalStore::open(&query_foreign_db)
            .expect_err("query-named unrelated WAL db must be rejected");
        assert!(matches!(err, StorageError::UnrecognizedDatabase { .. }));
        assert_eq!(file_sha256(&query_foreign_db), query_before_hash);
        assert!(!wal_sidecars_exist(&query_foreign_db));
    }
}

#[test]
fn tampered_migration_checksum_is_rejected() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_db_path(&temp_dir);

    {
        let _store = JournalStore::open(&db_path).expect("initialize v1");
    }

    {
        let conn = Connection::open(&db_path).expect("open raw rw");
        conn.execute(
            "UPDATE schema_migrations SET checksum = '0000000000000000000000000000000000000000000000000000000000000000' WHERE version = 1;",
            [],
        )
        .expect("tamper checksum");
    }

    let err = JournalStore::open(&db_path).expect_err("tampered checksum must be rejected");
    assert!(matches!(
        err,
        StorageError::MigrationChecksumMismatch { version: 1, .. }
    ));
}

#[test]
fn crlf_migration_sql_opens_database_created_with_lf_sql() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let lf_db_path = temp_db_path(&temp_dir);

    let lf_sql: &'static str = Box::leak(
        BUILTIN_MIGRATIONS[0]
            .sql
            .replace("\r\n", "\n")
            .into_boxed_str(),
    );
    assert!(lf_sql.contains('\n') && !lf_sql.contains('\r'));
    let lf_builtin = Migration {
        version: BUILTIN_MIGRATIONS[0].version,
        name: BUILTIN_MIGRATIONS[0].name,
        sql: lf_sql,
    };

    let expected_checksum = {
        let mut store = JournalStore::open_with_migrations(&lf_db_path, &[lf_builtin])
            .expect("create db with LF schema");
        seed_minimal_synthetic_journal(&mut store);
        store.applied_migrations().expect("applied migrations")[0]
            .checksum
            .clone()
    };

    // Reopen the LF-created database using an identical migration whose SQL has
    // Windows CRLF (`\r\n`) line endings.
    let crlf_sql: &'static str = Box::leak(lf_sql.replace('\n', "\r\n").into_boxed_str());
    assert!(crlf_sql.contains("\r\n"));
    let crlf_builtin = Migration {
        version: BUILTIN_MIGRATIONS[0].version,
        name: BUILTIN_MIGRATIONS[0].name,
        sql: crlf_sql,
    };
    assert_eq!(BUILTIN_MIGRATIONS[0].checksum(), expected_checksum);
    assert_eq!(crlf_builtin.checksum(), expected_checksum);

    let reopened = JournalStore::open_with_migrations(&lf_db_path, &[crlf_builtin])
        .expect("CRLF migration SQL must open LF-created database cleanly");
    assert_eq!(reopened.schema_version(), CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened.list_accounts(true).expect("accounts").len(), 1);
    assert_eq!(reopened.list_fills(None, None).expect("fills").len(), 2);
    assert_eq!(reopened.list_trades(None).expect("trades").len(), 1);
    reopened.integrity_check().expect("integrity check");
    drop(reopened);

    // Also verify the reverse direction: a database initialized with CRLF SQL
    // reopens cleanly with the built-in schema and LF SQL.
    let crlf_db_path = temp_dir.path().join("created_with_crlf.sqlite3");
    {
        let mut store = JournalStore::open_with_migrations(&crlf_db_path, &[crlf_builtin])
            .expect("create db with CRLF schema");
        seed_minimal_synthetic_journal(&mut store);
    }
    let reopened_lf = JournalStore::open(&crlf_db_path)
        .expect("built-in schema must open CRLF-created database cleanly");
    assert_eq!(reopened_lf.schema_version(), CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened_lf.list_accounts(true).expect("accounts").len(), 1);
    reopened_lf.integrity_check().expect("integrity check");
}

#[test]
fn changed_migration_sql_content_is_rejected_with_checksum_mismatch() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_db_path(&temp_dir);

    {
        let mut store = JournalStore::open(&db_path).expect("initialize v1 db");
        seed_minimal_synthetic_journal(&mut store);
    }

    let before_bytes = fs::read(&db_path).expect("read bytes before");
    let before_hash = sha256_hex(&before_bytes);
    assert!(!wal_sidecars_exist(&db_path));

    // A migration with the same version and name but genuinely altered SQL content
    // must still be rejected with MigrationChecksumMismatch without modifying the DB.
    let modified_v1_sql: &'static str = Box::leak(
        format!(
            "{}\nCREATE TABLE unexpected_extra_table (id INTEGER PRIMARY KEY NOT NULL) STRICT;\n",
            BUILTIN_MIGRATIONS[0].sql
        )
        .into_boxed_str(),
    );
    let modified_v1 = Migration {
        version: BUILTIN_MIGRATIONS[0].version,
        name: BUILTIN_MIGRATIONS[0].name,
        sql: modified_v1_sql,
    };

    let err = JournalStore::open_with_migrations(&db_path, &[modified_v1])
        .expect_err("changed migration SQL content must be rejected");
    assert!(
        matches!(
            err,
            StorageError::MigrationChecksumMismatch { version: 1, .. }
        ),
        "expected MigrationChecksumMismatch for v1, got: {err}"
    );
    let after_bytes = fs::read(&db_path).expect("read bytes after");
    assert_eq!(sha256_hex(&after_bytes), before_hash);
    assert_eq!(after_bytes, before_bytes);
    assert!(!wal_sidecars_exist(&db_path));

    // Also verify a modified v2 migration body is rejected even when line endings match.
    let v2_original = Migration {
        version: 2,
        name: "synthetic_notes_table",
        sql: "CREATE TABLE synthetic_notes (\n    id INTEGER PRIMARY KEY NOT NULL,\n    note TEXT NOT NULL\n) STRICT;\n",
    };
    let v2_modified = Migration {
        version: 2,
        name: "synthetic_notes_table",
        sql: "CREATE TABLE synthetic_notes (\n    id INTEGER PRIMARY KEY NOT NULL,\n    note TEXT NOT NULL,\n    extra TEXT\n) STRICT;\n",
    };

    let upgraded =
        JournalStore::open_with_migrations(&db_path, &[BUILTIN_MIGRATIONS[0], v2_original])
            .expect("upgrade to original v2");
    assert_eq!(upgraded.schema_version(), 2);
    drop(upgraded);

    let v2_before_hash = file_sha256(&db_path);
    assert!(!wal_sidecars_exist(&db_path));
    let err = JournalStore::open_with_migrations(&db_path, &[BUILTIN_MIGRATIONS[0], v2_modified])
        .expect_err("modified v2 migration content must be rejected");
    assert!(
        matches!(
            err,
            StorageError::MigrationChecksumMismatch { version: 2, .. }
        ),
        "expected MigrationChecksumMismatch for v2, got: {err}"
    );
    assert_eq!(file_sha256(&db_path), v2_before_hash);
    assert!(!wal_sidecars_exist(&db_path));
}

#[test]
fn active_wal_newer_schema_database_is_rejected_without_corrupting_open_writer() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_db_path(&temp_dir);

    let v2 = Migration {
        version: 2,
        name: "active_wal_future_v2",
        sql: "CREATE TABLE active_v2_notes (id INTEGER PRIMARY KEY NOT NULL, note TEXT NOT NULL) STRICT;",
    };
    let mut store_v2 = JournalStore::open_with_migrations(&db_path, &[BUILTIN_MIGRATIONS[0], v2])
        .expect("open v2 writer");
    seed_minimal_synthetic_journal(&mut store_v2);

    // While the v2 WAL writer is actively open, v1 open must reject cleanly.
    let err = JournalStore::open(&db_path).expect_err("v1 must reject open v2 WAL db");
    assert!(matches!(
        err,
        StorageError::UnsupportedNewerSchemaVersion {
            found: 2,
            max_supported: CURRENT_SCHEMA_VERSION,
        }
    ));

    // Active v2 writer remains completely intact and uncorrupted.
    store_v2.integrity_check().expect("v2 integrity check");
    assert_eq!(store_v2.list_accounts(true).expect("accounts").len(), 1);
    drop(store_v2);

    // Also cover the case where a v1 database is upgraded to v2 while a read
    // snapshot blocks checkpointing page 1, so the main file still reports
    // user_version = 1 while the active WAL has user_version = 2.
    let uncheckpointed_v2_path = temp_dir.path().join("uncheckpointed_v2_wal.sqlite3");
    {
        let mut store_v1 = JournalStore::open(&uncheckpointed_v2_path).expect("initialize v1 db");
        seed_minimal_synthetic_journal(&mut store_v1);
    }
    let reader_blocker =
        Connection::open_with_flags(&uncheckpointed_v2_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open v1 reader blocker");
    reader_blocker
        .execute_batch("BEGIN DEFERRED; SELECT COUNT(*) FROM accounts;")
        .expect("hold v1 read snapshot");

    let active_upgraded_v2 =
        JournalStore::open_with_migrations(&uncheckpointed_v2_path, &[BUILTIN_MIGRATIONS[0], v2])
            .expect("upgrade to v2 while reader holds v1 snapshot");
    assert_eq!(active_upgraded_v2.schema_version(), 2);

    // Confirm main file page 1 still reports user_version = 1 (upgrade is only in -wal).
    {
        let imm = Connection::open_with_flags(
            readonly_immutable_test_uri(&uncheckpointed_v2_path),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
        )
        .expect("open main file immutably");
        let main_version: i64 = imm
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .expect("read main user_version");
        assert_eq!(main_version, 1);
    }

    // v1 binary must still detect v2 in the active WAL and reject without opening RW.
    let err = JournalStore::open(&uncheckpointed_v2_path)
        .expect_err("v1 must reject uncheckpointed active v2 WAL db");
    assert!(matches!(
        err,
        StorageError::UnsupportedNewerSchemaVersion {
            found: 2,
            max_supported: CURRENT_SCHEMA_VERSION,
        }
    ));

    let _ = reader_blocker.execute_batch("COMMIT;");
    drop(reader_blocker);
    active_upgraded_v2
        .integrity_check()
        .expect("upgraded v2 writer intact");
}

#[test]
fn migration_attempting_transaction_control_or_pragma_cannot_commit_destructive_changes() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_db_path(&temp_dir);

    let baseline_risks = {
        let mut store = JournalStore::open(&db_path).expect("open v1");
        seed_minimal_synthetic_journal(&mut store);
        store
            .upsert_trade_risk(&TradeRiskInput {
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                opening_fill_id: "FILL-0001".to_string(),
                currency: "USD".to_string(),
                initial_risk: Some("10.00".to_string()),
            })
            .expect("save baseline risk");
        store.list_trade_risks(None).expect("baseline risks")
    };
    assert_eq!(baseline_risks.len(), 1);

    let malicious_sqls = [
        ("commit_escape", "DELETE FROM trade_risks; COMMIT; INVALID;"),
        (
            "end_transaction_escape",
            "DELETE FROM trade_risks; END TRANSACTION; INVALID;",
        ),
        ("rollback_escape", "DELETE FROM trade_risks; ROLLBACK;"),
        (
            "savepoint_escape",
            "SAVEPOINT sp; DELETE FROM trade_risks; RELEASE sp; INVALID;",
        ),
        (
            "pragma_fk_bypass",
            "PRAGMA foreign_keys = OFF; DELETE FROM accounts; INVALID;",
        ),
    ];

    for (name, sql) in malicious_sqls {
        let malicious_v2 = Migration {
            version: 2,
            name,
            sql,
        };
        let err =
            JournalStore::open_with_migrations(&db_path, &[BUILTIN_MIGRATIONS[0], malicious_v2])
                .expect_err("migration using transaction control or PRAGMA must fail");
        assert!(
            matches!(err, StorageError::MigrationFailed { version: 2, .. }),
            "case '{name}' returned unexpected error: {err}"
        );

        let reopened = JournalStore::open(&db_path).expect("reopen v1 after blocked migration");
        assert_eq!(reopened.schema_version(), 1);
        assert_eq!(
            reopened
                .list_trade_risks(None)
                .expect("risks after rollback"),
            baseline_risks,
            "case '{name}' must not commit destructive DELETE"
        );
        assert_eq!(
            reopened.list_accounts(true).expect("accounts").len(),
            1,
            "case '{name}' must not delete accounts"
        );
        reopened.integrity_check().expect("integrity check");
    }

    // Legitimate migrations containing CREATE TRIGGER ... BEGIN ... END still succeed.
    let valid_trigger_v2 = Migration {
        version: 2,
        name: "add_audit_trigger",
        sql: "
            CREATE TABLE synthetic_audit (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                note TEXT NOT NULL
            ) STRICT;
            CREATE TRIGGER trg_synthetic_audit AFTER INSERT ON accounts
            BEGIN
                INSERT INTO synthetic_audit (note) VALUES (NEW.account_id);
            END;
        ",
    };
    let upgraded =
        JournalStore::open_with_migrations(&db_path, &[BUILTIN_MIGRATIONS[0], valid_trigger_v2])
            .expect("legitimate trigger migration should succeed");
    assert_eq!(upgraded.schema_version(), 2);
    assert_eq!(
        upgraded.list_trade_risks(None).expect("risks preserved"),
        baseline_risks
    );
    upgraded.integrity_check().expect("integrity check");
}

#[test]
fn migration_authorizer_allows_valid_alter_table_add_column_with_check_constraint() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_db_path(&temp_dir);

    {
        let mut store = JournalStore::open(&db_path).expect("open v1");
        seed_minimal_synthetic_journal(&mut store);
    }

    // Valid ALTER TABLE ADD COLUMN with CHECK invokes SQLite's internal quick_check PRAGMA.
    let alter_v2 = Migration {
        version: 2,
        name: "add_accounts_flag_with_check",
        sql: "
            ALTER TABLE accounts
            ADD COLUMN flag INTEGER CHECK(flag IN (0,1));
        ",
    };

    let upgraded = JournalStore::open_with_migrations(&db_path, &[BUILTIN_MIGRATIONS[0], alter_v2])
        .expect("ALTER TABLE ADD COLUMN with CHECK must succeed");
    assert_eq!(upgraded.schema_version(), 2);
    let accounts = upgraded.list_accounts(true).expect("accounts preserved");
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].account_id, "DEMO-A");
    assert_eq!(accounts[0].display_name, "Demo Primary");
    upgraded.integrity_check().expect("integrity check");
    drop(upgraded);

    // Verify a failing ALTER TABLE CHECK violation still rolls back cleanly without corrupting the DB.
    let failing_v3 = Migration {
        version: 3,
        name: "failing_alter_table_check",
        sql: "
            ALTER TABLE accounts
            ADD COLUMN broken_flag INTEGER NOT NULL DEFAULT 2 CHECK(broken_flag IN (0,1));
        ",
    };
    let err = JournalStore::open_with_migrations(
        &db_path,
        &[BUILTIN_MIGRATIONS[0], alter_v2, failing_v3],
    )
    .expect_err("CHECK-violating ALTER TABLE must fail");
    assert!(matches!(
        err,
        StorageError::MigrationFailed { version: 3, .. }
    ));

    let reopened = JournalStore::open_with_migrations(&db_path, &[BUILTIN_MIGRATIONS[0], alter_v2])
        .expect("reopen v2 after rolled-back v3");
    assert_eq!(reopened.schema_version(), 2);
    assert_eq!(reopened.list_accounts(true).expect("accounts").len(), 1);
    reopened.integrity_check().expect("integrity check");
}
