use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use filljournal_calc::{
    Decimal, LegRole, MonetaryAmount, PositionSide, RMultiple, Side, TradeStatus,
};
use filljournal_import::{
    get_builtin_csv_mapping, DstResolutionChoice, ImportInput, ImportPreviewOptions,
};
use filljournal_storage::{
    sha256_hex, AccountKind, AssetClass, CreateAccountInput, CreateInstrumentInput,
    ImportBatchStatus, ImportCommitStatus, ImportConfirmationExpectation, JournalStore,
    NewFillInput, SaveImportMappingInput, StorageError, TradeIdentity, TradeRiskInput,
    UpdateInstrumentInput,
};
use rusqlite::{Connection, OpenFlags};
use tempfile::TempDir;

fn dec(value: &str) -> Decimal {
    Decimal::from_str_exact(value).expect("valid exact decimal")
}

fn file_sha256(path: &Path) -> String {
    sha256_hex(&fs::read(path).expect("read bytes for sha256"))
}

fn wal_sidecars_exist(db_path: &Path) -> bool {
    let wal = format!("{}-wal", db_path.display());
    let shm = format!("{}-shm", db_path.display());
    let journal = format!("{}-journal", db_path.display());
    Path::new(&wal).exists() || Path::new(&shm).exists() || Path::new(&journal).exists()
}

fn seed_accounts_and_instruments(store: &mut JournalStore) {
    for (id, name, kind, currency) in [
        ("DEMO-A", "Demo Primary", AccountKind::Demo, "USD"),
        ("DEMO-B", "Demo Secondary", AccountKind::Paper, "USD"),
        ("PAPER-A", "Paper Account", AccountKind::Paper, "USD"),
    ] {
        store
            .create_account(&CreateAccountInput {
                account_id: id.to_string(),
                display_name: name.to_string(),
                account_kind: kind,
                base_currency: currency.to_string(),
                broker: Some("Synthetic Broker".to_string()),
                notes: None,
            })
            .expect("create synthetic account");
    }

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
        .create_instrument(&CreateInstrumentInput {
            symbol: "SYN-EU".to_string(),
            root_symbol: Some("SYN-EU".to_string()),
            name: "Synthetic Europe Index".to_string(),
            asset_class: AssetClass::Future,
            currency: "EUR".to_string(),
            multiplier: "10".to_string(),
            tick_size: Some("0.10".to_string()),
        })
        .expect("create SYN-EU");
}

#[test]
fn two_consecutive_imports_of_same_file_add_no_duplicate_executions() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let csv_path = temp_dir.path().join("synthetic_batch.csv");

    let mut store = JournalStore::open(&db_path).expect("open temp store");
    seed_accounts_and_instruments(&mut store);

    // Synthetic CSV covering:
    // - Same fill_id ("EX-01") on two different accounts (DEMO-A and DEMO-B): NOT a duplicate!
    // - High-precision 10-decimal-place TEXT values on SYN-EU.
    // - Omitted fee on DEMO-B remaining SQL NULL / MonetaryAmount::Unknown.
    let csv_body = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "EX-01,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,2,4200.00,1.00,0.50\n",
        "EX-02,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,sell,2,4204.00,1.00,0.50\n",
        "EX-01,2026-01-05T14:30:00Z,DEMO-B,SYN-IDX,buy,1,4201.00,0.50,\n",
        "EX-EU-1,2026-01-05T15:00:00Z,DEMO-A,SYN-EU,buy,1.2500000001,1234.5678901234,0.80,0.20\n",
    );
    fs::write(&csv_path, csv_body).expect("write synthetic csv");

    // --- Import #1 ---
    let preview1 = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("first preview succeeds");
    assert!(preview1.ready_to_import);
    assert_eq!(preview1.summary.new_executions, 4);
    assert_eq!(preview1.summary.duplicate_in_database_executions, 0);
    assert!(preview1.database_state_fingerprint.is_some());

    let expect1 =
        ImportConfirmationExpectation::from_preview(&preview1).expect("build expectation 1");
    let commit1 = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &expect1,
        )
        .expect("first import commits atomically");

    assert_eq!(commit1.status, ImportCommitStatus::Committed);
    assert_eq!(commit1.imported_executions, 4);
    assert_eq!(commit1.duplicate_in_database_executions, 0);
    assert_eq!(
        commit1.affected_accounts,
        vec!["DEMO-A".to_string(), "DEMO-B".to_string()]
    );
    let batch1 = commit1.batch.as_ref().expect("committed batch record");
    assert_eq!(batch1.status, ImportBatchStatus::Committed);
    assert_eq!(batch1.imported_executions, 4);
    assert_eq!(batch1.source_sha256, preview1.source_sha256);

    let calc1 = commit1.calculation.as_ref().expect("calculation output");
    assert_eq!(calc1.trades.len(), 3);
    assert_eq!(calc1.positions.len(), 2);
    assert_eq!(
        calc1
            .account_currency_summary("DEMO-A", "USD")
            .expect("DEMO-A USD summary")
            .realized_net_pnl,
        MonetaryAmount::Known(dec("37"))
    );
    let demo_b_pos = calc1
        .positions
        .iter()
        .find(|p| p.account_id == "DEMO-B")
        .expect("DEMO-B open position");
    assert_eq!(demo_b_pos.open_fee, MonetaryAmount::Unknown);

    // Every inserted fill is linked to batch 1.
    let fills_after_1 = store.list_fills(None, None).expect("fills after import 1");
    assert_eq!(fills_after_1.len(), 4);
    assert!(fills_after_1
        .iter()
        .all(|f| f.import_batch_id.as_deref() == Some(batch1.batch_id.as_str())));

    let info_after_1 = store.journal_info().expect("info after import 1");
    let trades_after_1 = store.list_trades(None).expect("trades after import 1");
    let positions_after_1 = store
        .list_positions(None)
        .expect("positions after import 1");
    let batches_after_1 = store
        .list_import_batches(true)
        .expect("batches after import 1");
    assert_eq!(batches_after_1.len(), 1);
    let fp_after_1 = store.database_state_fingerprint().expect("fp after 1");
    assert_eq!(fp_after_1, commit1.database_state_fingerprint);

    // Replaying stale expectation #1 without re-previewing is rejected with DATABASE_STATE_CHANGED.
    let replay_changes_before = store.total_changes();
    let replay_err = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &expect1,
        )
        .expect_err("replaying stale preview expectation must fail");
    assert!(matches!(
        replay_err,
        StorageError::DatabaseStateChanged { .. }
    ));
    assert_eq!(store.total_changes(), replay_changes_before);

    // --- Import #2 (exact same file, fresh preview + confirm) ---
    let changes_before_2 = store.total_changes();
    let preview2 = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("second preview succeeds");
    assert!(!preview2.ready_to_import);
    assert_eq!(preview2.summary.new_executions, 0);
    assert_eq!(preview2.summary.duplicate_in_database_executions, 4);
    assert_eq!(preview2.summary.invalid_rows, 0);
    assert_eq!(preview2.summary.pending_question_count, 0);
    assert_eq!(
        preview2.database_state_fingerprint.as_deref(),
        Some(fp_after_1.as_str())
    );

    let expect2 =
        ImportConfirmationExpectation::from_preview(&preview2).expect("build expectation 2");
    let commit2 = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &expect2,
        )
        .expect("second import completes idempotently without adding executions");

    assert_eq!(commit2.status, ImportCommitStatus::NoNewExecutions);
    assert_eq!(commit2.batch, None);
    assert_eq!(commit2.imported_executions, 0);
    assert_eq!(commit2.duplicate_in_database_executions, 4);
    assert!(commit2.affected_accounts.is_empty());
    assert!(commit2.calculation.is_none());
    assert_eq!(commit2.database_state_fingerprint, fp_after_1);

    // Prove zero database mutations on the second import.
    assert_eq!(store.total_changes(), changes_before_2);
    assert_eq!(store.journal_info().expect("info after 2"), info_after_1);
    assert_eq!(
        store.list_fills(None, None).expect("fills after 2"),
        fills_after_1
    );
    assert_eq!(
        store.list_trades(None).expect("trades after 2"),
        trades_after_1
    );
    assert_eq!(
        store.list_positions(None).expect("positions after 2"),
        positions_after_1
    );
    assert_eq!(
        store.list_import_batches(true).expect("batches after 2"),
        batches_after_1
    );
    store.integrity_check().expect("integrity check");
    drop(store);

    // Verify exact TEXT decimal storage and SQL NULL for missing fee directly in SQLite.
    let raw = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open readonly");
    let (qty_ty, qty_val, price_ty, price_val): (String, String, String, String) = raw
        .query_row(
            "SELECT typeof(quantity), quantity, typeof(price), price
             FROM fills WHERE fill_id = 'EX-EU-1';",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query high-precision fill");
    assert_eq!(qty_ty, "text");
    assert_eq!(qty_val, "1.2500000001");
    assert_eq!(price_ty, "text");
    assert_eq!(price_val, "1234.5678901234");

    let missing_fee: Option<String> = raw
        .query_row(
            "SELECT fee FROM fills WHERE account_id = 'DEMO-B' AND fill_id = 'EX-01';",
            [],
            |row| row.get(0),
        )
        .expect("query missing fee");
    assert_eq!(missing_fee, None);
}

#[test]
fn forced_failure_during_import_leaves_no_partial_rows() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let csv_path = temp_dir.path().join("synthetic_atomic_failure.csv");

    // Seed baseline journal state with an existing manual fill, recalculated trade, and trade risk.
    let (
        baseline_info,
        baseline_fills,
        baseline_trades,
        baseline_positions,
        baseline_risks,
        baseline_fp,
    ) = {
        let mut store = JournalStore::open(&db_path).expect("open temp store");
        seed_accounts_and_instruments(&mut store);
        store
            .insert_fills(&[
                NewFillInput {
                    fill_id: "BASE-1".to_string(),
                    order_id: Some("ORD-B1".to_string()),
                    sequence: Some(1),
                    timestamp_utc: "2026-01-05T10:00:00Z".to_string(),
                    account_id: "DEMO-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Buy,
                    quantity: "2".to_string(),
                    price: "4100.00".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
                NewFillInput {
                    fill_id: "BASE-2".to_string(),
                    order_id: Some("ORD-B2".to_string()),
                    sequence: Some(2),
                    timestamp_utc: "2026-01-05T10:05:00Z".to_string(),
                    account_id: "DEMO-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Sell,
                    quantity: "2".to_string(),
                    price: "4104.00".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
            ])
            .expect("seed baseline fills");
        store.recalculate_all().expect("recalculate baseline");
        store
            .upsert_trade_risk(&TradeRiskInput {
                expected_identity: TradeIdentity {
                    account_id: "DEMO-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    opening_fill_id: "BASE-1".to_string(),
                    opening_side: PositionSide::Long,
                    opening_role: LegRole::Open,
                    opening_quantity: "2".to_string(),
                    currency: "USD".to_string(),
                },
                initial_risk: Some("18.50".to_string()),
            })
            .expect("seed baseline risk");
        store
            .recalculate_all()
            .expect("recalculate baseline with risk");

        (
            store.journal_info().expect("baseline info"),
            store.list_fills(None, None).expect("baseline fills"),
            store.list_trades(None).expect("baseline trades"),
            store.list_positions(None).expect("baseline positions"),
            store.list_trade_risks(None).expect("baseline risks"),
            store.database_state_fingerprint().expect("baseline fp"),
        )
    };

    let csv_body = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "FAIL-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,1,4200.00,0.50,0.25\n",
        "FAIL-2,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,sell,1,4205.00,0.50,0.25\n",
        "FAIL-3,2026-01-05T14:40:00Z,DEMO-B,SYN-IDX,buy,1,4206.00,0.50,0.25\n",
    );
    fs::write(&csv_path, csv_body).expect("write csv");

    // --- Failure case A: Forced SQLite abort on the 2nd fill insert ---
    // By the time FAIL-2 triggers ABORT, import_batches, import_batch_accounts, and FAIL-1
    // have ALREADY been inserted inside the transaction. Everything MUST roll back cleanly.
    {
        let raw = Connection::open(&db_path).expect("open raw to install fill trigger");
        raw.execute_batch(
            "CREATE TRIGGER trg_force_fail_second_fill
             BEFORE INSERT ON fills
             WHEN NEW.fill_id = 'FAIL-2'
             BEGIN
                 SELECT RAISE(ABORT, 'forced mid-batch fill insertion failure');
             END;",
        )
        .expect("install fill failure trigger");
    }

    {
        let mut store = JournalStore::open(&db_path).expect("open store");
        let preview = store
            .preview_csv_import_by_mapping_id(
                ImportInput::FilePath(&csv_path),
                "generic-executions-iso",
                &ImportPreviewOptions::default(),
            )
            .expect("preview succeeds");
        assert!(preview.ready_to_import);
        let expectation = ImportConfirmationExpectation::from_preview(&preview).expect("expect");

        let err = store
            .confirm_csv_import_by_mapping_id(
                ImportInput::FilePath(&csv_path),
                "generic-executions-iso",
                &ImportPreviewOptions::default(),
                &expectation,
            )
            .expect_err("forced fill failure must abort and roll back");
        assert!(
            matches!(err, StorageError::Sqlite(_))
                && err
                    .to_string()
                    .contains("forced mid-batch fill insertion failure"),
            "unexpected error: {err}"
        );
    }

    {
        let raw = Connection::open(&db_path).expect("open raw to drop fill trigger");
        raw.execute_batch("DROP TRIGGER trg_force_fail_second_fill;")
            .expect("drop fill trigger");
    }

    // Reopen and verify zero partial rows after Case A.
    {
        let store = JournalStore::open(&db_path).expect("reopen after case A");
        assert_eq!(store.journal_info().expect("info"), baseline_info);
        assert_eq!(store.list_fills(None, None).expect("fills"), baseline_fills);
        assert_eq!(store.list_trades(None).expect("trades"), baseline_trades);
        assert_eq!(
            store.list_positions(None).expect("positions"),
            baseline_positions
        );
        assert_eq!(store.list_trade_risks(None).expect("risks"), baseline_risks);
        assert!(store.list_import_batches(true).expect("batches").is_empty());
        assert_eq!(store.database_state_fingerprint().expect("fp"), baseline_fp);
        store
            .integrity_check()
            .expect("integrity check after case A");
    }

    // --- Failure case B: Forced SQLite abort during recalculation persistence ---
    // By the time INSERT INTO trades triggers ABORT, import_batches, import_batch_accounts,
    // ALL 3 CSV fills, AND DELETE FROM trades (deleting baseline trades for DEMO-A!) have
    // ALREADY executed inside the transaction. Rolling back MUST remove all 3 fills and the
    // batch AND restore baseline DEMO-A trades, legs, positions, and risks completely!
    {
        let raw = Connection::open(&db_path).expect("open raw to install trades trigger");
        raw.execute_batch(
            "CREATE TRIGGER trg_force_fail_recalc_trades
             BEFORE INSERT ON trades
             BEGIN
                 SELECT RAISE(ABORT, 'forced recalculation persistence failure');
             END;",
        )
        .expect("install trades failure trigger");
    }

    {
        let mut store = JournalStore::open(&db_path).expect("open store for case B");
        let preview = store
            .preview_csv_import_by_mapping_id(
                ImportInput::FilePath(&csv_path),
                "generic-executions-iso",
                &ImportPreviewOptions::default(),
            )
            .expect("preview succeeds");
        let expectation = ImportConfirmationExpectation::from_preview(&preview).expect("expect");

        let err = store
            .confirm_csv_import_by_mapping_id(
                ImportInput::FilePath(&csv_path),
                "generic-executions-iso",
                &ImportPreviewOptions::default(),
                &expectation,
            )
            .expect_err("forced recalculation failure must abort and roll back");
        assert!(
            matches!(err, StorageError::Sqlite(_))
                && err
                    .to_string()
                    .contains("forced recalculation persistence failure"),
            "unexpected error: {err}"
        );
    }

    {
        let raw = Connection::open(&db_path).expect("open raw to drop trades trigger");
        raw.execute_batch("DROP TRIGGER trg_force_fail_recalc_trades;")
            .expect("drop trades trigger");
    }

    // Reopen and verify zero partial rows and 100% baseline restoration after Case B.
    let mut recovered = JournalStore::open(&db_path).expect("reopen after case B");
    assert_eq!(recovered.journal_info().expect("info"), baseline_info);
    assert_eq!(
        recovered.list_fills(None, None).expect("fills"),
        baseline_fills
    );
    assert_eq!(
        recovered.list_trades(None).expect("trades"),
        baseline_trades
    );
    assert_eq!(
        recovered.list_positions(None).expect("positions"),
        baseline_positions
    );
    assert_eq!(
        recovered.list_trade_risks(None).expect("risks"),
        baseline_risks
    );
    assert!(recovered
        .list_import_batches(true)
        .expect("batches")
        .is_empty());
    assert_eq!(
        recovered.database_state_fingerprint().expect("fp"),
        baseline_fp
    );
    recovered
        .integrity_check()
        .expect("integrity check after case B");

    // Once the failure condition is cleared, the exact same import succeeds cleanly.
    let clean_preview = recovered
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("clean preview");
    let clean_expect =
        ImportConfirmationExpectation::from_preview(&clean_preview).expect("clean expect");
    let committed = recovered
        .confirm_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &clean_expect,
        )
        .expect("import succeeds after failure cleared");
    assert_eq!(committed.status, ImportCommitStatus::Committed);
    assert_eq!(committed.imported_executions, 3);
    assert_eq!(recovered.list_fills(None, None).expect("fills").len(), 5);
    assert_eq!(
        recovered.list_import_batches(false).expect("batches").len(),
        1
    );
    recovered.integrity_check().expect("final integrity check");
}

#[test]
fn undo_restores_previous_calculation_state_and_preserves_other_batches() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let mut store = JournalStore::open(&db_path).expect("open temp store");
    seed_accounts_and_instruments(&mut store);

    // Seed a manual fill on PAPER-A (import_batch_id = None) to prove undo never deletes manual fills.
    store
        .insert_fill(&NewFillInput {
            fill_id: "MAN-P1".to_string(),
            order_id: Some("ORD-MP1".to_string()),
            sequence: Some(1),
            timestamp_utc: "2026-01-05T09:00:00Z".to_string(),
            account_id: "PAPER-A".to_string(),
            contract: "SYN-IDX".to_string(),
            side: Side::Buy,
            quantity: "1".to_string(),
            price: "4150.00".to_string(),
            commission: Some("0.50".to_string()),
            fee: Some("0.25".to_string()),
        })
        .expect("seed manual PAPER-A fill");
    store.recalculate_all().expect("recalculate manual fill");

    // --- Batch 1: DEMO-A long 2 -> partial close 1 (leaves Long 1 open) + DEMO-B short 1 ---
    let batch1_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "B1-A1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,2,4200.00,1.00,0.50\n",
        "B1-A2,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,sell,1,4204.00,0.50,0.25\n",
        "B1-B1,2026-01-05T14:32:00Z,DEMO-B,SYN-IDX,sell,1,4210.00,0.50,0.25\n",
    );
    let p1 = store
        .preview_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "batch1.csv",
                bytes: batch1_csv.as_bytes(),
            },
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("preview batch 1");
    let e1 = ImportConfirmationExpectation::from_preview(&p1).expect("expect batch 1");
    let c1 = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "batch1.csv",
                bytes: batch1_csv.as_bytes(),
            },
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &e1,
        )
        .expect("confirm batch 1");
    let batch1_id = c1.batch.as_ref().expect("batch 1").batch_id.clone();

    // Attach initial risk on DEMO-A's opening fill B1-A1 and recalculate so R-multiple is active.
    store
        .upsert_trade_risk(&TradeRiskInput {
            expected_identity: TradeIdentity {
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                opening_fill_id: "B1-A1".to_string(),
                opening_side: PositionSide::Long,
                opening_role: LegRole::Open,
                opening_quantity: "2".to_string(),
                currency: "USD".to_string(),
            },
            initial_risk: Some("9.25".to_string()),
        })
        .expect("attach trade risk on B1-A1");
    let calc_after_b1 = store
        .recalculate_all()
        .expect("recalculate after batch 1 + risk");

    let fills_after_b1 = store.list_fills(None, None).expect("fills after b1");
    let trades_after_b1 = store.list_trades(None).expect("trades after b1");
    let positions_after_b1 = store.list_positions(None).expect("positions after b1");
    let risks_after_b1 = store.list_trade_risks(None).expect("risks after b1");
    let demo_a_trade_b1 = trades_after_b1
        .iter()
        .find(|t| t.account_id == "DEMO-A")
        .expect("DEMO-A trade");
    assert_eq!(demo_a_trade_b1.status, TradeStatus::Open);
    assert_eq!(demo_a_trade_b1.realized_gross_pnl, dec("20"));
    assert_eq!(
        demo_a_trade_b1.realized_net_pnl,
        MonetaryAmount::Known(dec("18.5"))
    );
    assert_eq!(demo_a_trade_b1.r_multiple, RMultiple::Calculated(dec("2")));

    // --- Batch 2: Overlapping CSV with B1-A2 duplicate, reversal + missing fee on DEMO-A,
    // historical backfill on DEMO-A before B1-A1, and close on DEMO-B ---
    let batch2_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "B1-A2,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,sell,1,4204.00,0.50,0.25\n",
        "B2-A0,2026-01-05T14:00:00Z,DEMO-A,SYN-IDX,sell,1,4195.00,0.50,0.25\n",
        "B2-A3,2026-01-05T14:40:00Z,DEMO-A,SYN-IDX,sell,3,4208.00,1.50,\n",
        "B2-B2,2026-01-05T14:45:00Z,DEMO-B,SYN-IDX,buy,1,4206.00,0.50,0.25\n",
    );
    let p2 = store
        .preview_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "batch2.csv",
                bytes: batch2_csv.as_bytes(),
            },
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("preview batch 2");
    assert_eq!(p2.summary.duplicate_in_database_executions, 1);
    assert_eq!(p2.summary.new_executions, 3);
    let e2 = ImportConfirmationExpectation::from_preview(&p2).expect("expect batch 2");
    let c2 = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "batch2.csv",
                bytes: batch2_csv.as_bytes(),
            },
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &e2,
        )
        .expect("confirm batch 2");
    assert_eq!(c2.status, ImportCommitStatus::Committed);
    assert_eq!(c2.imported_executions, 3);
    assert_eq!(c2.duplicate_in_database_executions, 1);
    let batch2_id = c2.batch.as_ref().expect("batch 2").batch_id.clone();

    // Confirm Batch 2 genuinely altered calculation state and invalidated B1-A1's opening anchor via B2-A0.
    assert_ne!(
        store.list_trades(None).expect("trades after b2"),
        trades_after_b1
    );
    assert_ne!(
        store.list_positions(None).expect("positions after b2"),
        positions_after_b1
    );
    assert_eq!(
        store.list_trade_risks(Some("DEMO-A")).expect("risks")[0].trade_id,
        None,
        "earlier backfill B2-A0 turned B1-A1 into a reversal and cleared trade_id"
    );

    // --- Undo Batch 2: must restore exact calculation state after Batch 1 ---
    let undo2 = store
        .undo_import_batch(&batch2_id)
        .expect("undo batch 2 succeeds");
    assert_eq!(undo2.batch.batch_id, batch2_id);
    assert_eq!(undo2.batch.status, ImportBatchStatus::Undone);
    assert!(undo2.batch.undone_at_utc.is_some());
    assert_eq!(undo2.removed_executions, 3);
    assert_eq!(
        undo2.affected_accounts,
        vec!["DEMO-A".to_string(), "DEMO-B".to_string()]
    );

    // Exact restoration assertions: fills, trades, positions, trade risks, and full CalculationOutput.
    assert_eq!(
        store.list_fills(None, None).expect("fills after undo 2"),
        fills_after_b1
    );
    assert_eq!(
        store.list_trades(None).expect("trades after undo 2"),
        trades_after_b1
    );
    assert_eq!(
        store.list_positions(None).expect("positions after undo 2"),
        positions_after_b1
    );
    assert_eq!(
        store.list_trade_risks(None).expect("risks after undo 2"),
        risks_after_b1
    );
    assert_eq!(
        store.recalculate_all().expect("recalc after undo 2"),
        calc_after_b1
    );

    // Double-undo of Batch 2 must fail cleanly without touching anything.
    let double_undo_err = store
        .undo_import_batch(&batch2_id)
        .expect_err("double undo must fail");
    assert!(matches!(
        double_undo_err,
        StorageError::ImportBatchAlreadyUndone { .. }
    ));

    // Batch 2 CSV can now be re-imported cleanly because its executions were removed by undo.
    let p2_again = store
        .preview_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "batch2.csv",
                bytes: batch2_csv.as_bytes(),
            },
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("re-preview batch 2 after undo");
    assert!(p2_again.ready_to_import);
    assert_eq!(p2_again.summary.new_executions, 3);
    assert_eq!(p2_again.summary.duplicate_in_database_executions, 1);

    // --- Batch 3 on DEMO-A + undo OLDER Batch 1 -> Batch 3 & manual PAPER-A stay intact ---
    let batch3_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "B3-A1,2026-01-06T14:30:00Z,DEMO-A,SYN-IDX,buy,1,4220.00,0.50,0.25\n",
        "B3-A2,2026-01-06T14:40:00Z,DEMO-A,SYN-IDX,sell,1,4226.00,0.50,0.25\n",
    );
    let p3 = store
        .preview_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "batch3.csv",
                bytes: batch3_csv.as_bytes(),
            },
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("preview batch 3");
    let e3 = ImportConfirmationExpectation::from_preview(&p3).expect("expect batch 3");
    let c3 = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "batch3.csv",
                bytes: batch3_csv.as_bytes(),
            },
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &e3,
        )
        .expect("confirm batch 3");
    let batch3_id = c3.batch.as_ref().expect("batch 3").batch_id.clone();

    let undo1 = store
        .undo_import_batch(&batch1_id)
        .expect("undo older batch 1");
    assert_eq!(undo1.removed_executions, 3);
    assert_eq!(undo1.batch.status, ImportBatchStatus::Undone);

    // Remaining fills: manual PAPER-A (1) + Batch 3 DEMO-A (2) = 3 fills; DEMO-B has 0.
    let remaining_fills = store.list_fills(None, None).expect("remaining fills");
    assert_eq!(remaining_fills.len(), 3);
    assert_eq!(
        remaining_fills
            .iter()
            .filter(|f| f.import_batch_id.as_deref() == Some(batch3_id.as_str()))
            .count(),
        2
    );
    assert_eq!(
        remaining_fills
            .iter()
            .filter(|f| f.import_batch_id.is_none() && f.account_id == "PAPER-A")
            .count(),
        1
    );
    assert!(store
        .list_fills(Some("DEMO-B"), None)
        .expect("DEMO-B fills")
        .is_empty());

    let demo_a_trades = store.list_trades(Some("DEMO-A")).expect("DEMO-A trades");
    assert_eq!(demo_a_trades.len(), 1);
    assert_eq!(demo_a_trades[0].status, TradeStatus::Closed);
    assert_eq!(demo_a_trades[0].realized_gross_pnl, dec("30"));
    assert_eq!(
        demo_a_trades[0].realized_net_pnl,
        MonetaryAmount::Known(dec("28.5"))
    );
    assert_eq!(
        store.list_positions(Some("PAPER-A")).expect("PAPER-A pos")[0].side,
        PositionSide::Long
    );

    // Committed batch list contains ONLY Batch 3; full history includes all 3 batches.
    let committed_batches = store.list_import_batches(false).expect("committed batches");
    assert_eq!(committed_batches.len(), 1);
    assert_eq!(committed_batches[0].batch_id, batch3_id);
    assert_eq!(
        store.list_import_batches(true).expect("all batches").len(),
        3
    );

    // Forced failure mid-undo rolls back completely (Batch 3 fills & status preserved!).
    let pre_failed_undo_fp = store
        .database_state_fingerprint()
        .expect("fp before failed undo");
    drop(store);
    {
        let raw = Connection::open(&db_path).expect("open raw for undo trigger");
        raw.execute_batch(
            "CREATE TRIGGER trg_force_fail_undo_status
             BEFORE UPDATE ON import_batches
             BEGIN
                 SELECT RAISE(ABORT, 'forced undo status update failure');
             END;",
        )
        .expect("install undo failure trigger");
    }
    {
        let mut store = JournalStore::open(&db_path).expect("reopen for failed undo");
        let err = store
            .undo_import_batch(&batch3_id)
            .expect_err("forced undo failure must roll back");
        assert!(err
            .to_string()
            .contains("forced undo status update failure"));
    }
    {
        let raw = Connection::open(&db_path).expect("drop undo trigger");
        raw.execute_batch("DROP TRIGGER trg_force_fail_undo_status;")
            .expect("drop trigger");
    }
    let store = JournalStore::open(&db_path).expect("reopen after failed undo");
    assert_eq!(
        store
            .database_state_fingerprint()
            .expect("fp after failed undo"),
        pre_failed_undo_fp
    );
    assert_eq!(
        store
            .get_import_batch(&batch3_id)
            .expect("get b3")
            .expect("b3 exists")
            .status,
        ImportBatchStatus::Committed
    );
    assert_eq!(store.list_fills(None, None).expect("fills intact").len(), 3);
    store.integrity_check().expect("integrity check");
}

#[test]
fn confirmation_rejects_database_change_input_change_and_unanswered_preview_blockers() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let csv_path = temp_dir.path().join("synthetic_guards.csv");

    let mut store = JournalStore::open(&db_path).expect("open temp store");
    seed_accounts_and_instruments(&mut store);

    let clean_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "G-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,1,4200.00,0.50,0.25\n",
    );
    fs::write(&csv_path, clean_csv).expect("write csv");

    // 1. Instrument update between preview and confirmation -> DATABASE_STATE_CHANGED.
    let preview_before_inst_change = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("preview before inst change");
    let expect_before_inst =
        ImportConfirmationExpectation::from_preview(&preview_before_inst_change).expect("expect");

    store
        .update_instrument(&UpdateInstrumentInput {
            symbol: "SYN-IDX".to_string(),
            root_symbol: "SYN-IDX".to_string(),
            name: "Synthetic Index Updated".to_string(),
            asset_class: AssetClass::Future,
            currency: "USD".to_string(),
            multiplier: "10".to_string(),
            tick_size: Some("0.25".to_string()),
        })
        .expect("update multiplier between preview and confirm");

    let inst_err = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &expect_before_inst,
        )
        .expect_err("multiplier change between preview and confirm must fail");
    assert!(matches!(
        inst_err,
        StorageError::DatabaseStateChanged { .. }
    ));
    assert!(store.list_fills(None, None).expect("no fills").is_empty());

    // 1b. Concurrent write from a second JournalStore connection between preview and confirm -> DATABASE_STATE_CHANGED.
    let preview_before_other_conn = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("preview before external connection write");
    let expect_before_other_conn =
        ImportConfirmationExpectation::from_preview(&preview_before_other_conn).expect("expect");
    {
        let mut other_conn = JournalStore::open(&db_path).expect("open second connection");
        other_conn
            .create_account(&CreateAccountInput {
                account_id: "EXT-CONN".to_string(),
                display_name: "External Connection Account".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            })
            .expect("write from second connection");
    }
    let ext_conn_err = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &expect_before_other_conn,
        )
        .expect_err("external connection write between preview and confirm must fail");
    assert!(matches!(
        ext_conn_err,
        StorageError::DatabaseStateChanged { .. }
    ));
    assert!(store.list_fills(None, None).expect("no fills").is_empty());

    // 2. Stored mapping change between preview and confirmation -> DATABASE_STATE_CHANGED.
    let mut custom_mapping = get_builtin_csv_mapping("generic-executions-iso").expect("iso");
    custom_mapping.mapping_id = "guard-custom-mapping".to_string();
    custom_mapping.name = "Guard Custom v1".to_string();
    store
        .save_import_mapping(&SaveImportMappingInput {
            mapping_json: custom_mapping.to_json_pretty().expect("serialize"),
        })
        .expect("save custom v1");

    let preview_before_map_change = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "guard-custom-mapping",
            &ImportPreviewOptions::default(),
        )
        .expect("preview before mapping change");
    let expect_before_map =
        ImportConfirmationExpectation::from_preview(&preview_before_map_change).expect("expect");

    custom_mapping.name = "Guard Custom v2".to_string();
    store
        .save_import_mapping(&SaveImportMappingInput {
            mapping_json: custom_mapping.to_json_pretty().expect("serialize"),
        })
        .expect("save custom v2");

    let map_err = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "guard-custom-mapping",
            &ImportPreviewOptions::default(),
            &expect_before_map,
        )
        .expect_err("mapping edit between preview and confirm must fail");
    assert!(matches!(map_err, StorageError::DatabaseStateChanged { .. }));

    // 3. CSV file edited on disk between preview and confirmation -> IMPORT_INPUT_CHANGED.
    let preview_before_csv_edit = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("preview before csv edit");
    let expect_before_csv =
        ImportConfirmationExpectation::from_preview(&preview_before_csv_edit).expect("expect");

    fs::write(
        &csv_path,
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
            "G-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,2,4200.00,0.50,0.25\n",
        ),
    )
    .expect("modify csv on disk");

    let input_err = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &expect_before_csv,
        )
        .expect_err("modified csv between preview and confirm must fail");
    assert!(matches!(input_err, StorageError::ImportInputChanged { .. }));
    assert!(store.list_fills(None, None).expect("no fills").is_empty());

    // 4. Preview decision mismatch when options differ between preview and confirmation.
    let default_acc_csv = concat!(
        "fill_id,timestamp,contract,side,quantity,price\n",
        "G-DEF,2026-01-05T14:30:00Z,SYN-IDX,buy,1,4200.00\n",
    );
    let preview_acc_a = store
        .preview_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "default_acc.csv",
                bytes: default_acc_csv.as_bytes(),
            },
            "generic-executions-iso",
            &ImportPreviewOptions {
                default_account_id: Some("DEMO-A".to_string()),
                ..Default::default()
            },
        )
        .expect("preview DEMO-A");
    let expect_acc_a =
        ImportConfirmationExpectation::from_preview(&preview_acc_a).expect("expect DEMO-A");
    let decision_err = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "default_acc.csv",
                bytes: default_acc_csv.as_bytes(),
            },
            "generic-executions-iso",
            &ImportPreviewOptions {
                default_account_id: Some("DEMO-B".to_string()),
                ..Default::default()
            },
            &expect_acc_a,
        )
        .expect_err("changing default account between preview and confirm must fail");
    assert!(matches!(
        decision_err,
        StorageError::PreviewDecisionMismatch { .. }
    ));

    // 5. Unanswered DST / timezone question blocks confirmation; answering resolves & commits.
    let dst_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price\n",
        "G-DST,2026-11-01 01:30:00,DEMO-A,SYN-IDX,buy,1,4200.00\n",
    );
    let dst_opts_unanswered = ImportPreviewOptions {
        timezone_override: Some("America/New_York".to_string()),
        ..Default::default()
    };
    let dst_preview_unanswered = store
        .preview_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "dst.csv",
                bytes: dst_csv.as_bytes(),
            },
            "generic-executions-iso",
            &dst_opts_unanswered,
        )
        .expect("unanswered dst preview");
    assert!(!dst_preview_unanswered.ready_to_import);
    let dst_expect_unanswered =
        ImportConfirmationExpectation::from_preview(&dst_preview_unanswered).expect("expect");
    let dst_err = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "dst.csv",
                bytes: dst_csv.as_bytes(),
            },
            "generic-executions-iso",
            &dst_opts_unanswered,
            &dst_expect_unanswered,
        )
        .expect_err("unanswered DST question must block confirm");
    assert!(matches!(
        dst_err,
        StorageError::ImportBlockedByPendingQuestions { count: 1 }
    ));

    let mut dst_resolutions = BTreeMap::new();
    dst_resolutions.insert(
        "dst-fold:line-2:timestamp".to_string(),
        DstResolutionChoice::Later,
    );
    let dst_opts_answered = ImportPreviewOptions {
        timezone_override: Some("America/New_York".to_string()),
        dst_resolutions,
        ..Default::default()
    };
    let dst_preview_answered = store
        .preview_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "dst.csv",
                bytes: dst_csv.as_bytes(),
            },
            "generic-executions-iso",
            &dst_opts_answered,
        )
        .expect("answered dst preview");
    assert!(dst_preview_answered.ready_to_import);
    let dst_expect_answered =
        ImportConfirmationExpectation::from_preview(&dst_preview_answered).expect("expect");
    let dst_commit = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "dst.csv",
                bytes: dst_csv.as_bytes(),
            },
            "generic-executions-iso",
            &dst_opts_answered,
            &dst_expect_answered,
        )
        .expect("answered DST import commits");
    assert_eq!(dst_commit.status, ImportCommitStatus::Committed);
    assert_eq!(
        store.list_fills(Some("DEMO-A"), None).expect("fills")[0].timestamp_utc,
        "2026-11-01T06:30:00Z"
    );

    // 6. Invalid row blocks confirmation with exact line number.
    let invalid_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price\n",
        "OK-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,1,4200\n",
        "BAD-2,2026-01-05T14:31:00Z,DEMO-A,SYN-IDX,buy,-1,4200\n",
    );
    let inv_preview = store
        .preview_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "invalid.csv",
                bytes: invalid_csv.as_bytes(),
            },
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("invalid preview");
    let inv_expect = ImportConfirmationExpectation::from_preview(&inv_preview).expect("expect");
    let inv_err = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "invalid.csv",
                bytes: invalid_csv.as_bytes(),
            },
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &inv_expect,
        )
        .expect_err("invalid row must block confirm");
    assert!(matches!(
        inv_err,
        StorageError::ImportBlockedByInvalidRows {
            count: 1,
            first_line_number: 3
        }
    ));

    // 7. Missing account and missing instrument block both preview readiness and confirmation.
    let missing_acc_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price\n",
        "MA-1,2026-01-05T14:30:00Z,NO-SUCH-ACC,SYN-IDX,buy,1,4200\n",
    );
    let ma_preview = store
        .preview_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "missing_acc.csv",
                bytes: missing_acc_csv.as_bytes(),
            },
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("missing acc preview");
    assert!(!ma_preview.ready_to_import);
    let ma_expect = ImportConfirmationExpectation::from_preview(&ma_preview).expect("expect");
    let ma_err = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "missing_acc.csv",
                bytes: missing_acc_csv.as_bytes(),
            },
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &ma_expect,
        )
        .expect_err("missing account must block confirm");
    assert!(matches!(
        ma_err,
        StorageError::ImportBlockedByMissingAccounts { ref accounts }
            if accounts == &vec!["NO-SUCH-ACC".to_string()]
    ));

    let missing_inst_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price\n",
        "MI-1,2026-01-05T14:30:00Z,DEMO-A,NO-SUCH-INST,buy,1,4200\n",
    );
    let mi_preview = store
        .preview_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "missing_inst.csv",
                bytes: missing_inst_csv.as_bytes(),
            },
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("missing inst preview");
    assert!(!mi_preview.ready_to_import);
    let mi_expect = ImportConfirmationExpectation::from_preview(&mi_preview).expect("expect");
    let mi_err = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "missing_inst.csv",
                bytes: missing_inst_csv.as_bytes(),
            },
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &mi_expect,
        )
        .expect_err("missing instrument must block confirm");
    assert!(matches!(
        mi_err,
        StorageError::ImportBlockedByMissingInstruments { ref instruments }
            if instruments == &vec!["NO-SUCH-INST".to_string()]
    ));

    store.integrity_check().expect("integrity check");
}

#[test]
fn completed_trade_confirm_undo_and_readonly_phase7_gate_preserve_invariants() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");

    let batch_id = {
        let mut store = JournalStore::open(&db_path).expect("open temp store");
        seed_accounts_and_instruments(&mut store);

        let completed_csv = concat!(
            "trade_id,account_id,contract,direction,quantity,entry_time,entry_price,exit_time,exit_price,commission,fee\n",
            "CT-1,DEMO-A,SYN-IDX,Long,2,2026-01-05T14:30:00Z,4200.25,2026-01-05T14:35:00Z,4204.25,1.01,0.50\n",
        );
        let preview = store
            .preview_csv_import_by_mapping_id(
                ImportInput::Bytes {
                    label: "completed.csv",
                    bytes: completed_csv.as_bytes(),
                },
                "generic-completed-trades",
                &ImportPreviewOptions::default(),
            )
            .expect("completed trade preview");
        assert!(preview.ready_to_import);
        assert_eq!(preview.summary.new_executions, 2);

        let expectation = ImportConfirmationExpectation::from_preview(&preview).expect("expect");
        let committed = store
            .confirm_csv_import_by_mapping_id(
                ImportInput::Bytes {
                    label: "completed.csv",
                    bytes: completed_csv.as_bytes(),
                },
                "generic-completed-trades",
                &ImportPreviewOptions::default(),
                &expectation,
            )
            .expect("completed trade confirm");
        assert_eq!(committed.status, ImportCommitStatus::Committed);
        assert_eq!(committed.imported_executions, 2);

        let calc = committed.calculation.as_ref().expect("calc");
        assert_eq!(calc.trades.len(), 1);
        assert_eq!(calc.trades[0].realized_gross_pnl, dec("40"));
        assert_eq!(
            calc.trades[0].realized_net_pnl,
            MonetaryAmount::Known(dec("38.49"))
        );

        committed.batch.expect("batch").batch_id
    };

    // Phase 7 read-only open on cleanly closed v3 database must not modify a single byte or create sidecars.
    assert!(!wal_sidecars_exist(&db_path));
    let hash_before = file_sha256(&db_path);
    {
        let ro = JournalStore::open_readonly(&db_path).expect("open v3 readonly");
        assert_eq!(ro.list_import_batches(false).expect("ro batches").len(), 1);
        assert_eq!(ro.list_fills(None, None).expect("ro fills").len(), 2);
        let ro_preview = ro
            .preview_csv_import_by_mapping_id(
                ImportInput::Bytes {
                    label: "completed.csv",
                    bytes: concat!(
                        "trade_id,account_id,contract,direction,quantity,entry_time,entry_price,exit_time,exit_price,commission,fee\n",
                        "CT-1,DEMO-A,SYN-IDX,Long,2,2026-01-05T14:30:00Z,4200.25,2026-01-05T14:35:00Z,4204.25,1.01,0.50\n",
                    )
                    .as_bytes(),
                },
                "generic-completed-trades",
                &ImportPreviewOptions::default(),
            )
            .expect("ro preview on v3");
        assert_eq!(ro_preview.summary.new_executions, 0);
        assert_eq!(ro_preview.summary.duplicate_in_database_executions, 2);
    }
    assert_eq!(file_sha256(&db_path), hash_before);
    assert!(!wal_sidecars_exist(&db_path));

    // Reopen writable, undo completed-trade batch, and verify clean empty state and deletable account.
    let mut store = JournalStore::open(&db_path).expect("reopen writable");
    let undo = store
        .undo_import_batch(&batch_id)
        .expect("undo completed batch");
    assert_eq!(undo.removed_executions, 2);
    assert!(store.list_fills(None, None).expect("fills").is_empty());
    assert!(store.list_trades(None).expect("trades").is_empty());
    assert!(store.list_positions(None).expect("positions").is_empty());
    // Account can be deleted after undo because no fills reference it.
    assert!(store
        .delete_account("DEMO-A")
        .expect("delete DEMO-A after undo"));
    store.integrity_check().expect("integrity check");
}

#[test]
fn confirmation_rejects_different_csv_or_empty_preview_fingerprints() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let csv_a_path = temp_dir.path().join("synthetic_demo_a.csv");
    let csv_b_path = temp_dir.path().join("synthetic_demo_b.csv");

    let mut store = JournalStore::open(&db_path).expect("open temp store");
    seed_accounts_and_instruments(&mut store);

    let csv_a = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "A-01,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,1,4200.00,0.50,0.25\n",
        "A-02,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,sell,1,4204.00,0.50,0.25\n",
    );
    let csv_b = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "B-01,2026-01-05T14:30:00Z,DEMO-B,SYN-IDX,buy,2,4210.00,1.00,0.50\n",
        "B-02,2026-01-05T14:35:00Z,DEMO-B,SYN-IDX,sell,2,4212.00,1.00,0.50\n",
    );
    fs::write(&csv_a_path, csv_a).expect("write DEMO-A csv");
    fs::write(&csv_b_path, csv_b).expect("write DEMO-B csv");

    let preview_a = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_a_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("preview DEMO-A csv");
    assert!(preview_a.ready_to_import);
    let expect_a = ImportConfirmationExpectation::from_preview(&preview_a).expect("expect DEMO-A");

    // 1. Confirming DEMO-B's CSV using DEMO-A's preview expectation must fail with IMPORT_INPUT_CHANGED.
    let diff_csv_err = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_b_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &expect_a,
        )
        .expect_err("confirming different CSV than previewed must fail");
    assert!(matches!(
        diff_csv_err,
        StorageError::ImportInputChanged { .. }
    ));

    // 2. Empty source fingerprint is rejected at the confirmation boundary.
    let empty_source_expect = ImportConfirmationExpectation {
        expected_database_state_fingerprint: expect_a.expected_database_state_fingerprint.clone(),
        expected_source_sha256: String::new(),
        expected_decision_fingerprint: expect_a.expected_decision_fingerprint.clone(),
    };
    let empty_src_err = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_b_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &empty_source_expect,
        )
        .expect_err("empty expected_source_sha256 must fail");
    assert!(matches!(
        empty_src_err,
        StorageError::Validation {
            field: "expected_source_sha256",
            ..
        }
    ));

    // 3. Empty decision fingerprint is rejected at the confirmation boundary.
    let csv_b_sha = sha256_hex(csv_b.as_bytes());
    let empty_decision_expect = ImportConfirmationExpectation {
        expected_database_state_fingerprint: expect_a.expected_database_state_fingerprint.clone(),
        expected_source_sha256: csv_b_sha.clone(),
        expected_decision_fingerprint: String::new(),
    };
    let empty_dec_err = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_b_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &empty_decision_expect,
        )
        .expect_err("empty expected_decision_fingerprint must fail");
    assert!(matches!(
        empty_dec_err,
        StorageError::Validation {
            field: "expected_decision_fingerprint",
            ..
        }
    ));

    // 4. Matching DB and source fingerprints with mismatched decision fingerprint fails.
    let mismatched_decision_expect = ImportConfirmationExpectation {
        expected_database_state_fingerprint: expect_a.expected_database_state_fingerprint.clone(),
        expected_source_sha256: csv_b_sha,
        expected_decision_fingerprint: expect_a.expected_decision_fingerprint.clone(),
    };
    let dec_mismatch_err = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_b_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &mismatched_decision_expect,
        )
        .expect_err("mismatched decision fingerprint must fail");
    assert!(matches!(
        dec_mismatch_err,
        StorageError::PreviewDecisionMismatch { .. }
    ));

    // 5. Deserializing an expectation JSON that omits source or decision fingerprints must fail.
    let omitted_both = serde_json::json!({
        "expectedDatabaseStateFingerprint": expect_a.expected_database_state_fingerprint,
    });
    assert!(
        serde_json::from_value::<ImportConfirmationExpectation>(omitted_both).is_err(),
        "omitting source and decision fingerprints must fail deserialization"
    );

    assert!(store.list_fills(None, None).expect("fills").is_empty());
    assert!(store.list_import_batches(true).expect("batches").is_empty());
    store.integrity_check().expect("integrity check");
}

#[test]
fn confirmation_rejects_persisted_batch_metadata_mutation_from_second_connection() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let csv1_path = temp_dir.path().join("synthetic_batch1.csv");
    let csv2_path = temp_dir.path().join("synthetic_batch2.csv");

    let mut store = JournalStore::open(&db_path).expect("open temp store");
    seed_accounts_and_instruments(&mut store);

    let csv1 = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "M1-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,1,4200.00,0.50,0.25\n",
        "M1-2,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,sell,1,4202.00,0.50,0.25\n",
    );
    let csv2 = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "M2-1,2026-01-05T15:00:00Z,DEMO-B,SYN-IDX,buy,1,4205.00,0.50,0.25\n",
        "M2-2,2026-01-05T15:05:00Z,DEMO-B,SYN-IDX,sell,1,4208.00,0.50,0.25\n",
    );
    fs::write(&csv1_path, csv1).expect("write csv1");
    fs::write(&csv2_path, csv2).expect("write csv2");

    let p1 = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv1_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("preview batch 1");
    let e1 = ImportConfirmationExpectation::from_preview(&p1).expect("expect 1");
    let c1 = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv1_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &e1,
        )
        .expect("commit batch 1");
    let batch1_id = c1.batch.expect("batch 1").batch_id;

    // Preview batch 2 before external metadata mutation.
    let p2 = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv2_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("preview batch 2");
    let e2 = ImportConfirmationExpectation::from_preview(&p2).expect("expect 2");

    // Mutate persisted batch metadata (`source_label`) via a second SQLite connection.
    {
        let external = Connection::open(&db_path).expect("open second connection");
        external
            .execute(
                "UPDATE import_batches SET source_label = 'renamed_batch1.csv' WHERE batch_id = ?1;",
                [&batch1_id],
            )
            .expect("mutate source_label via second connection");
    }

    let err = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv2_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &e2,
        )
        .expect_err("mutating persisted batch source_label must trigger DATABASE_STATE_CHANGED");
    assert!(matches!(err, StorageError::DatabaseStateChanged { .. }));
    assert!(store
        .list_fills(Some("DEMO-B"), None)
        .expect("DEMO-B fills")
        .is_empty());
    assert_eq!(store.list_import_batches(true).expect("batches").len(), 1);

    // Also verify mutating `mapping_name` on an existing batch is detected.
    let p2_retry = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv2_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("re-preview batch 2");
    let e2_retry = ImportConfirmationExpectation::from_preview(&p2_retry).expect("expect 2 retry");
    {
        let external = Connection::open(&db_path).expect("open second connection");
        external
            .execute(
                "UPDATE import_batches SET mapping_name = 'Altered Mapping Label' WHERE batch_id = ?1;",
                [&batch1_id],
            )
            .expect("mutate mapping_name via second connection");
    }
    let err2 = store
        .confirm_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv2_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
            &e2_retry,
        )
        .expect_err("mutating persisted batch mapping_name must trigger DATABASE_STATE_CHANGED");
    assert!(matches!(err2, StorageError::DatabaseStateChanged { .. }));
    assert!(store
        .list_fills(Some("DEMO-B"), None)
        .expect("DEMO-B fills")
        .is_empty());
    store.integrity_check().expect("integrity check");
}
