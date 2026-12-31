//! Integration tests for Phase 15 isolated Demo Mode storage and safe demo
//! removal.
//!
//! All tests use temporary directories and synthetic data only.

use std::fs;
use std::path::Path;

use filljournal_calc::{MonetaryAmount, RMultiple, Side};
use filljournal_storage::{
    demo_status_from_open_demo_store, inspect_inactive_demo_status, remove_demo_workspace,
    resolve_backups_dir, resolve_demo_db_path, resolve_demo_dir, seed_demo_store, AccountKind,
    AssetClass, CreateAccountInput, CreateInstrumentInput, CreateTagInput, JournalStore,
    NewFillInput, SetTradeNoteInput, StorageError, TradeIdentity, TradeLogQuery, TradeReportQuery,
    TradeTagMutationInput, WorkspaceMode, CURRENT_SCHEMA_VERSION, DEFAULT_DEMO_SEED,
    FILLJOURNAL_APPLICATION_ID,
};
use rusqlite::{Connection, OpenFlags};
use tempfile::TempDir;

fn assert_no_real_values_in_sqlite(db_path: &Path) {
    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open sqlite read-only");

    let app_id: i32 = conn
        .query_row("PRAGMA application_id;", [], |row| row.get(0))
        .expect("read application_id");
    assert_eq!(app_id, FILLJOURNAL_APPLICATION_ID);

    let user_version: u32 = conn
        .query_row("PRAGMA user_version;", [], |row| row.get(0))
        .expect("read user_version");
    assert_eq!(user_version, CURRENT_SCHEMA_VERSION);

    let mut tbl_stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name;")
        .expect("prepare table list");
    let tables: Vec<String> = tbl_stmt
        .query_map([], |row| row.get(0))
        .expect("query tables")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect tables");

    for table in tables {
        let pragma_sql = format!("PRAGMA table_info(\"{table}\");");
        let mut col_stmt = conn.prepare(&pragma_sql).expect("prepare table_info");
        let columns: Vec<String> = col_stmt
            .query_map([], |row| row.get::<_, String>(1))
            .expect("query columns")
            .collect::<Result<Vec<_>, _>>()
            .expect("collect columns");
        for col in columns {
            let check_sql =
                format!("SELECT COUNT(*) FROM \"{table}\" WHERE typeof(\"{col}\") = 'real';");
            let real_count: i64 = conn
                .query_row(&check_sql, [], |row| row.get(0))
                .expect("count real values");
            assert_eq!(
                real_count, 0,
                "table '{table}' column '{col}' must never store SQLite REAL values"
            );
        }
    }
}

#[test]
fn seed_demo_store_populates_deterministic_synthetic_data_with_exact_text_decimals() {
    let dir_a = TempDir::new().expect("temp dir a");
    let dir_b = TempDir::new().expect("temp dir b");

    let db_a = resolve_demo_db_path(&dir_a.path().join("filljournal.sqlite3"));
    let db_b = resolve_demo_db_path(&dir_b.path().join("filljournal.sqlite3"));

    let mut store_a = JournalStore::open(&db_a).expect("open demo store a");
    let mut store_b = JournalStore::open(&db_b).expect("open demo store b");

    seed_demo_store(&mut store_a, DEFAULT_DEMO_SEED).expect("seed demo store a");
    seed_demo_store(&mut store_b, DEFAULT_DEMO_SEED).expect("seed demo store b");

    // Refuses to seed over an already populated database.
    let reseed_err = seed_demo_store(&mut store_a, DEFAULT_DEMO_SEED)
        .expect_err("seeding a non-empty database must fail");
    assert!(matches!(
        reseed_err,
        StorageError::Validation {
            field: "demo_store",
            ..
        }
    ));

    let accounts_a: Vec<String> = store_a
        .list_accounts(true)
        .expect("list accounts")
        .into_iter()
        .map(|a| a.account_id)
        .collect();
    assert_eq!(accounts_a, vec!["DEMO-A", "DEMO-B", "PAPER-A"]);

    let instruments_a: Vec<String> = store_a
        .list_instruments()
        .expect("list instruments")
        .into_iter()
        .map(|i| i.symbol)
        .collect();
    assert_eq!(
        instruments_a,
        vec!["SYN-EQ", "SYN-IDX", "SYN-MET", "SYN-TEC"]
    );

    let trades_a = store_a.list_trades(None).expect("list demo trades a");
    let trades_b = store_b.list_trades(None).expect("list demo trades b");
    assert_eq!(trades_a, trades_b, "demo seeding must be deterministic");
    assert!(trades_a.len() >= 6);

    // Covers calculated, unknown (missing fee), and not-calculable R states.
    assert!(trades_a
        .iter()
        .any(|t| matches!(t.r_multiple, RMultiple::Calculated(_))));
    assert!(trades_a
        .iter()
        .any(|t| matches!(t.r_multiple, RMultiple::Unknown)));
    assert!(trades_a
        .iter()
        .any(|t| matches!(t.r_multiple, RMultiple::NotCalculable)));
    assert!(trades_a
        .iter()
        .any(|t| matches!(t.realized_fee, MonetaryAmount::Unknown)));

    let batches = store_a
        .list_import_batches(true)
        .expect("list demo import batches");
    assert_eq!(batches.len(), 1);
    assert_eq!(
        batches[0].source_label,
        format!("synthetic-demo-seed-{DEFAULT_DEMO_SEED}.csv")
    );

    let status = demo_status_from_open_demo_store(&store_a, WorkspaceMode::Demo, DEFAULT_DEMO_SEED)
        .expect("demo status");
    assert!(status.demo_exists);
    assert_eq!(status.demo_seed, DEFAULT_DEMO_SEED);
    assert_eq!(status.demo_account_count, 3);
    assert_eq!(status.demo_instrument_count, 4);
    assert!(status.demo_tag_count >= 4);
    assert!(status.demo_note_count >= 2);
    assert!(status.user_journal_protected);

    let log_page = store_a
        .query_trades(&TradeLogQuery::default())
        .expect("query demo trade log");
    let report = store_a
        .query_report(&TradeReportQuery::default())
        .expect("query demo report");
    assert_eq!(report.total_trade_count, log_page.total_items);
    assert!(!report.is_empty);

    store_a.integrity_check().expect("demo integrity check");
    drop(store_a);
    drop(store_b);

    assert_no_real_values_in_sqlite(&db_a);
}

#[test]
fn remove_demo_workspace_deletes_only_demo_data_and_never_touches_user_journal() {
    let temp_dir = TempDir::new().expect("create temp app data dir");
    let user_db_path = temp_dir.path().join("filljournal.sqlite3");
    let demo_dir = resolve_demo_dir(&user_db_path);
    let demo_db_path = resolve_demo_db_path(&user_db_path);

    // 1. Populate the user's own journal with synthetic data, tags, notes, and a managed backup.
    let (user_trade_id, user_backup_id) = {
        let mut user_store = JournalStore::open(&user_db_path).expect("open user store");
        user_store
            .create_account(&CreateAccountInput {
                account_id: "USER-A".to_string(),
                display_name: "Personal Synthetic Account".to_string(),
                account_kind: AccountKind::Live,
                base_currency: "USD".to_string(),
                broker: Some("Synthetic Broker".to_string()),
                notes: None,
            })
            .expect("create user account");
        user_store
            .create_instrument(&CreateInstrumentInput {
                symbol: "SYN-IDX".to_string(),
                root_symbol: Some("SYN-IDX".to_string()),
                name: "Synthetic Index".to_string(),
                asset_class: AssetClass::Future,
                currency: "USD".to_string(),
                multiplier: "5".to_string(),
                tick_size: Some("0.25".to_string()),
            })
            .expect("create user instrument");
        user_store
            .insert_fills(&[
                NewFillInput {
                    fill_id: "U-1".to_string(),
                    order_id: Some("UO-1".to_string()),
                    sequence: Some(1),
                    timestamp_utc: "2026-01-03T14:30:00Z".to_string(),
                    account_id: "USER-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Buy,
                    quantity: "1".to_string(),
                    price: "4100".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
                NewFillInput {
                    fill_id: "U-2".to_string(),
                    order_id: Some("UO-2".to_string()),
                    sequence: Some(2),
                    timestamp_utc: "2026-01-03T14:40:00Z".to_string(),
                    account_id: "USER-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Sell,
                    quantity: "1".to_string(),
                    price: "4110".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
            ])
            .expect("insert user fills");
        let calc = user_store.recalculate_all().expect("recalculate user");
        let identity = TradeIdentity::from_trade(&calc.trades[0]).expect("user trade identity");
        let tag = user_store
            .create_tag(&CreateTagInput {
                name: "KeepMe".to_string(),
            })
            .expect("create user tag");
        user_store
            .attach_trade_tag(&TradeTagMutationInput {
                expected_identity: identity.clone(),
                tag_id: tag.tag_id,
            })
            .expect("attach user tag");
        user_store
            .set_trade_note(&SetTradeNoteInput {
                expected_identity: identity,
                body: "User journal note that must never be touched by demo removal.".to_string(),
            })
            .expect("set user note");
        let backup = user_store
            .create_managed_backup()
            .expect("create user managed backup");
        (calc.trades[0].trade_id.clone(), backup.backup_id)
    };

    let user_backups_dir = resolve_backups_dir(&user_db_path);
    let user_backup_path = user_backups_dir.join(&user_backup_id);
    let user_backup_bytes_before = fs::read(&user_backup_path).expect("read user backup bytes");

    // 2. Create and seed the isolated demo database + a demo backup inside demo/backups/.
    {
        let mut demo_store = JournalStore::open(&demo_db_path).expect("open demo store");
        seed_demo_store(&mut demo_store, DEFAULT_DEMO_SEED).expect("seed demo store");
        demo_store
            .create_managed_backup()
            .expect("create demo backup");
    }

    let inactive_before =
        inspect_inactive_demo_status(&user_db_path, DEFAULT_DEMO_SEED).expect("inspect demo");
    assert!(inactive_before.demo_exists);
    assert_eq!(inactive_before.demo_backup_count, 1);

    // 3. Remove the demo workspace.
    let (removed_db, removed_backups) =
        remove_demo_workspace(&user_db_path).expect("remove demo workspace");
    assert!(removed_db);
    assert_eq!(removed_backups, 1);
    assert!(!demo_db_path.exists());
    assert!(!demo_dir.exists());

    let inactive_after =
        inspect_inactive_demo_status(&user_db_path, DEFAULT_DEMO_SEED).expect("inspect after");
    assert!(!inactive_after.demo_exists);
    assert_eq!(inactive_after.demo_backup_count, 0);

    // 4. Verify the user's own journal and backups are completely untouched.
    assert!(user_db_path.exists());
    assert_eq!(
        fs::read(&user_backup_path).expect("read user backup after"),
        user_backup_bytes_before
    );
    let user_store = JournalStore::open(&user_db_path).expect("reopen user store");
    let user_info = user_store.journal_info().expect("user info");
    assert_eq!(user_info.account_count, 1);
    assert_eq!(user_info.trade_count, 1);
    let user_trades = user_store.list_trades(None).expect("list user trades");
    assert_eq!(user_trades.len(), 1);
    assert_eq!(user_trades[0].trade_id, user_trade_id);
    let user_identity = TradeIdentity::from_trade(&user_trades[0]).expect("identity");
    let annotations = user_store
        .get_trade_annotations(&user_identity)
        .expect("get user annotations")
        .expect("annotations exist");
    assert_eq!(annotations.tags.len(), 1);
    assert_eq!(annotations.tags[0].name, "KeepMe");
    assert_eq!(
        annotations.note.expect("note exists").body,
        "User journal note that must never be touched by demo removal."
    );
    let user_backups = user_store
        .list_managed_backups()
        .expect("list user backups");
    assert_eq!(user_backups.len(), 1);
    assert_eq!(user_backups[0].backup_id, user_backup_id);
}

#[test]
fn remove_demo_workspace_preserves_application_id_guard_and_unrelated_files() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let user_db_path = temp_dir.path().join("filljournal.sqlite3");
    let _user_store = JournalStore::open(&user_db_path).expect("open user store");

    let demo_dir = resolve_demo_dir(&user_db_path);
    let demo_db_path = resolve_demo_db_path(&user_db_path);
    fs::create_dir_all(&demo_dir).expect("create demo dir");

    // 1. Foreign SQLite database without FillJournal application_id must be rejected and left intact.
    {
        let foreign_conn = Connection::open(&demo_db_path).expect("create foreign sqlite db");
        foreign_conn
            .execute_batch("CREATE TABLE unrelated (id INTEGER PRIMARY KEY);")
            .expect("create foreign table");
    }
    let foreign_bytes_before = fs::read(&demo_db_path).expect("read foreign db");

    let err = remove_demo_workspace(&user_db_path)
        .expect_err("must refuse to delete foreign SQLite database");
    assert!(matches!(err, StorageError::UnrecognizedDatabase { .. }));
    assert_eq!(
        fs::read(&demo_db_path).expect("read foreign db after"),
        foreign_bytes_before
    );

    // 2. Replace with a valid FillJournal demo DB plus an unrelated personal file in demo/.
    fs::remove_file(&demo_db_path).expect("clear foreign db");
    {
        let mut demo_store = JournalStore::open(&demo_db_path).expect("open valid demo db");
        seed_demo_store(&mut demo_store, DEFAULT_DEMO_SEED).expect("seed demo");
    }
    let extra_file = demo_dir.join("personal-notes.txt");
    fs::write(&extra_file, b"keep this unrelated file").expect("write extra file");

    let (removed_db, _) =
        remove_demo_workspace(&user_db_path).expect("remove valid demo db while keeping extra");
    assert!(removed_db);
    assert!(!demo_db_path.exists());
    assert!(
        extra_file.exists(),
        "unrelated non-demo file inside demo/ must not be deleted"
    );
}

#[cfg(unix)]
#[test]
fn remove_demo_workspace_refuses_symlinks_without_touching_targets() {
    use std::os::unix::fs::symlink;

    let temp_dir = TempDir::new().expect("create temp dir");
    let user_db_path = temp_dir.path().join("filljournal.sqlite3");
    let _user_store = JournalStore::open(&user_db_path).expect("open user store");

    let target_dir = temp_dir.path().join("protected-target");
    fs::create_dir_all(&target_dir).expect("create protected target dir");
    let target_file = target_dir.join("keep.txt");
    fs::write(&target_file, b"protected").expect("write target file");

    let demo_dir = resolve_demo_dir(&user_db_path);
    symlink(&target_dir, &demo_dir).expect("create symlinked demo dir");

    let err = remove_demo_workspace(&user_db_path).expect_err("must refuse symlinked demo dir");
    assert!(matches!(
        err,
        StorageError::Validation {
            field: "demo_dir",
            ..
        }
    ));
    assert!(target_file.exists());
}

#[cfg(unix)]
#[test]
fn remove_demo_workspace_refuses_when_personal_backups_dir_symlinks_into_demo() {
    use std::os::unix::fs::symlink;

    let temp_dir = TempDir::new().expect("create temp dir");
    let user_db_path = temp_dir.path().join("filljournal.sqlite3");
    let user_store = JournalStore::open(&user_db_path).expect("open user store");

    let demo_db_path = resolve_demo_db_path(&user_db_path);
    let demo_backups_dir = resolve_backups_dir(&demo_db_path);
    let user_backups_dir = resolve_backups_dir(&user_db_path);

    {
        let mut demo_store = JournalStore::open(&demo_db_path).expect("open demo store");
        seed_demo_store(&mut demo_store, DEFAULT_DEMO_SEED).expect("seed demo");
    }
    fs::create_dir_all(&demo_backups_dir).expect("create demo backups dir");
    symlink(&demo_backups_dir, &user_backups_dir).expect("symlink personal backups to demo");

    let personal_backup = user_store
        .create_managed_backup()
        .expect("create personal backup through symlink");
    let personal_backup_path = demo_backups_dir.join(&personal_backup.backup_id);
    assert!(personal_backup_path.exists());
    drop(user_store);

    let err = remove_demo_workspace(&user_db_path)
        .expect_err("must refuse demo cleanup when personal backups dir aliases demo/backups");
    assert!(matches!(
        err,
        StorageError::Validation {
            field: "demo_backups_dir",
            ..
        }
    ));
    assert!(
        personal_backup_path.exists(),
        "personal backup must not be deleted"
    );
    assert!(
        demo_db_path.exists(),
        "preflight refusal must not delete demo database"
    );
}

#[test]
fn remove_demo_workspace_refuses_when_demo_backup_is_hard_linked_to_personal_backup() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let user_db_path = temp_dir.path().join("filljournal.sqlite3");
    let user_store = JournalStore::open(&user_db_path).expect("open user store");
    let personal_backup = user_store
        .create_managed_backup()
        .expect("create personal backup");
    drop(user_store);

    let user_backups_dir = resolve_backups_dir(&user_db_path);
    let personal_backup_path = user_backups_dir.join(&personal_backup.backup_id);

    let demo_db_path = resolve_demo_db_path(&user_db_path);
    let demo_backups_dir = resolve_backups_dir(&demo_db_path);
    {
        let mut demo_store = JournalStore::open(&demo_db_path).expect("open demo store");
        seed_demo_store(&mut demo_store, DEFAULT_DEMO_SEED).expect("seed demo");
    }
    fs::create_dir_all(&demo_backups_dir).expect("create demo backups dir");
    let linked_demo_backup = demo_backups_dir.join(&personal_backup.backup_id);
    fs::hard_link(&personal_backup_path, &linked_demo_backup)
        .expect("hard-link personal backup into demo backups");

    let err = remove_demo_workspace(&user_db_path)
        .expect_err("must refuse demo cleanup when a demo backup hard-links a personal backup");
    assert!(matches!(
        err,
        StorageError::Validation {
            field: "demo_backups_dir",
            ..
        }
    ));
    assert!(personal_backup_path.exists());
    assert!(linked_demo_backup.exists());
    assert!(demo_db_path.exists());
}

#[test]
fn remove_demo_workspace_refuses_unverified_staging_contents_and_removes_verified_staging_only() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let user_db_path = temp_dir.path().join("filljournal.sqlite3");
    let _user_store = JournalStore::open(&user_db_path).expect("open user store");

    let demo_dir = resolve_demo_dir(&user_db_path);
    let demo_db_path = resolve_demo_db_path(&user_db_path);
    {
        let mut demo_store = JournalStore::open(&demo_db_path).expect("open demo store");
        seed_demo_store(&mut demo_store, DEFAULT_DEMO_SEED).expect("seed demo");
    }

    // 1. Unverified file and nested subdirectory inside .filljournal-staging-* must be preserved.
    let unverified_staging = demo_dir.join(".filljournal-staging-unverified");
    let nested_dir = unverified_staging.join("nested");
    fs::create_dir_all(&nested_dir).expect("create nested staging dir");
    let keep_file = unverified_staging.join("keep.txt");
    let nested_file = nested_dir.join("nested.txt");
    fs::write(&keep_file, b"do not delete").expect("write keep file");
    fs::write(&nested_file, b"nested data").expect("write nested file");

    let err = remove_demo_workspace(&user_db_path)
        .expect_err("must refuse deleting unverified staging directory contents");
    assert!(matches!(
        err,
        StorageError::Validation {
            field: "demo_dir",
            ..
        }
    ));
    assert!(keep_file.exists(), "unverified staging file must remain");
    assert!(nested_file.exists(), "unverified nested file must remain");
    assert!(
        demo_db_path.exists(),
        "preflight failure must not delete demo database"
    );

    fs::remove_dir_all(&unverified_staging).expect("remove test fixture staging dir");

    // 2. Foreign SQLite database named like a staging DB must also be rejected and preserved.
    let foreign_staging = demo_dir.join(".filljournal-staging-foreign");
    fs::create_dir_all(&foreign_staging).expect("create foreign staging dir");
    let foreign_candidate = foreign_staging.join("candidate.sqlite3");
    {
        let foreign_conn = Connection::open(&foreign_candidate).expect("create foreign db");
        foreign_conn
            .execute_batch("CREATE TABLE foreign_data (id INTEGER PRIMARY KEY);")
            .expect("create foreign table");
    }
    let err = remove_demo_workspace(&user_db_path)
        .expect_err("must refuse deleting foreign SQLite file inside staging directory");
    assert!(matches!(err, StorageError::UnrecognizedDatabase { .. }));
    assert!(foreign_candidate.exists());
    fs::remove_dir_all(&foreign_staging).expect("clean foreign staging fixture");

    // 3. Verified FillJournal staging artifact is removed cleanly alongside demo DB.
    let verified_staging = demo_dir.join(".filljournal-staging-valid");
    fs::create_dir_all(&verified_staging).expect("create verified staging dir");
    let verified_candidate = verified_staging.join("candidate.sqlite3");
    {
        let demo_store = JournalStore::open(&demo_db_path).expect("reopen demo store");
        demo_store
            .create_backup_to_path(&verified_candidate)
            .expect("create valid FillJournal staging snapshot");
    }

    let (removed_db, _) =
        remove_demo_workspace(&user_db_path).expect("verified staging dir should clean up cleanly");
    assert!(removed_db);
    assert!(!verified_staging.exists());
    assert!(!demo_db_path.exists());
    assert!(!demo_dir.exists());
}
