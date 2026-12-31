use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use filljournal_calc::{Decimal, MonetaryAmount, Side};
use filljournal_import::{CsvMappingProfile, ImportError, ImportInput, ImportPreviewOptions};
use filljournal_storage::{
    sha256_hex, AccountKind, AssetClass, BackupReason, BackupRestoreOptions, CreateAccountInput,
    CreateInstrumentInput, CreateTagInput, CsvExportDataset, CsvExportQuery,
    ImportConfirmationExpectation, JournalStore, Migration, NewFillInput, SaveImportMappingInput,
    SetTradeNoteInput, StorageError, TradeIdentity, TradeLogQuery, TradeReportQuery,
    TradeRiskInput, TradeTagMutationInput, BUILTIN_MIGRATIONS, CURRENT_SCHEMA_VERSION,
    DEFAULT_MAX_BACKUP_BYTES, FILLJOURNAL_APPLICATION_ID,
};
use rusqlite::{Connection, OpenFlags};
use tempfile::TempDir;

fn temp_db_path(dir: &TempDir) -> PathBuf {
    dir.path().join("filljournal.sqlite3")
}

fn wal_sidecars_exist(db_path: &Path) -> bool {
    let wal = format!("{}-wal", db_path.display());
    let shm = format!("{}-shm", db_path.display());
    let journal = format!("{}-journal", db_path.display());
    Path::new(&wal).exists() || Path::new(&shm).exists() || Path::new(&journal).exists()
}

fn file_sha256(path: &Path) -> String {
    sha256_hex(&fs::read(path).expect("read file for sha256"))
}

fn seed_rich_synthetic_journal(store: &mut JournalStore) -> (TradeIdentity, TradeIdentity) {
    store
        .create_account(&CreateAccountInput {
            account_id: "LIVE-A".to_string(),
            display_name: "Live Alpha".to_string(),
            account_kind: AccountKind::Live,
            base_currency: "USD".to_string(),
            broker: Some("Synthetic Broker".to_string()),
            notes: Some("Primary synthetic live profile".to_string()),
        })
        .expect("create LIVE-A");
    store
        .create_account(&CreateAccountInput {
            account_id: "DEMO-B".to_string(),
            display_name: "Demo Bravo".to_string(),
            account_kind: AccountKind::Demo,
            base_currency: "USD".to_string(),
            broker: Some("Synthetic Broker".to_string()),
            notes: None,
        })
        .expect("create DEMO-B");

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
        .expect("create SYN-IDX");
    store
        .create_instrument(&CreateInstrumentInput {
            symbol: "SYN-MET".to_string(),
            root_symbol: Some("SYN-MET".to_string()),
            name: "Synthetic Metals Precision".to_string(),
            asset_class: AssetClass::Commodity,
            currency: "USD".to_string(),
            multiplier: "12.5".to_string(),
            tick_size: Some("0.000125".to_string()),
        })
        .expect("create SYN-MET");

    // Save a custom declarative JSON mapping.
    let mut custom_profile = store
        .resolve_csv_mapping("generic-executions-iso")
        .expect("resolve builtin mapping");
    custom_profile.mapping_id = "custom-synthetic-backup-v1".to_string();
    custom_profile.name = "Synthetic Custom Mapping".to_string();
    store
        .save_import_mapping(&SaveImportMappingInput {
            mapping_json: custom_profile
                .to_json_pretty()
                .expect("serialize custom mapping"),
        })
        .expect("save custom mapping");

    // Confirm a CSV import batch to populate import_batches and fills.
    let csv_payload = concat!(
        "fill_id,order_id,sequence,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "IMP-1,ORD-1,1,2026-01-05T14:30:00Z,LIVE-A,SYN-IDX,BUY,2,4200.25,1.25,0.50\n",
        "IMP-2,ORD-2,2,2026-01-05T14:40:00Z,LIVE-A,SYN-IDX,SELL,2,4206.25,1.25,0.50\n"
    );
    let preview = store
        .preview_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "synthetic-batch.csv",
                bytes: csv_payload.as_bytes(),
            },
            "custom-synthetic-backup-v1",
            &ImportPreviewOptions::default(),
        )
        .expect("preview csv");
    let expectation = ImportConfirmationExpectation::from_preview(&preview).expect("expectation");
    store
        .confirm_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "synthetic-batch.csv",
                bytes: csv_payload.as_bytes(),
            },
            "custom-synthetic-backup-v1",
            &ImportPreviewOptions::default(),
            &expectation,
        )
        .expect("confirm csv");

    // Insert manual fills with high-precision decimals and a missing fee (Unknown cost).
    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "MAN-1".to_string(),
                order_id: Some("M-ORD-1".to_string()),
                sequence: Some(1),
                timestamp_utc: "2026-01-06T15:00:00Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-MET".to_string(),
                side: Side::Sell,
                quantity: "1.5".to_string(),
                price: "2500.123456".to_string(),
                commission: Some("2.00".to_string()),
                fee: None,
            },
            NewFillInput {
                fill_id: "MAN-2".to_string(),
                order_id: Some("M-ORD-2".to_string()),
                sequence: Some(2),
                timestamp_utc: "2026-01-06T15:20:00Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-MET".to_string(),
                side: Side::Buy,
                quantity: "1.5".to_string(),
                price: "2498.123456".to_string(),
                commission: Some("2.00".to_string()),
                fee: Some("0.75".to_string()),
            },
            NewFillInput {
                fill_id: "MAN-OPEN-1".to_string(),
                order_id: Some("M-ORD-3".to_string()),
                sequence: Some(3),
                timestamp_utc: "2026-01-07T10:00:00Z".to_string(),
                account_id: "LIVE-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "4210.50".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.40".to_string()),
            },
        ])
        .expect("insert manual fills");

    let calc = store.recalculate_all().expect("recalculate all");
    assert_eq!(calc.trades.len(), 3);
    assert_eq!(calc.positions.len(), 1);

    let live_closed = calc
        .trades
        .iter()
        .find(|t| t.account_id == "LIVE-A" && t.legs[0].fill_id == "IMP-1")
        .expect("LIVE-A closed trade");
    let demo_closed = calc
        .trades
        .iter()
        .find(|t| t.account_id == "DEMO-B" && t.legs[0].fill_id == "MAN-1")
        .expect("DEMO-B closed trade");

    let live_identity = TradeIdentity::from_trade(live_closed).expect("live identity");
    let demo_identity = TradeIdentity::from_trade(demo_closed).expect("demo identity");

    store
        .upsert_trade_risk(&TradeRiskInput {
            expected_identity: live_identity.clone(),
            initial_risk: Some("28.25".to_string()),
        })
        .expect("set risk on LIVE-A trade");

    // Tags and trade notes across multiple trades and accounts.
    let tag_breakout = store
        .create_tag(&CreateTagInput {
            name: "Breakout".to_string(),
        })
        .expect("create Breakout tag");
    let tag_review = store
        .create_tag(&CreateTagInput {
            name: "Needs Review".to_string(),
        })
        .expect("create Needs Review tag");

    store
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: live_identity.clone(),
            tag_id: tag_breakout.tag_id,
        })
        .expect("attach Breakout to LIVE-A");
    store
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: live_identity.clone(),
            tag_id: tag_review.tag_id,
        })
        .expect("attach Needs Review to LIVE-A");
    store
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: demo_identity.clone(),
            tag_id: tag_review.tag_id,
        })
        .expect("attach Needs Review to DEMO-B");

    store
        .set_trade_note(&SetTradeNoteInput {
            expected_identity: live_identity.clone(),
            body: "Entered on synthetic breakout.\n**Risk respected** with clean exit.".to_string(),
        })
        .expect("set note on LIVE-A");
    store
        .set_trade_note(&SetTradeNoteInput {
            expected_identity: demo_identity.clone(),
            body: "Missing fee kept explicitly Unknown for audit trail.".to_string(),
        })
        .expect("set note on DEMO-B");

    (live_identity, demo_identity)
}

#[test]
fn round_trip_wal_backup_and_restore_into_empty_profile_preserves_journal_tags_and_notes() {
    let source_dir = TempDir::new().expect("source temp dir");
    let source_db = temp_db_path(&source_dir);
    let mut source = JournalStore::open(&source_db).expect("open source store");
    let (live_identity, demo_identity) = seed_rich_synthetic_journal(&mut source);

    // Pin a second read-only connection inside a read transaction so subsequent
    // writes remain uncheckpointed in `-wal` while we execute the backup!
    let reader_conn = Connection::open_with_flags(&source_db, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open concurrent reader");
    reader_conn
        .execute_batch("BEGIN DEFERRED; SELECT COUNT(*) FROM trades;")
        .expect("hold WAL read mark");

    // Add a fresh tag and note update AFTER the WAL read mark so they reside
    // exclusively inside the uncheckpointed `-wal` sidecar file.
    let wal_tag = source
        .create_tag(&CreateTagInput {
            name: "WalUncheckpointed".to_string(),
        })
        .expect("create WAL-only tag");
    source
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: demo_identity.clone(),
            tag_id: wal_tag.tag_id,
        })
        .expect("attach WAL-only tag");
    source
        .set_trade_note(&SetTradeNoteInput {
            expected_identity: demo_identity.clone(),
            body: "Updated inside uncheckpointed WAL frame before backup.".to_string(),
        })
        .expect("update note in WAL");

    let wal_path = PathBuf::from(format!("{}-wal", source_db.display()));
    assert!(
        fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0) > 0,
        "expected uncheckpointed WAL frames to exist during backup"
    );

    // Take WAL-compatible backup while WAL frames are uncheckpointed.
    let backup_dir = TempDir::new().expect("portable backup dir");
    let backup_path = backup_dir.path().join("portable-journal-backup.sqlite3");
    let backup_record = source
        .create_backup_to_path(&backup_path)
        .expect("create WAL-compatible backup");
    drop(reader_conn);

    assert_eq!(backup_record.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(backup_record.account_count, 2);
    assert_eq!(backup_record.instrument_count, 2);
    assert_eq!(backup_record.fill_count, 5);
    assert_eq!(backup_record.trade_count, 3);
    assert_eq!(backup_record.open_position_count, 1);
    assert_eq!(backup_record.tag_count, 3);
    assert_eq!(backup_record.note_count, 2);
    assert!(
        !wal_sidecars_exist(&backup_path),
        "standalone backup file must not leave WAL or journal sidecars"
    );

    // Verify raw SQLite metadata embedded inside the backup file itself.
    {
        let raw = Connection::open_with_flags(&backup_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open backup readonly");
        let app_id: i32 = raw
            .query_row("PRAGMA application_id;", [], |row| row.get(0))
            .expect("app_id");
        let user_version: i64 = raw
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .expect("user_version");
        let journal_mode: String = raw
            .query_row("PRAGMA journal_mode;", [], |row| row.get(0))
            .expect("journal_mode");
        assert_eq!(app_id, FILLJOURNAL_APPLICATION_ID);
        assert_eq!(user_version, i64::from(CURRENT_SCHEMA_VERSION));
        assert_eq!(journal_mode.to_ascii_lowercase(), "delete");
    }

    let source_fingerprint = source
        .database_state_fingerprint()
        .expect("source fingerprint");
    assert_eq!(backup_record.database_state_fingerprint, source_fingerprint);

    // Restore into a completely empty profile directory.
    let empty_profile_dir = TempDir::new().expect("empty profile dir");
    let empty_db = temp_db_path(&empty_profile_dir);
    let mut restored_store = JournalStore::open(&empty_db).expect("open empty profile");
    assert_eq!(
        restored_store
            .journal_info()
            .expect("empty info")
            .trade_count,
        0
    );

    let inspection = restored_store
        .inspect_backup_file(&backup_path, &BackupRestoreOptions::default())
        .expect("inspect portable backup");
    assert_eq!(inspection.schema_version, CURRENT_SCHEMA_VERSION);
    assert!(!inspection.will_upgrade_schema);
    assert_eq!(inspection.sha256, backup_record.sha256);
    assert_eq!(inspection.tag_count, 3);
    assert_eq!(inspection.note_count, 2);

    let restore_res = restored_store
        .restore_from_path(
            &backup_path,
            &BackupRestoreOptions {
                max_file_bytes: None,
                expected_sha256: Some(inspection.sha256.clone()),
            },
        )
        .expect("restore into empty profile");
    assert_eq!(
        restore_res.restored_from_schema_version,
        CURRENT_SCHEMA_VERSION
    );
    assert_eq!(restore_res.active_schema_version, CURRENT_SCHEMA_VERSION);
    assert!(!restore_res.upgraded_during_restore);
    assert_eq!(restore_res.database_state_fingerprint, source_fingerprint);
    assert_eq!(
        restore_res.pre_restore_backup.reason,
        BackupReason::PreRestore
    );
    assert_eq!(restore_res.pre_restore_backup.trade_count, 0);

    // Compare every persisted dataset between source and restored empty profile.
    assert_eq!(
        restored_store
            .database_state_fingerprint()
            .expect("restored fingerprint"),
        source_fingerprint
    );
    assert_eq!(
        restored_store.journal_info().expect("restored info"),
        source.journal_info().expect("source info")
    );
    assert_eq!(
        restored_store
            .list_accounts(true)
            .expect("restored accounts"),
        source.list_accounts(true).expect("source accounts")
    );
    assert_eq!(
        restored_store
            .list_instruments()
            .expect("restored instruments"),
        source.list_instruments().expect("source instruments")
    );
    assert_eq!(
        restored_store
            .list_fills(None, None)
            .expect("restored fills"),
        source.list_fills(None, None).expect("source fills")
    );
    assert_eq!(
        restored_store
            .list_trade_risks(None)
            .expect("restored risks"),
        source.list_trade_risks(None).expect("source risks")
    );
    assert_eq!(
        restored_store.list_trades(None).expect("restored trades"),
        source.list_trades(None).expect("source trades")
    );
    assert_eq!(
        restored_store
            .list_positions(None)
            .expect("restored positions"),
        source.list_positions(None).expect("source positions")
    );
    assert_eq!(
        restored_store
            .list_import_mappings()
            .expect("restored mappings"),
        source.list_import_mappings().expect("source mappings")
    );
    assert_eq!(
        restored_store
            .list_import_batches(true)
            .expect("restored batches"),
        source.list_import_batches(true).expect("source batches")
    );
    assert_eq!(
        restored_store.list_tags().expect("restored tags"),
        source.list_tags().expect("source tags")
    );
    assert_eq!(
        restored_store
            .get_trade_annotations(&live_identity)
            .expect("restored live annotations"),
        source
            .get_trade_annotations(&live_identity)
            .expect("source live annotations")
    );
    let restored_demo_ann = restored_store
        .get_trade_annotations(&demo_identity)
        .expect("restored demo annotations")
        .expect("demo annotations present");
    assert_eq!(
        restored_demo_ann,
        source
            .get_trade_annotations(&demo_identity)
            .expect("source demo annotations")
            .expect("source demo annotations present")
    );
    assert!(
        restored_demo_ann
            .tags
            .iter()
            .any(|t| t.name == "WalUncheckpointed"),
        "WAL-only tag must survive backup and restore"
    );
    assert_eq!(
        restored_demo_ann.note.as_ref().expect("demo note").body,
        "Updated inside uncheckpointed WAL frame before backup."
    );
    assert_eq!(
        restored_store
            .query_report(&TradeReportQuery::default())
            .expect("restored report"),
        source
            .query_report(&TradeReportQuery::default())
            .expect("source report")
    );
    assert_eq!(
        restored_store
            .recalculate_all()
            .expect("recalculate restored"),
        source.recalculate_all().expect("recalculate source")
    );
    restored_store
        .integrity_check()
        .expect("restored integrity check passes");

    // Verify every decimal column in the restored SQLite DB remains TEXT, never REAL.
    drop(restored_store);
    let raw_restored = Connection::open_with_flags(&empty_db, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open raw restored");
    let price_type: String = raw_restored
        .query_row(
            "SELECT typeof(price) FROM fills WHERE fill_id = 'MAN-1';",
            [],
            |row| row.get(0),
        )
        .expect("typeof price");
    let pnl_type: String = raw_restored
        .query_row(
            "SELECT typeof(realized_gross_pnl) FROM trades WHERE opening_fill_id = 'IMP-1';",
            [],
            |row| row.get(0),
        )
        .expect("typeof realized_gross_pnl");
    assert_eq!(price_type, "text");
    assert_eq!(pnl_type, "text");
}

#[test]
fn automatic_backup_before_restore_allows_reverting_to_previous_database() {
    let dir_a = TempDir::new().expect("dir A");
    let mut store_a = JournalStore::open(temp_db_path(&dir_a)).expect("open A");
    let (live_a, _) = seed_rich_synthetic_journal(&mut store_a);
    let fp_a = store_a.database_state_fingerprint().expect("fp A");

    let dir_b = TempDir::new().expect("dir B");
    let mut store_b = JournalStore::open(temp_db_path(&dir_b)).expect("open B");
    store_b
        .create_account(&CreateAccountInput {
            account_id: "ALT-Z".to_string(),
            display_name: "Alternate Profile".to_string(),
            account_kind: AccountKind::Paper,
            base_currency: "EUR".to_string(),
            broker: None,
            notes: None,
        })
        .expect("create ALT-Z");
    let fp_b = store_b.database_state_fingerprint().expect("fp B");
    assert_ne!(fp_a, fp_b);

    let backup_b = store_b
        .create_managed_backup_with_bytes(None)
        .expect("backup B");

    // Restore B into A -> automatic backup of A is saved first.
    let restore_b_into_a = store_a
        .restore_from_bytes(
            &backup_b.backup.backup_id,
            &backup_b.bytes,
            &BackupRestoreOptions::default(),
        )
        .expect("restore B into A");
    assert_eq!(restore_b_into_a.database_state_fingerprint, fp_b);
    assert_eq!(
        restore_b_into_a.pre_restore_backup.reason,
        BackupReason::PreRestore
    );
    assert_eq!(
        restore_b_into_a
            .pre_restore_backup
            .database_state_fingerprint,
        fp_a
    );
    assert_eq!(
        store_a.list_accounts(true).expect("accounts after B").len(),
        1
    );
    assert_eq!(
        store_a.list_accounts(true).expect("accounts")[0].account_id,
        "ALT-Z"
    );

    // Revert A by restoring the automatic pre-restore backup!
    let pre_restore_id = restore_b_into_a.pre_restore_backup.backup_id.clone();
    let revert_res = store_a
        .restore_managed_backup(&pre_restore_id, &BackupRestoreOptions::default())
        .expect("revert to automatic pre-restore backup");
    assert_eq!(revert_res.database_state_fingerprint, fp_a);
    assert!(
        store_a
            .get_trade_annotations(&live_a)
            .expect("annotations after revert")
            .expect("live_a restored")
            .note
            .is_some(),
        "original note must be restored when reverting via pre-restore backup"
    );
    assert_eq!(
        store_a
            .list_managed_backups()
            .expect("managed backups")
            .len(),
        2
    );
}

#[test]
fn automatic_backup_is_taken_before_schema_upgrade_and_preserves_pre_upgrade_version() {
    let temp_dir = TempDir::new().expect("temp dir");
    let db_path = temp_db_path(&temp_dir);

    // Create an authentic v1 database with synthetic data.
    let v1_fp = {
        let mut store_v1 = JournalStore::open_with_migrations(&db_path, &BUILTIN_MIGRATIONS[..1])
            .expect("open v1");
        assert_eq!(store_v1.schema_version(), 1);
        assert!(store_v1.last_automatic_backup().is_none());

        store_v1
            .create_account(&CreateAccountInput {
                account_id: "DEMO-V1".to_string(),
                display_name: "Demo V1".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            })
            .expect("create v1 account");
        store_v1
            .create_instrument(&CreateInstrumentInput {
                symbol: "SYN-IDX".to_string(),
                root_symbol: Some("SYN-IDX".to_string()),
                name: "Synthetic Index".to_string(),
                asset_class: AssetClass::Future,
                currency: "USD".to_string(),
                multiplier: "5".to_string(),
                tick_size: Some("0.25".to_string()),
            })
            .expect("create v1 instrument");
        store_v1
            .insert_fills(&[NewFillInput {
                fill_id: "V1-F1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-V1".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "4200".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            }])
            .expect("insert v1 fill");
        store_v1.recalculate_all().expect("recalc v1");
        store_v1.database_state_fingerprint().expect("v1 fp")
    };

    // Opening with full built-in migrations must take an automatic backup BEFORE upgrading v1 -> v4.
    let upgraded = JournalStore::open(&db_path).expect("upgrade v1 -> current");
    assert_eq!(upgraded.schema_version(), CURRENT_SCHEMA_VERSION);
    let pre_upgrade = upgraded
        .last_automatic_backup()
        .expect("automatic pre-upgrade backup must be recorded");
    assert_eq!(
        pre_upgrade.reason,
        BackupReason::PreSchemaUpgrade {
            from_version: 1,
            to_version: CURRENT_SCHEMA_VERSION,
        }
    );
    assert_eq!(pre_upgrade.schema_version, 1);
    assert_eq!(pre_upgrade.database_state_fingerprint, v1_fp);
    assert_eq!(pre_upgrade.account_count, 1);
    assert_eq!(pre_upgrade.fill_count, 1);

    // Inspect the actual pre-upgrade backup file on disk.
    let pre_upgrade_path = upgraded.backups_dir().join(&pre_upgrade.backup_id);
    assert!(pre_upgrade_path.exists());
    {
        let raw = Connection::open_with_flags(&pre_upgrade_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open pre-upgrade backup readonly");
        let uv: i64 = raw
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .expect("user_version");
        let app_id: i32 = raw
            .query_row("PRAGMA application_id;", [], |row| row.get(0))
            .expect("application_id");
        assert_eq!(uv, 1);
        assert_eq!(app_id, FILLJOURNAL_APPLICATION_ID);
    }
    drop(upgraded);

    // Reopening at current schema must NOT take a spurious duplicate automatic backup.
    let reopened = JournalStore::open(&db_path).expect("idempotent reopen");
    assert!(reopened.last_automatic_backup().is_none());
    assert_eq!(
        reopened
            .list_managed_backups()
            .expect("list managed backups")
            .len(),
        1
    );
    drop(reopened);

    // Attempting a failing upgrade v4 -> v5 STILL captures an automatic v4 pre-upgrade backup
    // before the migration executes and rolls back cleanly.
    let mut with_failing_v5 = BUILTIN_MIGRATIONS.to_vec();
    with_failing_v5.push(Migration {
        version: CURRENT_SCHEMA_VERSION + 1,
        name: "failing_synthetic_v5",
        sql: "CREATE TABLE partial_v5 (id INTEGER PRIMARY KEY) STRICT; INVALID SQL;",
    });
    let err = JournalStore::open_with_migrations(&db_path, &with_failing_v5)
        .expect_err("failing v5 must fail");
    assert!(matches!(err, StorageError::MigrationFailed { .. }));

    let after_failed = JournalStore::open(&db_path).expect("reopen after failed v5");
    assert_eq!(after_failed.schema_version(), CURRENT_SCHEMA_VERSION);
    let backups = after_failed
        .list_managed_backups()
        .expect("list backups after failed v5");
    assert_eq!(backups.len(), 2);
    assert!(backups.iter().any(|b| b.reason
        == BackupReason::PreSchemaUpgrade {
            from_version: CURRENT_SCHEMA_VERSION,
            to_version: CURRENT_SCHEMA_VERSION + 1,
        }));
}

#[test]
fn restore_older_schema_backup_upgrades_staged_copy_without_mutating_backup_file() {
    let v3_dir = TempDir::new().expect("v3 dir");
    let v3_db = temp_db_path(&v3_dir);
    let backup_path = v3_dir.path().join("legacy-v3-backup.sqlite3");

    {
        let mut store_v3 =
            JournalStore::open_with_migrations(&v3_db, &BUILTIN_MIGRATIONS[..3]).expect("open v3");
        assert_eq!(store_v3.schema_version(), 3);
        store_v3
            .create_account(&CreateAccountInput {
                account_id: "DEMO-V3".to_string(),
                display_name: "Demo V3".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            })
            .expect("create v3 account");
        store_v3
            .create_instrument(&CreateInstrumentInput {
                symbol: "SYN-IDX".to_string(),
                root_symbol: Some("SYN-IDX".to_string()),
                name: "Synthetic Index".to_string(),
                asset_class: AssetClass::Future,
                currency: "USD".to_string(),
                multiplier: "5".to_string(),
                tick_size: Some("0.25".to_string()),
            })
            .expect("create v3 instrument");
        store_v3
            .insert_fills(&[
                NewFillInput {
                    fill_id: "V3-1".to_string(),
                    order_id: None,
                    sequence: Some(1),
                    timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                    account_id: "DEMO-V3".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Buy,
                    quantity: "1".to_string(),
                    price: "4200".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
                NewFillInput {
                    fill_id: "V3-2".to_string(),
                    order_id: None,
                    sequence: Some(2),
                    timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                    account_id: "DEMO-V3".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Sell,
                    quantity: "1".to_string(),
                    price: "4202".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
            ])
            .expect("insert v3 fills");
        store_v3.recalculate_all().expect("recalc v3");
        let rec = store_v3
            .create_backup_to_path(&backup_path)
            .expect("create v3 backup");
        assert_eq!(rec.schema_version, 3);
    }

    let backup_sha_before = file_sha256(&backup_path);
    let target_dir = TempDir::new().expect("target dir");
    let mut target = JournalStore::open(temp_db_path(&target_dir)).expect("open v4 empty target");

    let inspection = target
        .inspect_backup_file(&backup_path, &BackupRestoreOptions::default())
        .expect("inspect v3 backup");
    assert_eq!(inspection.schema_version, 3);
    assert!(inspection.will_upgrade_schema);
    assert_eq!(inspection.trade_count, 1);

    let restored = target
        .restore_from_path(&backup_path, &BackupRestoreOptions::default())
        .expect("restore v3 backup into v4");
    assert_eq!(restored.restored_from_schema_version, 3);
    assert_eq!(restored.active_schema_version, CURRENT_SCHEMA_VERSION);
    assert!(restored.upgraded_during_restore);
    assert_eq!(restored.journal_info.trade_count, 1);

    // Original v3 backup file on disk must remain byte-for-byte unmodified!
    assert_eq!(file_sha256(&backup_path), backup_sha_before);
    assert!(!wal_sidecars_exist(&backup_path));

    // Restored v4 database supports tags immediately.
    let tag = target
        .create_tag(&CreateTagInput {
            name: "UpgradedOk".to_string(),
        })
        .expect("create tag after v3 restore");
    assert_eq!(tag.name, "UpgradedOk");
}

#[test]
fn rejected_corrupted_wrong_type_foreign_newer_schema_tampered_and_oversized_files_leave_database_unchanged(
) {
    let live_dir = TempDir::new().expect("live dir");
    let mut live = JournalStore::open(temp_db_path(&live_dir)).expect("open live db");
    let (live_identity, _) = seed_rich_synthetic_journal(&mut live);
    let baseline_fp = live.database_state_fingerprint().expect("baseline fp");
    let baseline_ann = live
        .get_trade_annotations(&live_identity)
        .expect("baseline annotations");

    let scratch = TempDir::new().expect("scratch dir");

    // Helper verifying live DB was never changed and no spurious pre-restore backup was taken.
    let assert_live_untouched = |store: &JournalStore, label: &str| {
        assert_eq!(
            store.database_state_fingerprint().expect("fp"),
            baseline_fp,
            "live DB changed after rejected case: {label}"
        );
        assert_eq!(
            store
                .get_trade_annotations(&live_identity)
                .expect("annotations"),
            baseline_ann,
            "annotations changed after rejected case: {label}"
        );
        assert!(
            store.list_managed_backups().expect("backups").is_empty(),
            "rejected case '{label}' must not create a spurious pre-restore backup"
        );
    };

    // 1. Empty 0-byte file
    let empty_path = scratch.path().join("empty.sqlite3");
    fs::write(&empty_path, b"").expect("write empty");
    let err = live
        .restore_from_path(&empty_path, &BackupRestoreOptions::default())
        .expect_err("0-byte file rejected");
    assert_eq!(err.code(), "INVALID_BACKUP_FILE");
    assert_live_untouched(&live, "empty");

    // 2. Wrong file types: plain text, CSV, JSON, PNG magic, random binary
    for (name, content) in [
        ("plain.txt", b"hello synthetic world".as_slice()),
        ("export.csv", b"trade_id,account_id\nT1,DEMO-A\n".as_slice()),
        ("data.json", b"{\"accounts\":[]}".as_slice()),
        (
            "image.png",
            &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13],
        ),
        ("garbage.bin", &[0xFF_u8; 256]),
    ] {
        let path = scratch.path().join(name);
        fs::write(&path, content).expect("write wrong type");
        let err = live
            .restore_from_path(&path, &BackupRestoreOptions::default())
            .expect_err("wrong type must be rejected");
        assert_eq!(err.code(), "INVALID_BACKUP_FILE", "case={name}");
        assert_live_untouched(&live, name);
    }

    // 3. Create a valid baseline backup copy to derive corruption / tampering cases from.
    let valid_backup = scratch.path().join("valid-baseline.sqlite3");
    live.create_backup_to_path(&valid_backup)
        .expect("create baseline backup");
    let valid_bytes = fs::read(&valid_backup).expect("read valid bytes");

    // 3a. Truncated SQLite file (valid 16-byte magic header, truncated mid-file)
    let truncated_path = scratch.path().join("truncated.sqlite3");
    fs::write(&truncated_path, &valid_bytes[..512]).expect("write truncated");
    let err = live
        .restore_from_path(&truncated_path, &BackupRestoreOptions::default())
        .expect_err("truncated sqlite must be rejected");
    assert!(
        matches!(
            err.code(),
            "INVALID_BACKUP_FILE"
                | "INTEGRITY_CHECK_FAILED"
                | "SQLITE_ERROR"
                | "UNRECOGNIZED_DATABASE"
        ),
        "unexpected error code for truncated sqlite: {}",
        err.code()
    );
    assert_live_untouched(&live, "truncated");

    // 3b. Corrupted B-tree bytes inside valid-length SQLite file
    let mut corrupted_bytes = valid_bytes.clone();
    assert!(corrupted_bytes.len() > 8192);
    for byte in &mut corrupted_bytes[4096..8192] {
        *byte ^= 0xA5;
    }
    let corrupted_path = scratch.path().join("corrupted-pages.sqlite3");
    fs::write(&corrupted_path, &corrupted_bytes).expect("write corrupted pages");
    let err = live
        .restore_from_path(&corrupted_path, &BackupRestoreOptions::default())
        .expect_err("corrupted sqlite pages must be rejected");
    assert!(
        matches!(
            err.code(),
            "INTEGRITY_CHECK_FAILED" | "SQLITE_ERROR" | "INVALID_BACKUP_FILE"
        ),
        "unexpected error code for corrupted pages: {}",
        err.code()
    );
    assert_live_untouched(&live, "corrupted-pages");

    // 4. Foreign SQLite database (no application_id) -> UNRECOGNIZED_DATABASE and untouched byte-for-byte!
    let foreign_db = scratch.path().join("foreign-app.sqlite3");
    {
        let conn = Connection::open(&foreign_db).expect("create foreign db");
        conn.execute_batch(
            "PRAGMA journal_mode = DELETE;
             CREATE TABLE external_items (id INTEGER PRIMARY KEY, label TEXT NOT NULL);
             INSERT INTO external_items VALUES (1, 'do-not-modify');",
        )
        .expect("seed foreign db");
    }
    let foreign_sha_before = file_sha256(&foreign_db);
    let err = live
        .restore_from_path(&foreign_db, &BackupRestoreOptions::default())
        .expect_err("foreign sqlite DB must be rejected");
    assert_eq!(err.code(), "UNRECOGNIZED_DATABASE");
    assert_eq!(
        file_sha256(&foreign_db),
        foreign_sha_before,
        "foreign SQLite DB must not be modified"
    );
    assert!(!wal_sidecars_exist(&foreign_db));
    assert_live_untouched(&live, "foreign-db");

    // 4b. Foreign SQLite database with different nonzero application_id and WAL mode -> untouched!
    let foreign_wal_db = scratch.path().join("foreign-wal.sqlite3");
    {
        let conn = Connection::open(&foreign_wal_db).expect("create foreign WAL db");
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA application_id = 305419896;
             CREATE TABLE other_app (v TEXT);
             INSERT INTO other_app VALUES ('untouched');",
        )
        .expect("seed foreign WAL db");
    }
    let foreign_wal_sha_before = file_sha256(&foreign_wal_db);
    assert!(!wal_sidecars_exist(&foreign_wal_db));
    let err = live
        .restore_from_path(&foreign_wal_db, &BackupRestoreOptions::default())
        .expect_err("foreign WAL sqlite DB must be rejected");
    assert_eq!(err.code(), "UNRECOGNIZED_DATABASE");
    assert_eq!(file_sha256(&foreign_wal_db), foreign_wal_sha_before);
    assert!(!wal_sidecars_exist(&foreign_wal_db));
    assert_live_untouched(&live, "foreign-wal-db");

    // 5. Future / newer schema version database -> UNSUPPORTED_NEWER_SCHEMA_VERSION, untouched!
    let future_db = scratch.path().join("future-v99.sqlite3");
    {
        let conn = Connection::open(&future_db).expect("create future db");
        conn.execute_batch(&format!(
            "PRAGMA journal_mode = DELETE;
             PRAGMA application_id = {FILLJOURNAL_APPLICATION_ID};
             PRAGMA user_version = 99;
             CREATE TABLE future_v99 (id INTEGER PRIMARY KEY) STRICT;"
        ))
        .expect("seed future db");
    }
    let future_sha_before = file_sha256(&future_db);
    let err = live
        .restore_from_path(&future_db, &BackupRestoreOptions::default())
        .expect_err("future schema version must be rejected");
    assert_eq!(err.code(), "UNSUPPORTED_NEWER_SCHEMA_VERSION");
    assert_eq!(file_sha256(&future_db), future_sha_before);
    assert!(!wal_sidecars_exist(&future_db));
    assert_live_untouched(&live, "future-v99");

    // 6. Tampered schema_migrations checksum -> MIGRATION_CHECKSUM_MISMATCH
    let bad_checksum_db = scratch.path().join("tampered-checksum.sqlite3");
    fs::copy(&valid_backup, &bad_checksum_db).expect("copy backup");
    {
        let conn = Connection::open(&bad_checksum_db).expect("open tampered copy");
        conn.execute(
            "UPDATE schema_migrations SET checksum = '0000000000000000000000000000000000000000000000000000000000000000' WHERE version = 1;",
            [],
        )
        .expect("tamper checksum");
    }
    let err = live
        .restore_from_path(&bad_checksum_db, &BackupRestoreOptions::default())
        .expect_err("tampered checksum must be rejected");
    assert_eq!(err.code(), "MIGRATION_CHECKSUM_MISMATCH");
    assert_live_untouched(&live, "tampered-checksum");

    // 7. Tampered FillJournal DB with missing table (DROP TABLE trade_notes) -> BACKUP_SCHEMA_MISMATCH
    let missing_table_db = scratch.path().join("missing-table.sqlite3");
    fs::copy(&valid_backup, &missing_table_db).expect("copy backup");
    {
        let conn = Connection::open(&missing_table_db).expect("open missing-table copy");
        conn.execute_batch("DROP TABLE trade_notes;")
            .expect("drop trade_notes");
    }
    let err = live
        .restore_from_path(&missing_table_db, &BackupRestoreOptions::default())
        .expect_err("missing table must be rejected");
    assert_eq!(err.code(), "BACKUP_SCHEMA_MISMATCH");
    assert_live_untouched(&live, "missing-table");

    // 8. Tampered FillJournal DB with injected TRIGGER -> BACKUP_SCHEMA_MISMATCH
    let trigger_db = scratch.path().join("injected-trigger.sqlite3");
    fs::copy(&valid_backup, &trigger_db).expect("copy backup");
    {
        let conn = Connection::open(&trigger_db).expect("open trigger copy");
        conn.execute_batch(
            "CREATE TRIGGER sneaky_trigger AFTER INSERT ON accounts BEGIN SELECT 1; END;",
        )
        .expect("inject trigger");
    }
    let err = live
        .restore_from_path(&trigger_db, &BackupRestoreOptions::default())
        .expect_err("injected trigger must be rejected");
    assert_eq!(err.code(), "BACKUP_SCHEMA_MISMATCH");
    assert_live_untouched(&live, "injected-trigger");

    // 9. Tampered FillJournal DB with REAL column -> BACKUP_SCHEMA_MISMATCH
    let real_col_db = scratch.path().join("real-column.sqlite3");
    fs::copy(&valid_backup, &real_col_db).expect("copy backup");
    {
        let conn = Connection::open(&real_col_db).expect("open real-col copy");
        conn.execute_batch("ALTER TABLE accounts ADD COLUMN bad_float REAL;")
            .expect("add REAL column");
    }
    let err = live
        .restore_from_path(&real_col_db, &BackupRestoreOptions::default())
        .expect_err("REAL column must be rejected");
    assert_eq!(err.code(), "BACKUP_SCHEMA_MISMATCH");
    assert_live_untouched(&live, "real-column");

    // 10. Tampered FillJournal DB with foreign key violation -> FOREIGN_KEY_VIOLATION
    let fk_bad_db = scratch.path().join("fk-violation.sqlite3");
    fs::copy(&valid_backup, &fk_bad_db).expect("copy backup");
    {
        let conn = Connection::open(&fk_bad_db).expect("open fk copy");
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO trade_tags (account_id, contract, opening_fill_id, tag_id, attached_at_utc)
             VALUES ('GHOST-ACC', 'SYN-IDX', 'NO-FILL', 99999, '2026-01-05T14:30:00Z');",
        )
        .expect("insert broken FK row");
    }
    let err = live
        .restore_from_path(&fk_bad_db, &BackupRestoreOptions::default())
        .expect_err("foreign key violation must be rejected");
    assert_eq!(err.code(), "FOREIGN_KEY_VIOLATION");
    assert_live_untouched(&live, "fk-violation");

    // 11. Oversized backup file (both custom limit and default 100 MiB limit) -> BACKUP_FILE_TOO_LARGE
    let err = live
        .restore_from_path(
            &valid_backup,
            &BackupRestoreOptions {
                max_file_bytes: Some(1024),
                expected_sha256: None,
            },
        )
        .expect_err("backup larger than custom max_file_bytes must be rejected");
    assert_eq!(err.code(), "BACKUP_FILE_TOO_LARGE");
    assert_live_untouched(&live, "oversized-custom-limit");

    // Create a file exceeding DEFAULT_MAX_BACKUP_BYTES (100 MiB + 1 byte) using Seek
    // so it takes negligible time and zero 100 MiB RAM allocation.
    let huge_path = scratch.path().join("oversized-default.sqlite3");
    {
        let mut f = File::create(&huge_path).expect("create huge file");
        f.write_all(b"SQLite format 3\0").expect("write magic");
        f.seek(SeekFrom::Start(DEFAULT_MAX_BACKUP_BYTES))
            .expect("seek past default limit");
        f.write_all(&[0_u8]).expect("write final byte");
    }
    let err = live
        .restore_from_path(&huge_path, &BackupRestoreOptions::default())
        .expect_err("backup exceeding default 100 MiB limit must be rejected");
    assert_eq!(err.code(), "BACKUP_FILE_TOO_LARGE");
    assert_live_untouched(&live, "oversized-default-limit");

    // 12. Oversized CSV import is also strictly limited.
    let csv_err = live
        .preview_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "oversized.csv",
                bytes: &vec![b'a'; 2048],
            },
            "generic-executions-iso",
            &ImportPreviewOptions {
                max_file_bytes: Some(512),
                ..Default::default()
            },
        )
        .expect_err("oversized CSV import must be rejected");
    assert!(matches!(
        csv_err,
        StorageError::Import(ImportError::FileTooLarge {
            actual_bytes: 2048,
            max_bytes: 512,
        })
    ));
    assert_live_untouched(&live, "oversized-csv");

    // 13. Path traversal on managed backup IDs is rejected.
    for bad_id in [
        "../filljournal.sqlite3",
        "..\\filljournal.sqlite3",
        "/etc/passwd.sqlite3",
        "nested/backup.sqlite3",
        ".hidden.sqlite3",
        "backup.txt",
    ] {
        let err = live
            .restore_managed_backup(bad_id, &BackupRestoreOptions::default())
            .expect_err("invalid managed backup id rejected");
        assert_eq!(err.code(), "INVALID_BACKUP_ID", "bad_id={bad_id}");
    }
    assert_live_untouched(&live, "invalid-managed-id");

    // 14. Symlink inside backups/ escaping directory is rejected on Unix.
    #[cfg(unix)]
    {
        fs::create_dir_all(live.backups_dir()).expect("create backups dir");
        let symlink_path = live.backups_dir().join("escaped-link.sqlite3");
        std::os::unix::fs::symlink(&valid_backup, &symlink_path).expect("create symlink");
        let err = live
            .restore_managed_backup("escaped-link.sqlite3", &BackupRestoreOptions::default())
            .expect_err("symlink inside managed backups dir must be rejected");
        assert_eq!(err.code(), "INVALID_BACKUP_ID");
        let _ = fs::remove_file(&symlink_path);
        assert_live_untouched(&live, "symlink-escape");
    }
}

#[test]
fn csv_export_neutralizes_spreadsheet_formulas_preserves_exact_decimals_and_matches_filters() {
    let temp_dir = TempDir::new().expect("temp dir");
    let db_path = temp_db_path(&temp_dir);
    let mut store = JournalStore::open(&db_path).expect("open store");

    // Include an account ID starting with '@' and another normal account.
    store
        .create_account(&CreateAccountInput {
            account_id: "@SYN-ACCT".to_string(),
            display_name: "Formula Account".to_string(),
            account_kind: AccountKind::Demo,
            base_currency: "USD".to_string(),
            broker: None,
            notes: None,
        })
        .expect("create @SYN-ACCT");
    store
        .create_account(&CreateAccountInput {
            account_id: "DEMO-CLEAN".to_string(),
            display_name: "Clean Account".to_string(),
            account_kind: AccountKind::Paper,
            base_currency: "USD".to_string(),
            broker: None,
            notes: None,
        })
        .expect("create DEMO-CLEAN");

    store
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

    store
        .insert_fills(&[
            // Winning trade with high-precision exact decimal price and known costs.
            NewFillInput {
                fill_id: "+FILL-WIN-1".to_string(),
                order_id: Some("=ORD-1".to_string()),
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "@SYN-ACCT".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "2".to_string(),
                price: "4200.1234567891".to_string(),
                commission: Some("1.25".to_string()),
                fee: Some("0.50".to_string()),
            },
            NewFillInput {
                fill_id: "-FILL-WIN-2".to_string(),
                order_id: Some("@ORD-2".to_string()),
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:40:00Z".to_string(),
                account_id: "@SYN-ACCT".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Sell,
                quantity: "2".to_string(),
                price: "4204.1234567891".to_string(),
                commission: Some("1.25".to_string()),
                fee: Some("0.50".to_string()),
            },
            // Losing trade (negative gross/net P&L and negative R) on DEMO-CLEAN.
            NewFillInput {
                fill_id: "CLEAN-1".to_string(),
                order_id: Some("C-1".to_string()),
                sequence: Some(1),
                timestamp_utc: "2026-01-06T14:00:00Z".to_string(),
                account_id: "DEMO-CLEAN".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "4200.00".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            NewFillInput {
                fill_id: "CLEAN-2".to_string(),
                order_id: Some("C-2".to_string()),
                sequence: Some(2),
                timestamp_utc: "2026-01-06T14:15:00Z".to_string(),
                account_id: "DEMO-CLEAN".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "4192.00".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
        ])
        .expect("insert fills");

    let calc = store.recalculate_all().expect("recalculate");
    let win_trade = calc
        .trades
        .iter()
        .find(|t| t.account_id == "@SYN-ACCT")
        .expect("win trade");
    let loss_trade = calc
        .trades
        .iter()
        .find(|t| t.account_id == "DEMO-CLEAN")
        .expect("loss trade");
    assert_eq!(loss_trade.realized_gross_pnl, Decimal::new(-40, 0));
    assert_eq!(
        loss_trade.realized_net_pnl,
        MonetaryAmount::Known(Decimal::new(-43, 0))
    );

    let win_id = TradeIdentity::from_trade(win_trade).expect("win id");
    let loss_id = TradeIdentity::from_trade(loss_trade).expect("loss id");
    store
        .upsert_trade_risk(&TradeRiskInput {
            expected_identity: loss_id.clone(),
            initial_risk: Some("43".to_string()),
        })
        .expect("set loss risk");

    let formula_tag = store
        .create_tag(&CreateTagInput {
            name: "=HYPERLINK(\"https://example.test\",\"click\")".to_string(),
        })
        .expect("create formula tag");
    store
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: win_id.clone(),
            tag_id: formula_tag.tag_id,
        })
        .expect("attach formula tag");
    store
        .set_trade_note(&SetTradeNoteInput {
            expected_identity: win_id.clone(),
            body: "=cmd|'/C calc'!A0, \"quoted\"".to_string(),
        })
        .expect("set formula note on win");
    store
        .set_trade_note(&SetTradeNoteInput {
            expected_identity: loss_id.clone(),
            body: "\t=1+1\nLine two".to_string(),
        })
        .expect("set tab-prefixed formula note on loss");

    let changes_before = store.total_changes();
    let exported = store
        .export_csv(&CsvExportQuery::default())
        .expect("export trades csv");
    assert_eq!(
        store.total_changes(),
        changes_before,
        "CSV export must be strictly read-only"
    );
    assert_eq!(exported.dataset, CsvExportDataset::Trades);
    assert_eq!(exported.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(exported.row_count, 2);
    assert!(exported.sanitized_cell_count >= 5);
    assert!(exported.suggested_file_name.ends_with(".csv"));

    // Parse exported CSV back with RFC 4180 csv::Reader and inspect every column!
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .from_reader(exported.csv_content.as_bytes());
    let headers: Vec<String> = reader
        .headers()
        .expect("headers")
        .iter()
        .map(str::to_string)
        .collect();
    let col_idx = |name: &str| {
        headers
            .iter()
            .position(|h| h == name)
            .unwrap_or_else(|| panic!("missing header '{name}'"))
    };

    let records: Vec<csv::StringRecord> = reader
        .records()
        .map(|r| r.expect("valid csv record"))
        .collect();
    assert_eq!(records.len(), 2);

    // Default sort is openedAt desc -> loss_trade (Jan 6) first, win_trade (Jan 5) second.
    let loss_row = &records[0];
    let win_row = &records[1];

    // Formula payloads in account_id, trade_id, opening_fill_id, tags, and note MUST start with '\''!
    assert_eq!(win_row.get(col_idx("account_id")), Some("'@SYN-ACCT"));
    assert!(win_row
        .get(col_idx("trade_id"))
        .expect("trade_id")
        .starts_with("'@SYN-ACCT"));
    assert_eq!(
        win_row.get(col_idx("opening_fill_id")),
        Some("'+FILL-WIN-1")
    );
    assert_eq!(
        win_row.get(col_idx("tags")),
        Some("'=HYPERLINK(\"https://example.test\",\"click\")")
    );
    assert_eq!(
        win_row.get(col_idx("note")),
        Some("'=cmd|'/C calc'!A0, \"quoted\"")
    );
    assert_eq!(loss_row.get(col_idx("note")), Some("'\t=1+1\nLine two"));

    // Exact base-10 TEXT decimals & strict negative numeric literals are preserved verbatim.
    assert_eq!(
        win_row.get(col_idx("average_entry_price")),
        Some("4200.1234567891")
    );
    assert_eq!(loss_row.get(col_idx("realized_gross_pnl")), Some("-40"));
    assert_eq!(loss_row.get(col_idx("realized_net_pnl")), Some("-43"));
    assert_eq!(loss_row.get(col_idx("r_multiple")), Some("-1"));

    // Filtered Trades CSV export matches Trade Log query count exactly.
    let filtered_query = CsvExportQuery {
        dataset: CsvExportDataset::Trades,
        tag_ids: vec![formula_tag.tag_id],
        ..Default::default()
    };
    let filtered_export = store
        .export_csv(&filtered_query)
        .expect("filtered trades csv");
    let log_page = store
        .query_trades(&TradeLogQuery {
            tag_ids: vec![formula_tag.tag_id],
            ..Default::default()
        })
        .expect("filtered trade log");
    assert_eq!(filtered_export.row_count, log_page.total_items);
    assert_eq!(filtered_export.row_count, 1);

    // Fills dataset export also neutralizes formula fill_id/order_id/account_id and preserves exact decimals.
    let fills_export = store
        .export_csv(&CsvExportQuery {
            dataset: CsvExportDataset::Fills,
            account_id: Some("@SYN-ACCT".to_string()),
            ..Default::default()
        })
        .expect("export fills csv");
    assert_eq!(fills_export.dataset, CsvExportDataset::Fills);
    assert_eq!(fills_export.row_count, 2);
    assert!(fills_export.sanitized_cell_count >= 6);
    assert!(fills_export.csv_content.contains("'+FILL-WIN-1"));
    assert!(fills_export.csv_content.contains("'-FILL-WIN-2"));
    assert!(fills_export.csv_content.contains("'=ORD-1"));
    assert!(fills_export.csv_content.contains("'@ORD-2"));
    assert!(fills_export.csv_content.contains("'@SYN-ACCT"));
    assert!(fills_export.csv_content.contains("4200.1234567891"));

    // Export also works cleanly on a strictly read-only JournalStore handle.
    drop(store);
    let readonly = JournalStore::open_readonly(&db_path).expect("open readonly");
    let ro_export = readonly
        .export_csv(&CsvExportQuery::default())
        .expect("readonly export");
    assert_eq!(ro_export.csv_content, exported.csv_content);
    let _ = CsvMappingProfile::from_json_str(
        &readonly
            .get_import_mapping("generic-executions-iso")
            .expect("get builtin")
            .expect("present")
            .mapping_json,
    )
    .expect("builtin valid");
}

#[test]
fn create_backup_to_path_refuses_to_overwrite_existing_foreign_sqlite_database() {
    let dir = TempDir::new().expect("temp dir");
    let mut store = JournalStore::open(temp_db_path(&dir)).expect("open journal");
    seed_rich_synthetic_journal(&mut store);

    // Create an unrelated foreign SQLite database at the chosen backup destination.
    let foreign_dest = dir.path().join("unrelated_foreign.sqlite3");
    {
        let conn = Connection::open(&foreign_dest).expect("create foreign sqlite db");
        conn.execute_batch(
            "PRAGMA journal_mode = DELETE;
             CREATE TABLE external_ledger (id INTEGER PRIMARY KEY, label TEXT NOT NULL);
             INSERT INTO external_ledger VALUES (1, 'keep-foreign-db-untouched');",
        )
        .expect("seed foreign sqlite db");
    }
    let foreign_sha_before = file_sha256(&foreign_dest);
    assert!(!wal_sidecars_exist(&foreign_dest));

    let err = store
        .create_backup_to_path(&foreign_dest)
        .expect_err("backup creation must fail when destination already exists");
    assert_eq!(err.code(), "BACKUP_DESTINATION_EXISTS");

    // Verify foreign SQLite database was neither deleted nor altered.
    assert_eq!(
        file_sha256(&foreign_dest),
        foreign_sha_before,
        "existing foreign SQLite destination must remain byte-for-byte unchanged"
    );
    assert!(!wal_sidecars_exist(&foreign_dest));
    {
        let conn = Connection::open_with_flags(&foreign_dest, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("reopen foreign sqlite db readonly");
        let preserved: String = conn
            .query_row("SELECT label FROM external_ledger WHERE id = 1;", [], |r| {
                r.get(0)
            })
            .expect("read preserved foreign row");
        assert_eq!(preserved, "keep-foreign-db-untouched");
    }

    // Also refuse overwriting an existing non-SQLite file.
    let plain_dest = dir.path().join("existing-notes.txt");
    fs::write(&plain_dest, b"important synthetic user note").expect("write plain file");
    let plain_sha_before = file_sha256(&plain_dest);
    let err = store
        .create_backup_to_path(&plain_dest)
        .expect_err("backup creation must not overwrite existing plain file");
    assert_eq!(err.code(), "BACKUP_DESTINATION_EXISTS");
    assert_eq!(file_sha256(&plain_dest), plain_sha_before);
}

#[test]
fn restore_rejects_backup_with_extra_unique_index_or_altered_schema_constraints() {
    let dir = TempDir::new().expect("temp dir");
    let mut live = JournalStore::open(temp_db_path(&dir)).expect("open live db");
    let (live_identity, _) = seed_rich_synthetic_journal(&mut live);
    let baseline_fp = live.database_state_fingerprint().expect("baseline fp");
    let baseline_ann = live
        .get_trade_annotations(&live_identity)
        .expect("baseline annotations");

    let scratch = TempDir::new().expect("scratch dir");
    let valid_backup = scratch.path().join("valid-baseline.sqlite3");
    live.create_backup_to_path(&valid_backup)
        .expect("create valid baseline backup");

    // Case 1: Extra UNIQUE index added to an otherwise valid FillJournal backup.
    let extra_unique_idx_db = scratch.path().join("extra-unique-index.sqlite3");
    fs::copy(&valid_backup, &extra_unique_idx_db).expect("copy backup");
    {
        let conn = Connection::open(&extra_unique_idx_db).expect("open copy");
        conn.execute_batch(
            "CREATE UNIQUE INDEX idx_extra_unique_display_name ON accounts(display_name);",
        )
        .expect("add extra unique index");
    }
    let inspect_err = live
        .inspect_backup_file(&extra_unique_idx_db, &BackupRestoreOptions::default())
        .expect_err("inspect must reject backup with extra unique index");
    assert_eq!(inspect_err.code(), "BACKUP_SCHEMA_MISMATCH");
    let restore_err = live
        .restore_from_path(&extra_unique_idx_db, &BackupRestoreOptions::default())
        .expect_err("restore must reject backup with extra unique index");
    assert_eq!(restore_err.code(), "BACKUP_SCHEMA_MISMATCH");

    // Case 2: Expected index dropped from an otherwise valid FillJournal backup.
    let missing_idx_db = scratch.path().join("missing-index.sqlite3");
    fs::copy(&valid_backup, &missing_idx_db).expect("copy backup");
    {
        let conn = Connection::open(&missing_idx_db).expect("open copy");
        conn.execute_batch("DROP INDEX idx_trades_opening_anchor;")
            .expect("drop expected unique index");
    }
    let missing_idx_err = live
        .restore_from_path(&missing_idx_db, &BackupRestoreOptions::default())
        .expect_err("restore must reject backup missing an expected index");
    assert_eq!(missing_idx_err.code(), "BACKUP_SCHEMA_MISMATCH");

    // Case 3: Altered foreign-key / declared-type definition on an existing table.
    let altered_fk_db = scratch.path().join("altered-fk-and-type.sqlite3");
    fs::copy(&valid_backup, &altered_fk_db).expect("copy backup");
    {
        let conn = Connection::open(&altered_fk_db).expect("open copy");
        // Rebuild trade_notes without its foreign-key constraints and with INTEGER body type.
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE trade_notes;
             CREATE TABLE trade_notes (
                 account_id TEXT NOT NULL,
                 contract TEXT NOT NULL,
                 opening_fill_id TEXT NOT NULL,
                 body TEXT NOT NULL,
                 created_at_utc TEXT NOT NULL,
                 updated_at_utc TEXT NOT NULL,
                 PRIMARY KEY (account_id, contract, opening_fill_id)
             ) STRICT;",
        )
        .expect("replace trade_notes without foreign keys");
    }
    let altered_fk_err = live
        .restore_from_path(&altered_fk_db, &BackupRestoreOptions::default())
        .expect_err("restore must reject backup with missing foreign-key definitions");
    assert_eq!(altered_fk_err.code(), "BACKUP_SCHEMA_MISMATCH");

    // Verify current database is completely unchanged and no spurious pre-restore backups were written.
    assert_eq!(
        live.database_state_fingerprint().expect("fp after"),
        baseline_fp
    );
    assert_eq!(
        live.get_trade_annotations(&live_identity)
            .expect("annotations after"),
        baseline_ann
    );
    assert!(live.list_managed_backups().expect("backups").is_empty());
}

#[test]
fn managed_backup_larger_than_previous_50_mib_default_can_be_listed_and_restored() {
    const OLD_50_MIB_DEFAULT: u64 = 50 * 1024 * 1024;
    let dir = TempDir::new().expect("temp dir");
    let mut store = JournalStore::open(temp_db_path(&dir)).expect("open store");
    let (live_identity, _) = seed_rich_synthetic_journal(&mut store);

    // Add 54 synthetic accounts with 1 MiB synthetic text notes each (~54 MiB total,
    // strictly > 50 MiB and < 100 MiB consistent managed backup ceiling) using only
    // 54 commits so the test stays fast on Windows CI runners.
    let one_mib_note = "SYNTHETIC-JOURNAL-PAYLOAD-0123456789ABCDEF\n".repeat(24_500);
    assert!(one_mib_note.len() > 1_024 * 1_024);
    for idx in 0..54_u32 {
        store
            .create_account(&CreateAccountInput {
                account_id: format!("BULK-SYN-{idx:02}"),
                display_name: format!("Bulk Synthetic {idx:02}"),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: Some(one_mib_note.clone()),
            })
            .expect("create bulk synthetic account");
    }

    let original_fp = store.database_state_fingerprint().expect("original fp");

    // 1. Create a managed backup and verify it exceeds the previous 50 MiB default.
    let created = store
        .create_managed_backup()
        .expect("create >50 MiB managed backup");
    assert!(
        created.size_bytes > OLD_50_MIB_DEFAULT,
        "expected managed backup > 50 MiB, got {} bytes",
        created.size_bytes
    );
    assert!(created.size_bytes <= DEFAULT_MAX_BACKUP_BYTES);

    // 2. Listing, inspection, and download all accept the >50 MiB managed backup consistently.
    let listed = store.list_managed_backups().expect("list managed backups");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].backup_id, created.backup_id);
    assert_eq!(listed[0].size_bytes, created.size_bytes);

    let inspected = store
        .inspect_managed_backup(&created.backup_id, &BackupRestoreOptions::default())
        .expect("inspect >50 MiB managed backup");
    assert_eq!(inspected.sha256, created.sha256);
    assert_eq!(inspected.size_bytes, created.size_bytes);

    let artifact = store
        .read_managed_backup_bytes(&created.backup_id, None)
        .expect("download >50 MiB managed backup bytes");
    assert_eq!(artifact.bytes.len() as u64, created.size_bytes);

    // 3. Mutate the live database, then restore the >50 MiB managed backup cleanly.
    store
        .create_tag(&CreateTagInput {
            name: "TemporaryAfterBackup".to_string(),
        })
        .expect("create extra tag after backup");
    assert_ne!(
        store.database_state_fingerprint().expect("mutated fp"),
        original_fp
    );

    let restored = store
        .restore_managed_backup(
            &created.backup_id,
            &BackupRestoreOptions {
                max_file_bytes: None,
                expected_sha256: Some(inspected.sha256),
            },
        )
        .expect("restore >50 MiB managed backup");
    assert_eq!(restored.database_state_fingerprint, original_fp);
    assert_eq!(
        store.database_state_fingerprint().expect("restored fp"),
        original_fp
    );
    assert_eq!(restored.pre_restore_backup.reason, BackupReason::PreRestore);
    assert!(restored.pre_restore_backup.size_bytes > OLD_50_MIB_DEFAULT);
    assert!(store
        .get_trade_annotations(&live_identity)
        .expect("annotations")
        .expect("live_identity annotations")
        .note
        .is_some());
}

#[test]
fn failed_restore_after_staging_leaves_current_journal_unchanged_and_usable() {
    let live_dir = TempDir::new().expect("live dir");
    let mut live = JournalStore::open(temp_db_path(&live_dir)).expect("open live db");
    let (live_identity, _) = seed_rich_synthetic_journal(&mut live);
    let baseline_fp = live.database_state_fingerprint().expect("baseline fp");

    // Build an authentic v3 database that passes all v3 read-only checks, then
    // insert a second `trades` row sharing the same `(account_id, contract, opening_fill_id)`
    // (valid under v3, which lacks v4's `idx_trades_opening_anchor` UNIQUE index).
    // During restore, Step 1 (v3 inspection) passes, Step 2 copies it into staging
    // and runs v3 -> v4 upgrade, which fails on `CREATE UNIQUE INDEX idx_trades_opening_anchor`.
    let v3_dir = TempDir::new().expect("v3 dir");
    let v3_db = temp_db_path(&v3_dir);
    let conflicting_v3_backup = v3_dir.path().join("conflicting-v3.sqlite3");
    {
        let mut store_v3 =
            JournalStore::open_with_migrations(&v3_db, &BUILTIN_MIGRATIONS[..3]).expect("open v3");
        store_v3
            .create_account(&CreateAccountInput {
                account_id: "V3-ACC".to_string(),
                display_name: "V3 Account".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            })
            .expect("create v3 acc");
        store_v3
            .create_instrument(&CreateInstrumentInput {
                symbol: "SYN-IDX".to_string(),
                root_symbol: Some("SYN-IDX".to_string()),
                name: "Synthetic Index".to_string(),
                asset_class: AssetClass::Future,
                currency: "USD".to_string(),
                multiplier: "5".to_string(),
                tick_size: Some("0.25".to_string()),
            })
            .expect("create v3 inst");
        store_v3
            .insert_fills(&[
                NewFillInput {
                    fill_id: "F-DUP-ANCHOR".to_string(),
                    order_id: None,
                    sequence: Some(1),
                    timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                    account_id: "V3-ACC".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Buy,
                    quantity: "1".to_string(),
                    price: "4200".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
                NewFillInput {
                    fill_id: "F-DUP-CLOSE".to_string(),
                    order_id: None,
                    sequence: Some(2),
                    timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                    account_id: "V3-ACC".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Sell,
                    quantity: "1".to_string(),
                    price: "4202".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
            ])
            .expect("insert v3 fills");
        store_v3.recalculate_all().expect("recalc v3");
        store_v3
            .create_backup_to_path(&conflicting_v3_backup)
            .expect("create v3 backup");
    }

    // Inject a duplicate `(account_id, contract, opening_fill_id)` trade + leg 0 in the v3 backup.
    {
        let conn = Connection::open(&conflicting_v3_backup).expect("open v3 backup");
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             INSERT INTO trades (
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
             )
             SELECT 'V3-ACC:SYN-IDX:2', account_id, contract, instrument, currency, contract_multiplier,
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
             FROM trades
             WHERE trade_id = 'V3-ACC:SYN-IDX:1';

             INSERT INTO trade_legs (
                 trade_id, leg_index, account_id, contract, fill_id, order_id, sequence,
                 timestamp_utc, side, role, quantity, fill_quantity, price, notional_value,
                 matched_entry_price, position_quantity_after, position_average_entry_price_after,
                 commission, fee,
                 allocated_commission_state, allocated_commission,
                 allocated_fee_state, allocated_fee,
                 allocated_cost_state, allocated_cost,
                 matched_entry_cost_state, matched_entry_cost,
                 realized_gross_pnl, realized_cost_state, realized_cost,
                 realized_net_pnl_state, realized_net_pnl
             )
             SELECT 'V3-ACC:SYN-IDX:2', leg_index, account_id, contract, fill_id, order_id, sequence,
                    timestamp_utc, side, role, quantity, fill_quantity, price, notional_value,
                    matched_entry_price, position_quantity_after, position_average_entry_price_after,
                    commission, fee,
                    allocated_commission_state, allocated_commission,
                    allocated_fee_state, allocated_fee,
                    allocated_cost_state, allocated_cost,
                    matched_entry_cost_state, matched_entry_cost,
                    realized_gross_pnl, realized_cost_state, realized_cost,
                    realized_net_pnl_state, realized_net_pnl
             FROM trade_legs
             WHERE trade_id = 'V3-ACC:SYN-IDX:1';",
        )
        .expect("insert conflicting v3 trade row");
    }

    // Read-only v3 inspection succeeds (it is structurally valid v3),
    // while restore fails during staging when upgrading v3 -> v4!
    let inspection = live
        .inspect_backup_file(&conflicting_v3_backup, &BackupRestoreOptions::default())
        .expect("v3 read-only inspect passes before v4 staging upgrade");
    assert_eq!(inspection.schema_version, 3);
    assert!(inspection.will_upgrade_schema);

    let err = live
        .restore_from_path(&conflicting_v3_backup, &BackupRestoreOptions::default())
        .expect_err("restore must fail during staged v3 -> v4 upgrade");
    assert_eq!(err.code(), "MIGRATION_FAILED");

    // Live journal must be completely unchanged, zero pre-restore backup written,
    // and remain immediately usable for reads and writes.
    assert_eq!(
        live.database_state_fingerprint().expect("fp after failure"),
        baseline_fp
    );
    assert!(live.list_managed_backups().expect("backups").is_empty());
    assert!(live
        .get_trade_annotations(&live_identity)
        .expect("annotations")
        .is_some());
    let usable_tag = live
        .create_tag(&CreateTagInput {
            name: "UsableAfterStagedFailure".to_string(),
        })
        .expect("live journal must remain usable after failed staged restore");
    assert_eq!(usable_tag.name, "UsableAfterStagedFailure");
    live.integrity_check().expect("live integrity check ok");
}

#[test]
fn restore_rejects_inconsistent_timestamp_components_in_fills_and_trades() {
    let live_dir = TempDir::new().expect("live dir");
    let mut live = JournalStore::open(temp_db_path(&live_dir)).expect("open live db");
    let (live_identity, _) = seed_rich_synthetic_journal(&mut live);
    let baseline_fp = live.database_state_fingerprint().expect("baseline fp");

    // Confirm date-filtered CSV export from 2026-01-01 returns all 5 seeded fills.
    let baseline_fills_csv = live
        .export_csv(&CsvExportQuery {
            dataset: CsvExportDataset::Fills,
            date_from: Some("2026-01-01".to_string()),
            ..Default::default()
        })
        .expect("baseline filtered fills csv");
    assert_eq!(baseline_fills_csv.row_count, 5);

    let scratch = TempDir::new().expect("scratch dir");
    let valid_backup = scratch.path().join("valid-timestamps.sqlite3");
    live.create_backup_to_path(&valid_backup)
        .expect("create baseline backup");

    let cases: [(&str, &str); 5] = [
        ("fills-timestamp-secs-zero", "UPDATE fills SET timestamp_secs = 0;"),
        (
            "fills-timestamp-nanos-mismatch",
            "UPDATE fills SET timestamp_subsec_nanos = 123456 WHERE fill_id = 'IMP-1';",
        ),
        (
            "trades-opened-at-secs-zero",
            "UPDATE trades SET opened_at_secs = 0;",
        ),
        (
            "trades-opened-at-nanos-mismatch",
            "UPDATE trades SET opened_at_subsec_nanos = 999 WHERE opening_fill_id = 'IMP-1';",
        ),
        (
            "accounts-invalid-audit-timestamp",
            "UPDATE accounts SET created_at_utc = 'not-a-utc-timestamp' WHERE account_id = 'LIVE-A';",
        ),
    ];

    for (label, tamper_sql) in cases {
        let tampered_path = scratch.path().join(format!("{label}.sqlite3"));
        fs::copy(&valid_backup, &tampered_path).expect("copy backup");
        {
            let conn = Connection::open(&tampered_path).expect("open tampered backup");
            conn.execute_batch(tamper_sql).expect("apply tamper sql");
        }

        let inspect_err = live
            .inspect_backup_file(&tampered_path, &BackupRestoreOptions::default())
            .expect_err("inspect must reject inconsistent timestamp components");
        assert_eq!(inspect_err.code(), "CORRUPT_DATA", "inspect case={label}");

        let restore_err = live
            .restore_from_path(&tampered_path, &BackupRestoreOptions::default())
            .expect_err("restore must reject inconsistent timestamp components");
        assert_eq!(restore_err.code(), "CORRUPT_DATA", "restore case={label}");

        assert_eq!(
            live.database_state_fingerprint().expect("fp after reject"),
            baseline_fp,
            "live journal must remain unchanged after rejected case={label}"
        );
        assert!(
            live.list_managed_backups().expect("backups").is_empty(),
            "rejected case={label} must not create spurious pre-restore backup"
        );
    }

    // Verify live annotations and date-filtered fills export still return all 5 fills intact.
    assert!(live
        .get_trade_annotations(&live_identity)
        .expect("annotations")
        .is_some());
    let after_fills_csv = live
        .export_csv(&CsvExportQuery {
            dataset: CsvExportDataset::Fills,
            date_from: Some("2026-01-01".to_string()),
            ..Default::default()
        })
        .expect("after filtered fills csv");
    assert_eq!(after_fills_csv.row_count, 5);
}

#[test]
fn older_schema_journal_larger_than_100_mib_opens_upgrades_and_restores_automatic_backup() {
    let dir = TempDir::new().expect("temp dir");
    let db_path = temp_db_path(&dir);

    // 1. Create an authentic schema-v3 journal strictly larger than DEFAULT_MAX_BACKUP_BYTES
    //    (100 MiB = 104,857,600 bytes) using synthetic accounts + a real synthetic trade.
    let one_mib_note = "SYNTHETIC-V3-LARGE-JOURNAL-PAYLOAD-0123456789\n".repeat(23_500);
    assert!(one_mib_note.len() > 1_050_000);
    const LARGE_ACCOUNT_COUNT: u32 = 102;
    {
        let mut store_v3 = JournalStore::open_with_migrations(&db_path, &BUILTIN_MIGRATIONS[..3])
            .expect("open v3 db");
        assert_eq!(store_v3.schema_version(), 3);

        for idx in 0..LARGE_ACCOUNT_COUNT {
            store_v3
                .create_account(&CreateAccountInput {
                    account_id: format!("V3-LARGE-{idx:03}"),
                    display_name: format!("V3 Large Account {idx:03}"),
                    account_kind: AccountKind::Demo,
                    base_currency: "USD".to_string(),
                    broker: Some("Synthetic Broker".to_string()),
                    notes: Some(one_mib_note.clone()),
                })
                .expect("create large synthetic v3 account");
        }
        store_v3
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
        store_v3
            .insert_fills(&[
                NewFillInput {
                    fill_id: "LG-1".to_string(),
                    order_id: Some("LG-ORD-1".to_string()),
                    sequence: Some(1),
                    timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                    account_id: "V3-LARGE-000".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Buy,
                    quantity: "2".to_string(),
                    price: "4200.25".to_string(),
                    commission: Some("1.25".to_string()),
                    fee: Some("0.50".to_string()),
                },
                NewFillInput {
                    fill_id: "LG-2".to_string(),
                    order_id: Some("LG-ORD-2".to_string()),
                    sequence: Some(2),
                    timestamp_utc: "2026-01-05T14:40:00Z".to_string(),
                    account_id: "V3-LARGE-000".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Sell,
                    quantity: "2".to_string(),
                    price: "4205.25".to_string(),
                    commission: Some("1.25".to_string()),
                    fee: Some("0.50".to_string()),
                },
            ])
            .expect("insert v3 fills");
        let calc = store_v3.recalculate_all().expect("recalc v3");
        assert_eq!(calc.trades.len(), 1);
    }

    // Confirm the v3 database on disk strictly exceeds the 100 MiB external import limit.
    let v3_size = fs::metadata(&db_path).expect("v3 metadata").len();
    assert!(
        v3_size > DEFAULT_MAX_BACKUP_BYTES,
        "expected v3 journal > {} bytes, got {v3_size} bytes",
        DEFAULT_MAX_BACKUP_BYTES
    );

    // 2. Open with current migrations (v4): must open, take automatic pre-upgrade backup
    //    without failing with BackupFileTooLarge, and upgrade cleanly to v4!
    let mut store_v4 = JournalStore::open(&db_path)
        .expect("valid >100 MiB older-schema journal must open and upgrade");
    assert_eq!(store_v4.schema_version(), CURRENT_SCHEMA_VERSION);

    let auto_backup = store_v4
        .last_automatic_backup()
        .cloned()
        .expect("automatic pre-upgrade backup must be recorded");
    assert_eq!(
        auto_backup.reason,
        BackupReason::PreSchemaUpgrade {
            from_version: 3,
            to_version: CURRENT_SCHEMA_VERSION,
        }
    );
    assert_eq!(auto_backup.schema_version, 3);
    assert!(
        auto_backup.size_bytes > DEFAULT_MAX_BACKUP_BYTES,
        "automatic pre-upgrade backup ({} bytes) must exceed 100 MiB",
        auto_backup.size_bytes
    );
    assert_eq!(auto_backup.account_count, u64::from(LARGE_ACCOUNT_COUNT));
    assert_eq!(auto_backup.trade_count, 1);

    let info_after_upgrade = store_v4.journal_info().expect("info after upgrade");
    let accounts_after_upgrade = store_v4
        .list_accounts(true)
        .expect("accounts after upgrade");
    let instruments_after_upgrade = store_v4
        .list_instruments()
        .expect("instruments after upgrade");
    let fills_after_upgrade = store_v4
        .list_fills(None, None)
        .expect("fills after upgrade");
    let trades_after_upgrade = store_v4.list_trades(None).expect("trades after upgrade");
    assert_eq!(trades_after_upgrade.len(), 1);
    assert_eq!(
        trades_after_upgrade[0].realized_gross_pnl,
        Decimal::new(50, 0)
    );

    // 3. The >100 MiB automatic managed backup is listed and inspectable as a managed backup.
    let listed = store_v4
        .list_managed_backups()
        .expect("list managed backups");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].backup_id, auto_backup.backup_id);
    assert_eq!(listed[0].size_bytes, auto_backup.size_bytes);

    let inspected = store_v4
        .inspect_managed_backup(&auto_backup.backup_id, &BackupRestoreOptions::default())
        .expect("inspect >100 MiB managed backup");
    assert_eq!(inspected.schema_version, 3);
    assert!(inspected.will_upgrade_schema);
    assert_eq!(inspected.sha256, auto_backup.sha256);

    // 4. External user-imported files exceeding 100 MiB remain strictly capped by default.
    let external_path = store_v4.backups_dir().join(&auto_backup.backup_id);
    let external_err = store_v4
        .restore_from_path(&external_path, &BackupRestoreOptions::default())
        .expect_err("external user-imported backup >100 MiB must remain capped");
    assert_eq!(external_err.code(), "BACKUP_FILE_TOO_LARGE");

    // 5. Mutate the live v4 journal, then restore the >100 MiB automatic pre-upgrade backup
    //    via managed backup restore.
    let temp_tag = store_v4
        .create_tag(&CreateTagInput {
            name: "PostUpgradeMutation".to_string(),
        })
        .expect("create post-upgrade tag");
    assert_eq!(temp_tag.name, "PostUpgradeMutation");
    assert_eq!(store_v4.list_tags().expect("tags before restore").len(), 1);

    let restored = store_v4
        .restore_managed_backup(
            &auto_backup.backup_id,
            &BackupRestoreOptions {
                max_file_bytes: None,
                expected_sha256: Some(inspected.sha256),
            },
        )
        .expect("restore >100 MiB automatic pre-upgrade managed backup");
    assert_eq!(restored.restored_from_schema_version, 3);
    assert_eq!(restored.active_schema_version, CURRENT_SCHEMA_VERSION);
    assert!(restored.upgraded_during_restore);
    assert_eq!(restored.pre_restore_backup.reason, BackupReason::PreRestore);
    assert!(restored.pre_restore_backup.size_bytes > DEFAULT_MAX_BACKUP_BYTES);
    assert_eq!(
        restored.database_state_fingerprint,
        store_v4.database_state_fingerprint().expect("restored fp")
    );
    assert_eq!(
        store_v4.journal_info().expect("restored info"),
        info_after_upgrade
    );
    assert_eq!(
        store_v4.list_accounts(true).expect("restored accounts"),
        accounts_after_upgrade
    );
    assert_eq!(
        store_v4.list_instruments().expect("restored instruments"),
        instruments_after_upgrade
    );
    assert_eq!(
        store_v4.list_fills(None, None).expect("restored fills"),
        fills_after_upgrade
    );
    assert_eq!(
        store_v4.list_trades(None).expect("restored trades"),
        trades_after_upgrade
    );
    assert!(store_v4.list_tags().expect("tags after restore").is_empty());
    let listed_after = store_v4
        .list_managed_backups()
        .expect("list managed backups after restore");
    assert_eq!(listed_after.len(), 2);
    store_v4.integrity_check().expect("integrity check ok");
}

#[test]
fn restore_readonly_legacy_v3_backup_succeeds_without_modifying_source_file() {
    let v3_dir = TempDir::new().expect("v3 dir");
    let v3_db = temp_db_path(&v3_dir);
    let readonly_v3_backup = v3_dir.path().join("readonly-legacy-v3.sqlite3");

    let expected_identity = {
        let mut store_v3 = JournalStore::open_with_migrations(&v3_db, &BUILTIN_MIGRATIONS[..3])
            .expect("open v3 db");
        store_v3
            .create_account(&CreateAccountInput {
                account_id: "RO-V3-ACC".to_string(),
                display_name: "Readonly V3 Account".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: Some("Synthetic Broker".to_string()),
                notes: Some("Read-only legacy backup test".to_string()),
            })
            .expect("create RO-V3-ACC");
        store_v3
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
        store_v3
            .insert_fills(&[
                NewFillInput {
                    fill_id: "RO-1".to_string(),
                    order_id: Some("RO-ORD-1".to_string()),
                    sequence: Some(1),
                    timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                    account_id: "RO-V3-ACC".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Buy,
                    quantity: "2".to_string(),
                    price: "4200.50".to_string(),
                    commission: Some("1.25".to_string()),
                    fee: Some("0.50".to_string()),
                },
                NewFillInput {
                    fill_id: "RO-2".to_string(),
                    order_id: Some("RO-ORD-2".to_string()),
                    sequence: Some(2),
                    timestamp_utc: "2026-01-05T14:40:00Z".to_string(),
                    account_id: "RO-V3-ACC".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Sell,
                    quantity: "2".to_string(),
                    price: "4206.50".to_string(),
                    commission: Some("1.25".to_string()),
                    fee: Some("0.50".to_string()),
                },
            ])
            .expect("insert v3 fills");
        let calc = store_v3.recalculate_all().expect("recalc v3");
        let identity = TradeIdentity::from_trade(&calc.trades[0]).expect("identity");
        store_v3
            .upsert_trade_risk(&TradeRiskInput {
                expected_identity: identity.clone(),
                initial_risk: Some("28.25".to_string()),
            })
            .expect("set v3 risk");
        let backup_rec = store_v3
            .create_backup_to_path(&readonly_v3_backup)
            .expect("create v3 backup");
        assert_eq!(backup_rec.schema_version, 3);
        identity
    };

    // Mark the legacy v3 backup file read-only on disk before inspection and restore.
    let mut perms = fs::metadata(&readonly_v3_backup)
        .expect("backup metadata")
        .permissions();
    perms.set_readonly(true);
    fs::set_permissions(&readonly_v3_backup, perms).expect("set backup readonly");
    assert!(
        fs::metadata(&readonly_v3_backup)
            .expect("meta after readonly")
            .permissions()
            .readonly(),
        "source v3 backup must be marked read-only"
    );
    let source_sha_before = file_sha256(&readonly_v3_backup);

    // Restore the read-only v3 backup into a fresh empty v4 profile.
    let target_dir = TempDir::new().expect("target dir");
    let mut target = JournalStore::open(temp_db_path(&target_dir)).expect("open empty v4");

    let inspected = target
        .inspect_backup_file(&readonly_v3_backup, &BackupRestoreOptions::default())
        .expect("inspect read-only v3 backup");
    assert_eq!(inspected.schema_version, 3);
    assert!(inspected.will_upgrade_schema);
    assert_eq!(inspected.trade_count, 1);

    let restored = target
        .restore_from_path(
            &readonly_v3_backup,
            &BackupRestoreOptions {
                max_file_bytes: None,
                expected_sha256: Some(inspected.sha256),
            },
        )
        .expect("restore read-only legacy v3 backup must succeed");
    assert_eq!(restored.restored_from_schema_version, 3);
    assert_eq!(restored.active_schema_version, CURRENT_SCHEMA_VERSION);
    assert!(restored.upgraded_during_restore);
    assert_eq!(restored.journal_info.trade_count, 1);
    assert_eq!(restored.journal_info.fill_count, 2);

    // Verify restored data, exact decimals, and v4 usability.
    let trades = target.list_trades(None).expect("list trades");
    assert_eq!(trades.len(), 1);
    assert_eq!(trades[0].realized_gross_pnl, Decimal::new(60, 0));
    assert_eq!(
        trades[0].realized_net_pnl,
        MonetaryAmount::Known(Decimal::new(5650, 2))
    );
    let tag = target
        .create_tag(&CreateTagInput {
            name: "UpgradedFromReadOnlyV3".to_string(),
        })
        .expect("create v4 tag after restoring read-only v3 backup");
    target
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: expected_identity.clone(),
            tag_id: tag.tag_id,
        })
        .expect("attach tag to restored v3 trade");
    target.integrity_check().expect("integrity check ok");

    // Verify the read-only source file remained completely unchanged with zero sidecars.
    assert_eq!(
        file_sha256(&readonly_v3_backup),
        source_sha_before,
        "read-only v3 source backup must stay byte-for-byte unchanged"
    );
    assert!(
        fs::metadata(&readonly_v3_backup)
            .expect("meta after restore")
            .permissions()
            .readonly(),
        "read-only v3 source backup permissions must remain unchanged"
    );
    assert!(!wal_sidecars_exist(&readonly_v3_backup));

    // Restore write permission before TempDir drops so Windows cleanup succeeds cleanly.
    let mut cleanup_perms = fs::metadata(&readonly_v3_backup)
        .expect("meta for cleanup")
        .permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        cleanup_perms.set_mode(0o644);
    }
    #[cfg(not(unix))]
    {
        cleanup_perms.set_readonly(false);
    }
    fs::set_permissions(&readonly_v3_backup, cleanup_perms)
        .expect("restore writable permissions for temp cleanup");
}

#[test]
fn restore_recalculates_derived_trades_positions_and_pnl_from_fills_ignoring_stale_backup_derived_data(
) {
    let source_dir = TempDir::new().expect("source dir");
    let mut source = JournalStore::open(temp_db_path(&source_dir)).expect("open source");
    let (live_identity, demo_identity) = seed_rich_synthetic_journal(&mut source);

    let backup_dir = TempDir::new().expect("backup dir");
    let modified_backup = backup_dir.path().join("modified-fill-price.sqlite3");
    source
        .create_backup_to_path(&modified_backup)
        .expect("create backup");

    // Mutate ONLY fill prices in the backup (leaving derived `trades`, `trade_legs`,
    // and `positions` stale at the old 4200.25 / 4210.50 values):
    // - IMP-1 (closed trade on LIVE-A, SYN-IDX, Buy 2, Sell 2 @ 4206.25, mult 5, costs 3.50):
    //   change opening fill price from 4200.25 -> 99999.
    //   Expected recalculated gross P&L = (4206.25 - 99999) * 2 * 5 = -957927.5
    //   Expected recalculated net P&L   = -957927.5 - 3.5 = -957931
    // - MAN-OPEN-1 (open trade on LIVE-A, SYN-IDX, Buy 1, mult 5):
    //   change opening fill price from 4210.50 -> 5000.50.
    //   Expected recalculated open position average entry = 5000.5, notional = 25002.5.
    {
        let conn = Connection::open(&modified_backup).expect("open backup");
        conn.execute(
            "UPDATE fills SET price = '99999' WHERE account_id = 'LIVE-A' AND fill_id = 'IMP-1';",
            [],
        )
        .expect("update IMP-1 price");
        conn.execute(
            "UPDATE fills SET price = '5000.50' WHERE account_id = 'LIVE-A' AND fill_id = 'MAN-OPEN-1';",
            [],
        )
        .expect("update MAN-OPEN-1 price");
    }

    // Restore into an empty profile and verify derived trades, trade legs, positions,
    // reports, and CSV exports all match the fills while preserving all source tables.
    let target_dir = TempDir::new().expect("target dir");
    let mut target = JournalStore::open(temp_db_path(&target_dir)).expect("open target");

    let restored = target
        .restore_from_path(&modified_backup, &BackupRestoreOptions::default())
        .expect("restore backup with modified fill price must recalculate derived data");
    assert_eq!(restored.active_schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(restored.journal_info.trade_count, 3);
    assert_eq!(restored.journal_info.open_position_count, 1);

    // 1. Trades and legs reflect recalculated fill prices (NOT stale 4200.25 / +60 from backup).
    let trades = target.list_trades(None).expect("list trades");
    let live_closed = trades
        .iter()
        .find(|t| t.account_id == "LIVE-A" && t.legs[0].fill_id == "IMP-1")
        .expect("LIVE-A closed trade");
    assert_eq!(live_closed.average_entry_price, Decimal::new(99999, 0));
    assert_eq!(
        live_closed.average_exit_price,
        Some(Decimal::new(420625, 2))
    );
    assert_eq!(live_closed.realized_gross_pnl, Decimal::new(-9579275, 1));
    assert_eq!(
        live_closed.realized_net_pnl,
        MonetaryAmount::Known(Decimal::new(-957931, 0))
    );
    assert_eq!(live_closed.initial_risk, Some(Decimal::new(2825, 2)));
    assert_eq!(live_closed.legs[0].price, Decimal::new(99999, 0));
    assert_eq!(
        live_closed.legs[1].matched_entry_price,
        Some(Decimal::new(99999, 0))
    );

    let live_open = trades
        .iter()
        .find(|t| t.account_id == "LIVE-A" && t.legs[0].fill_id == "MAN-OPEN-1")
        .expect("LIVE-A open trade");
    assert_eq!(live_open.average_entry_price, Decimal::new(50005, 1));
    assert_eq!(live_open.entry_notional, Decimal::new(250025, 1));

    // 2. Open positions reflect recalculated fill price (5000.5, notional 25002.5).
    let positions = target.list_positions(None).expect("list positions");
    assert_eq!(positions.len(), 1);
    assert_eq!(positions[0].account_id, "LIVE-A");
    assert_eq!(positions[0].average_entry_price, Decimal::new(50005, 1));
    assert_eq!(positions[0].notional_value, Decimal::new(250025, 1));

    // 3. Fills CSV and Trades CSV agree on 99999 / -957927.5 / -957931.
    let fills_csv = target
        .export_csv(&CsvExportQuery {
            dataset: CsvExportDataset::Fills,
            account_id: Some("LIVE-A".to_string()),
            ..Default::default()
        })
        .expect("export fills csv");
    assert!(fills_csv.csv_content.contains("99999"));
    assert!(fills_csv.csv_content.contains("5000.5"));

    let trades_csv = target
        .export_csv(&CsvExportQuery {
            dataset: CsvExportDataset::Trades,
            account_id: Some("LIVE-A".to_string()),
            ..Default::default()
        })
        .expect("export trades csv");
    assert!(trades_csv.csv_content.contains("99999"));
    assert!(trades_csv.csv_content.contains("-957927.5"));
    assert!(trades_csv.csv_content.contains("-957931"));
    assert!(!trades_csv.csv_content.contains("4200.25"));

    // 4. Reports match the recalculated fills as well.
    let report = target
        .query_report(&TradeReportQuery {
            account_id: Some("LIVE-A".to_string()),
            ..Default::default()
        })
        .expect("query report");
    assert_eq!(
        report.sections[0].currencies[0].summary.realized_gross_pnl,
        Decimal::new(-9579275, 1)
    );
    assert_eq!(
        report.sections[0].currencies[0].summary.realized_net_pnl,
        MonetaryAmount::Known(Decimal::new(-957931, 0))
    );

    // 5. All source tables (tags, notes, risks, custom import mappings, import batches)
    //    were preserved intact and batch undo still works cleanly.
    let live_ann = target
        .get_trade_annotations(&live_identity)
        .expect("live annotations")
        .expect("present");
    assert_eq!(live_ann.tags.len(), 2);
    assert!(live_ann
        .note
        .expect("live note")
        .body
        .contains("Risk respected"));
    let demo_ann = target
        .get_trade_annotations(&demo_identity)
        .expect("demo annotations")
        .expect("present");
    assert_eq!(demo_ann.tags.len(), 1);
    assert!(demo_ann
        .note
        .expect("demo note")
        .body
        .contains("Unknown for audit trail"));
    assert!(target
        .get_import_mapping("custom-synthetic-backup-v1")
        .expect("get custom mapping")
        .is_some());
    let batches = target.list_import_batches(true).expect("list batches");
    assert_eq!(batches.len(), 1);
    let undo_res = target
        .undo_import_batch(&batches[0].batch_id)
        .expect("undo restored import batch");
    assert_eq!(undo_res.removed_executions, 2);
    target.integrity_check().expect("integrity check ok");
}
