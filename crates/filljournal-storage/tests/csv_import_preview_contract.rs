use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use filljournal_calc::{Decimal, MonetaryAmount, Side};
use filljournal_import::{
    get_builtin_csv_mapping, DstResolutionChoice, DuplicateStatus, ExecutionOrigin, ImportInput,
    ImportPreviewOptions, ImportQuestion, PreviewRowStatus, PreviewSimulation,
};
use filljournal_storage::{
    sha256_hex, AccountKind, AssetClass, CreateAccountInput, CreateInstrumentInput, JournalStore,
    NewFillInput, SaveImportMappingInput, StorageError,
};
use rusqlite::{Connection, OpenFlags};
use tempfile::TempDir;

fn file_sha256(path: &Path) -> String {
    sha256_hex(&fs::read(path).expect("read bytes for sha256"))
}

fn wal_sidecars_exist(db_path: &Path) -> bool {
    let wal = format!("{}-wal", db_path.display());
    let shm = format!("{}-shm", db_path.display());
    let journal = format!("{}-journal", db_path.display());
    Path::new(&wal).exists() || Path::new(&shm).exists() || Path::new(&journal).exists()
}

fn seed_two_accounts_and_instrument(store: &mut JournalStore) {
    store
        .create_account(&CreateAccountInput {
            account_id: "DEMO-A".to_string(),
            display_name: "Demo Primary".to_string(),
            account_kind: AccountKind::Demo,
            base_currency: "USD".to_string(),
            broker: Some("Synthetic Broker".to_string()),
            notes: None,
        })
        .expect("create DEMO-A");
    store
        .create_account(&CreateAccountInput {
            account_id: "DEMO-B".to_string(),
            display_name: "Demo Secondary".to_string(),
            account_kind: AccountKind::Paper,
            base_currency: "USD".to_string(),
            broker: Some("Synthetic Broker".to_string()),
            notes: None,
        })
        .expect("create DEMO-B");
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
        .insert_fill(&NewFillInput {
            fill_id: "EXEC-100".to_string(),
            order_id: Some("ORD-100".to_string()),
            sequence: Some(1),
            timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-IDX".to_string(),
            side: Side::Buy,
            quantity: "2".to_string(),
            price: "4200.00".to_string(),
            commission: Some("1.00".to_string()),
            fee: Some("0.50".to_string()),
        })
        .expect("seed existing fill on DEMO-A");
    store.recalculate_all().expect("recalculate seeded DB");
}

#[test]
fn contract_preview_never_writes_to_sqlite_and_detects_per_account_duplicates() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let csv_path = temp_dir.path().join("synthetic_executions.csv");

    {
        let mut store = JournalStore::open(&db_path).expect("open temp store");
        seed_two_accounts_and_instrument(&mut store);

        // Save a custom declarative JSON mapping so we also verify stored mapping persistence.
        let mut custom = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
        custom.mapping_id = "stored-synthetic-csv".to_string();
        custom.name = "Stored Synthetic Execution Mapping".to_string();
        let saved = store
            .save_import_mapping(&SaveImportMappingInput {
                mapping_json: custom.to_json_pretty().expect("serialize"),
            })
            .expect("save declarative JSON mapping");
        assert!(!saved.is_built_in);
        assert_eq!(saved.mapping_id, "stored-synthetic-csv");
    }

    // Write synthetic CSV file:
    // Line 2: EXEC-100 on DEMO-A -> Duplicate in DB
    // Line 3: EXEC-100 on DEMO-B -> NEW (same identifier on different account is NOT duplicate!)
    // Line 4: EXEC-101 on DEMO-A -> NEW (closes DEMO-A's 2-contract long for +40 gross / +37 net)
    // Line 5: EXEC-BAD on DEMO-A -> Invalid price on line 5
    let csv_body = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "EXEC-100,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,2,4200.00,1.00,0.50\n",
        "EXEC-100,2026-01-05T14:30:00Z,DEMO-B,SYN-IDX,buy,1,4200.00,0.50,0.25\n",
        "EXEC-101,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,sell,2,4204.00,1.00,0.50\n",
        "EXEC-BAD,2026-01-05T14:36:00Z,DEMO-A,SYN-IDX,sell,1,not-decimal,0.50,0.25\n",
    );
    fs::write(&csv_path, csv_body).expect("write synthetic csv");

    // 1. Run preview against a strictly read-only handle: DB bytes and sidecars must not change!
    assert!(!wal_sidecars_exist(&db_path));
    let db_hash_before = file_sha256(&db_path);

    let ro_store = JournalStore::open_readonly(&db_path).expect("open read-only store");
    let ro_changes_before = ro_store.total_changes();
    let ro_preview = ro_store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "stored-synthetic-csv",
            &ImportPreviewOptions::default(),
        )
        .expect("read-only preview succeeds");
    assert_eq!(ro_store.total_changes(), ro_changes_before);
    drop(ro_store);

    assert_eq!(
        file_sha256(&db_path),
        db_hash_before,
        "preview on read-only DB handle must leave SQLite file byte-for-byte identical"
    );
    assert!(
        !wal_sidecars_exist(&db_path),
        "read-only preview must not create -wal or -shm sidecar files"
    );

    // Verify preview classification and simulated filljournal-calc result.
    assert_eq!(ro_preview.summary.total_data_rows, 4);
    assert_eq!(ro_preview.summary.new_rows, 2);
    assert_eq!(ro_preview.summary.duplicate_rows, 1);
    assert_eq!(ro_preview.summary.invalid_rows, 1);
    assert_eq!(ro_preview.summary.new_executions, 2);
    assert_eq!(ro_preview.summary.duplicate_in_database_executions, 1);
    assert_eq!(
        ro_preview.rows[0].executions[0].duplicate_status,
        DuplicateStatus::ExistingInDatabase
    );
    assert_eq!(
        ro_preview.rows[1].executions[0].duplicate_status,
        DuplicateStatus::New
    );
    assert_eq!(ro_preview.rows[3].line_number, 5);
    assert_eq!(ro_preview.rows[3].status, PreviewRowStatus::Invalid);

    match &ro_preview.simulation {
        PreviewSimulation::Calculated {
            existing_fill_count,
            new_fill_count,
            output,
            ..
        } => {
            assert_eq!(*existing_fill_count, 1);
            assert_eq!(*new_fill_count, 2);
            let demo_a_summary = output
                .account_currency_summary("DEMO-A", "USD")
                .expect("DEMO-A simulated summary");
            assert_eq!(
                demo_a_summary.realized_gross_pnl,
                Decimal::from_str_exact("40").expect("valid")
            );
            assert_eq!(
                demo_a_summary.realized_net_pnl,
                MonetaryAmount::Known(Decimal::from_str_exact("37").expect("valid"))
            );
        }
        other => panic!("expected Calculated simulation, got {other:?}"),
    }

    // 2. Also run preview against a writable JournalStore handle and prove zero writes happened.
    let store = JournalStore::open(&db_path).expect("open writable store");
    let info_before = store.journal_info().expect("info before");
    let changes_before = store.total_changes();
    let rw_preview = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "stored-synthetic-csv",
            &ImportPreviewOptions::default(),
        )
        .expect("preview on writable handle succeeds with query_only guard");
    assert_eq!(rw_preview, ro_preview);
    assert_eq!(store.total_changes(), changes_before);
    assert_eq!(store.journal_info().expect("info after"), info_before);
    assert_eq!(store.list_fills(None, None).expect("fills").len(), 1);
    store.integrity_check().expect("integrity check");
}

#[test]
fn contract_completed_trade_and_dst_preview_against_temp_sqlite_writes_nothing() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");

    let mut store = JournalStore::open(&db_path).expect("open temp store");
    seed_two_accounts_and_instrument(&mut store);
    let info_before = store.journal_info().expect("info before");
    let changes_before = store.total_changes();

    let completed_csv = concat!(
        "trade_id,account_id,contract,direction,quantity,entry_time,entry_price,exit_time,exit_price,commission,fee\n",
        "T-DST,DEMO-B,SYN-IDX,Long,1,2026-11-01 01:15:00,4200.00,2026-11-01 01:45:00,4205.00,1.00,0.50\n",
    );

    // Step 1: Naive local timestamps in America/New_York fall-back hour ask user for BOTH entry and exit.
    let pass1 = store
        .preview_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "completed_dst.csv",
                bytes: completed_csv.as_bytes(),
            },
            "generic-completed-trades",
            &ImportPreviewOptions {
                timezone_override: Some("America/New_York".to_string()),
                ..Default::default()
            },
        )
        .expect("pass 1 completed DST preview");
    assert!(!pass1.ready_to_import);
    assert_eq!(pass1.questions.len(), 2);
    assert!(matches!(
        &pass1.questions[0],
        ImportQuestion::AmbiguousDstTransition {
            question_id,
            line_number: 2,
            ..
        } if question_id == "dst-fold:line-2:entryTimestamp"
    ));
    assert!(matches!(
        &pass1.questions[1],
        ImportQuestion::AmbiguousDstTransition {
            question_id,
            line_number: 2,
            ..
        } if question_id == "dst-fold:line-2:exitTimestamp"
    ));

    // Step 2: User resolves entry as Earlier (EDT) and exit as Later (EST) -> converted to 2 executions!
    let mut dst_resolutions = BTreeMap::new();
    dst_resolutions.insert(
        "dst-fold:line-2:entryTimestamp".to_string(),
        DstResolutionChoice::Earlier,
    );
    dst_resolutions.insert(
        "dst-fold:line-2:exitTimestamp".to_string(),
        DstResolutionChoice::Later,
    );
    let pass2 = store
        .preview_csv_import_by_mapping_id(
            ImportInput::Bytes {
                label: "completed_dst.csv",
                bytes: completed_csv.as_bytes(),
            },
            "generic-completed-trades",
            &ImportPreviewOptions {
                timezone_override: Some("America/New_York".to_string()),
                dst_resolutions,
                ..Default::default()
            },
        )
        .expect("pass 2 completed DST preview");
    assert!(pass2.ready_to_import);
    assert_eq!(pass2.summary.new_executions, 2);
    assert_eq!(pass2.candidate_fills[0].origin, ExecutionOrigin::TradeEntry);
    assert_eq!(
        pass2.candidate_fills[0].timestamp_utc,
        "2026-11-01T05:15:00Z"
    );
    assert_eq!(pass2.candidate_fills[1].origin, ExecutionOrigin::TradeExit);
    assert_eq!(
        pass2.candidate_fills[1].timestamp_utc,
        "2026-11-01T06:45:00Z"
    );

    // Zero database writes across both preview passes.
    assert_eq!(store.total_changes(), changes_before);
    assert_eq!(store.journal_info().expect("info after"), info_before);

    // Verify stored import_mappings table contains zero REAL/FLOAT/DOUBLE columns.
    drop(store);
    let raw = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open readonly");
    let mut stmt = raw
        .prepare("PRAGMA table_info(import_mappings);")
        .expect("table_info");
    let col_types: Vec<String> = stmt
        .query_map([], |row| row.get(2))
        .expect("query")
        .map(|r| r.expect("type"))
        .collect();
    assert!(!col_types.is_empty());
    for ty in col_types {
        assert!(
            ty.eq_ignore_ascii_case("TEXT") || ty.eq_ignore_ascii_case("INTEGER"),
            "import_mappings column must be STRICT TEXT or INTEGER, found '{ty}'"
        );
    }
}

#[test]
fn contract_mapping_persistence_rejects_invalid_json_and_protects_builtins() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let mut store = JournalStore::open(&db_path).expect("open temp store");

    // Invalid JSON rejected.
    let invalid_err = store
        .save_import_mapping(&SaveImportMappingInput {
            mapping_json: "{not valid json".to_string(),
        })
        .expect_err("invalid json must fail");
    assert_eq!(invalid_err.code(), "INVALID_MAPPING_JSON");

    // Attempting to overwrite built-in mapping rejected.
    let builtin_json = get_builtin_csv_mapping("generic-executions-iso")
        .expect("builtin")
        .to_json_pretty()
        .expect("serialize");
    let builtin_err = store
        .save_import_mapping(&SaveImportMappingInput {
            mapping_json: builtin_json,
        })
        .expect_err("overwriting builtin must fail");
    assert!(matches!(
        builtin_err,
        StorageError::BuiltinImportMappingImmutable { .. }
    ));

    // Attempting to delete built-in mapping rejected.
    let del_builtin_err = store
        .delete_import_mapping("generic-executions-iso")
        .expect_err("deleting builtin must fail");
    assert!(matches!(
        del_builtin_err,
        StorageError::BuiltinImportMappingImmutable { .. }
    ));

    // Saving, updating, listing, and deleting a custom mapping persists across reopen.
    let mut custom = get_builtin_csv_mapping("generic-executions-eu").expect("eu preset");
    custom.mapping_id = "synthetic-eu-custom".to_string();
    custom.name = "Synthetic EU Custom v1".to_string();
    store
        .save_import_mapping(&SaveImportMappingInput {
            mapping_json: custom.to_json_pretty().expect("serialize"),
        })
        .expect("save custom v1");

    custom.name = "Synthetic EU Custom v2".to_string();
    store
        .save_import_mapping(&SaveImportMappingInput {
            mapping_json: custom.to_json_pretty().expect("serialize"),
        })
        .expect("update custom v2");
    drop(store);

    let mut reopened = JournalStore::open(&db_path).expect("reopen");
    let fetched = reopened
        .get_import_mapping("synthetic-eu-custom")
        .expect("get")
        .expect("exists");
    assert_eq!(fetched.name, "Synthetic EU Custom v2");
    assert!(!fetched.is_built_in);
    assert_eq!(reopened.list_import_mappings().expect("list").len(), 4);

    assert!(reopened
        .delete_import_mapping("synthetic-eu-custom")
        .expect("delete custom"));
    assert_eq!(
        reopened
            .list_import_mappings()
            .expect("list after del")
            .len(),
        3
    );
}

#[test]
fn contract_sqlite_preview_detects_equivalent_decimal_synthetic_duplicates_and_rejects_unterminated_quotes_without_writes(
) {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");

    let mut store = JournalStore::open(&db_path).expect("open temp store");
    seed_two_accounts_and_instrument(&mut store);

    // First preview a synthetic CSV without fill_id (`1, 100`) to obtain its deterministic synthetic fill_id.
    let first_csv_path = temp_dir.path().join("synthetic_no_id_1.csv");
    fs::write(
        &first_csv_path,
        concat!(
            "timestamp,account_id,contract,side,quantity,price\n",
            "2026-01-05T12:00:00Z,DEMO-A,SYN-IDX,buy,1,100\n",
        ),
    )
    .expect("write first synthetic csv");

    let first_preview = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&first_csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("first preview");
    let derived_fill_id = first_preview.candidate_fills[0].fill_id.clone();

    // Seed that synthetic fill into DEMO-A so DB duplicate detection can be tested with equivalent decimals.
    store
        .insert_fill(&NewFillInput {
            fill_id: derived_fill_id,
            order_id: None,
            sequence: None,
            timestamp_utc: "2026-01-05T12:00:00Z".to_string(),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-IDX".to_string(),
            side: Side::Buy,
            quantity: "1".to_string(),
            price: "100".to_string(),
            commission: None,
            fee: None,
        })
        .expect("seed synthetic fill on DEMO-A");

    let changes_before = store.total_changes();
    let info_before = store.journal_info().expect("info before");

    // Preview an equivalent-decimal CSV (`1.0, 100.00`) on DEMO-A and DEMO-B plus an unterminated quote on line 4.
    let second_csv_path = temp_dir.path().join("synthetic_no_id_2.csv");
    fs::write(
        &second_csv_path,
        concat!(
            "timestamp,account_id,contract,side,quantity,price\n",
            "2026-01-05T12:00:00Z,DEMO-A,SYN-IDX,buy,1.0,100.00\n",
            "2026-01-05T12:00:00Z,DEMO-B,SYN-IDX,buy,1.0,100.00\n",
            "2026-01-05T12:01:00Z,DEMO-A,SYN-IDX,sell,1,\"105",
        ),
    )
    .expect("write second synthetic csv");

    let second_preview = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&second_csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("second preview");

    assert!(!second_preview.ready_to_import);
    assert_eq!(second_preview.summary.total_data_rows, 3);
    assert_eq!(second_preview.summary.duplicate_in_database_executions, 1);
    assert_eq!(second_preview.summary.new_executions, 1);
    assert_eq!(second_preview.summary.invalid_rows, 1);
    assert_eq!(
        second_preview.rows[0].executions[0].duplicate_status,
        DuplicateStatus::ExistingInDatabase
    );
    assert_eq!(
        second_preview.rows[1].executions[0].duplicate_status,
        DuplicateStatus::New
    );
    assert_eq!(second_preview.rows[2].line_number, 4);
    assert_eq!(second_preview.rows[2].status, PreviewRowStatus::Invalid);
    assert!(second_preview.rows[2].issues[0]
        .message
        .contains("unterminated quoted field"));

    // Preview must never write to SQLite.
    assert_eq!(store.total_changes(), changes_before);
    assert_eq!(store.journal_info().expect("info after"), info_before);
}

#[test]
fn contract_sqlite_preview_preserves_explicit_offsets_and_distinct_completed_trade_order_ids_without_writes(
) {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");

    let mut store = JournalStore::open(&db_path).expect("open temp store");
    seed_two_accounts_and_instrument(&mut store);

    let changes_before = store.total_changes();
    let info_before = store.journal_info().expect("info before");

    // 1. `%+` timestamp format with default UTC must preserve explicit `+05:30` offset.
    let offset_mapping_json = r#"{
        "schemaVersion": 1,
        "mappingId": "explicit-plus-format",
        "name": "Explicit Offset Format",
        "rowMode": "execution",
        "timestamp": {
            "formats": ["%+"],
            "timezone": { "mode": "iana", "timezone": "UTC" }
        },
        "columns": {
            "fillId": { "header": "fill_id" },
            "timestamp": { "header": "timestamp" },
            "accountId": { "header": "account_id" },
            "contract": { "header": "contract" },
            "side": { "header": "side" },
            "quantity": { "header": "quantity" },
            "price": { "header": "price" }
        }
    }"#;
    let offset_profile = filljournal_import::CsvMappingProfile::from_json_str(offset_mapping_json)
        .expect("valid offset profile");
    let offset_csv_path = temp_dir.path().join("offset_plus.csv");
    fs::write(
        &offset_csv_path,
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price\n",
            "OFF-SQL-1,2026-01-01T10:00:00+05:30,DEMO-B,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write offset csv");

    let offset_preview = store
        .preview_csv_import(
            ImportInput::FilePath(&offset_csv_path),
            &offset_profile,
            &ImportPreviewOptions::default(),
        )
        .expect("offset preview");
    assert!(offset_preview.ready_to_import);
    assert_eq!(
        offset_preview.candidate_fills[0].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );

    // 2. Completed trades with distinct eo/xo order IDs produce 4 new executions (no false duplicate).
    let order_trade_mapping_json = r#"{
        "schemaVersion": 1,
        "mappingId": "completed-order-ids",
        "name": "Completed Trades With Order IDs",
        "rowMode": "completedTrade",
        "timestamp": {
            "formats": ["rfc3339"],
            "timezone": { "mode": "requireExplicit" }
        },
        "columns": {
            "accountId": { "header": "account_id" },
            "contract": { "header": "contract" },
            "direction": { "header": "direction" },
            "quantity": { "header": "quantity" },
            "entryTimestamp": { "header": "entry_time" },
            "exitTimestamp": { "header": "exit_time" },
            "entryPrice": { "header": "entry_price" },
            "exitPrice": { "header": "exit_price" },
            "entryOrderId": { "header": "eo" },
            "exitOrderId": { "header": "xo" }
        }
    }"#;
    let order_profile =
        filljournal_import::CsvMappingProfile::from_json_str(order_trade_mapping_json)
            .expect("valid order trade profile");
    let order_csv_path = temp_dir.path().join("completed_orders.csv");
    fs::write(
        &order_csv_path,
        concat!(
            "account_id,contract,direction,quantity,entry_time,exit_time,entry_price,exit_price,eo,xo\n",
            "DEMO-B,SYN-IDX,long,1,2026-01-01T10:00:00Z,2026-01-01T11:00:00Z,10,11,E1,X1\n",
            "DEMO-B,SYN-IDX,long,1,2026-01-01T10:00:00Z,2026-01-01T11:00:00Z,10,11,E2,X2\n",
        ),
    )
    .expect("write completed orders csv");

    let order_preview = store
        .preview_csv_import(
            ImportInput::FilePath(&order_csv_path),
            &order_profile,
            &ImportPreviewOptions::default(),
        )
        .expect("order trade preview");
    assert!(order_preview.ready_to_import);
    assert_eq!(order_preview.summary.new_executions, 4);
    assert_eq!(order_preview.summary.duplicate_in_file_executions, 0);
    assert_eq!(order_preview.summary.duplicate_in_database_executions, 0);

    // Zero writes to SQLite across both previews.
    assert_eq!(store.total_changes(), changes_before);
    assert_eq!(store.journal_info().expect("info after"), info_before);
}

#[test]
fn contract_sqlite_preview_honors_literal_z_negative_zero_and_amt_abbreviation_without_writes() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");

    let mut store = JournalStore::open(&db_path).expect("open temp store");
    seed_two_accounts_and_instrument(&mut store);

    let changes_before = store.total_changes();
    let info_before = store.journal_info().expect("info before");

    // 1. Literal `Z` format + RFC 3339 `-00:00` under default America/New_York both keep UTC instant.
    let utc_mapping_json = r#"{
        "schemaVersion": 1,
        "mappingId": "literal-z-and-neg-zero",
        "name": "Literal Z and Negative Zero",
        "rowMode": "execution",
        "timestamp": {
            "formats": ["%Y-%m-%dT%H:%M:%SZ", "%+"],
            "timezone": { "mode": "iana", "timezone": "America/New_York" }
        },
        "columns": {
            "fillId": { "header": "fill_id" },
            "timestamp": { "header": "timestamp" },
            "accountId": { "header": "account_id" },
            "contract": { "header": "contract" },
            "side": { "header": "side" },
            "quantity": { "header": "quantity" },
            "price": { "header": "price" }
        }
    }"#;
    let utc_profile = filljournal_import::CsvMappingProfile::from_json_str(utc_mapping_json)
        .expect("valid utc profile");
    let utc_csv_path = temp_dir.path().join("literal_z_and_neg_zero.csv");
    fs::write(
        &utc_csv_path,
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price\n",
            "SQL-LIT-Z,2026-01-01T10:00:00Z,DEMO-B,SYN-IDX,buy,1,4200\n",
            "SQL-NEG-0,2026-01-01T10:00:00-00:00,DEMO-B,SYN-IDX,sell,1,4201\n",
        ),
    )
    .expect("write literal z and neg zero csv");

    let utc_preview = store
        .preview_csv_import(
            ImportInput::FilePath(&utc_csv_path),
            &utc_profile,
            &ImportPreviewOptions::default(),
        )
        .expect("utc preview");
    assert!(utc_preview.ready_to_import);
    assert!(utc_preview.questions.is_empty());
    assert_eq!(
        utc_preview.candidate_fills[0].timestamp_utc,
        "2026-01-01T10:00:00Z"
    );
    assert_eq!(
        utc_preview.candidate_fills[1].timestamp_utc,
        "2026-01-01T10:00:00Z"
    );

    // 2. AMT abbreviation prompts user and resolves cleanly without writes.
    let amt_mapping_json = r#"{
        "schemaVersion": 1,
        "mappingId": "amt-abbrev-preview",
        "name": "AMT Abbreviation Preview",
        "rowMode": "execution",
        "timestamp": {
            "formats": ["%Y-%m-%d %H:%M:%S"],
            "timezone": { "mode": "requireExplicit" }
        },
        "columns": {
            "fillId": { "header": "fill_id" },
            "timestamp": { "header": "timestamp" },
            "accountId": { "header": "account_id" },
            "contract": { "header": "contract" },
            "side": { "header": "side" },
            "quantity": { "header": "quantity" },
            "price": { "header": "price" }
        }
    }"#;
    let amt_profile = filljournal_import::CsvMappingProfile::from_json_str(amt_mapping_json)
        .expect("valid amt profile");
    let amt_csv_path = temp_dir.path().join("amt_abbrev.csv");
    fs::write(
        &amt_csv_path,
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price\n",
            "SQL-AMT,2026-01-01 10:00:00 AMT,DEMO-B,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write amt csv");

    let amt_pass1 = store
        .preview_csv_import(
            ImportInput::FilePath(&amt_csv_path),
            &amt_profile,
            &ImportPreviewOptions::default(),
        )
        .expect("amt pass 1");
    assert!(!amt_pass1.ready_to_import);
    assert_eq!(amt_pass1.summary.invalid_rows, 0);
    assert_eq!(amt_pass1.questions.len(), 1);

    let mut amt_resolutions = BTreeMap::new();
    amt_resolutions.insert("AMT".to_string(), "Asia/Yerevan".to_string());
    let amt_pass2 = store
        .preview_csv_import(
            ImportInput::FilePath(&amt_csv_path),
            &amt_profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: amt_resolutions,
                ..Default::default()
            },
        )
        .expect("amt pass 2");
    assert!(amt_pass2.ready_to_import);
    assert_eq!(
        amt_pass2.candidate_fills[0].timestamp_utc,
        "2026-01-01T06:00:00Z"
    );

    assert_eq!(store.total_changes(), changes_before);
    assert_eq!(store.journal_info().expect("info after"), info_before);
}

#[test]
fn contract_sqlite_preview_honors_leading_middle_literal_timezones_and_invalid_utf8_bytes_without_writes(
) {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");

    let mut store = JournalStore::open(&db_path).expect("open temp store");
    seed_two_accounts_and_instrument(&mut store);

    let changes_before = store.total_changes();
    let info_before = store.journal_info().expect("info before");

    // 1. Middle UTC (`%F UTC %T`), leading offset (`+05:30 %F %T`), and leading `CST %F %T`
    // under default America/New_York.
    let literal_mapping_json = r#"{
        "schemaVersion": 1,
        "mappingId": "all-position-literals",
        "name": "All Position Literal Timezones",
        "rowMode": "execution",
        "timestamp": {
            "formats": ["%F UTC %T", "+05:30 %F %T", "CST %F %T"],
            "timezone": { "mode": "iana", "timezone": "America/New_York" }
        },
        "columns": {
            "fillId": { "header": "fill_id" },
            "timestamp": { "header": "timestamp" },
            "accountId": { "header": "account_id" },
            "contract": { "header": "contract" },
            "side": { "header": "side" },
            "quantity": { "header": "quantity" },
            "price": { "header": "price" }
        }
    }"#;
    let literal_profile =
        filljournal_import::CsvMappingProfile::from_json_str(literal_mapping_json)
            .expect("valid literal profile");
    let literal_csv_path = temp_dir.path().join("all_position_literals.csv");
    fs::write(
        &literal_csv_path,
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price\n",
            "SQL-MID-UTC,2026-01-01 UTC 10:00:00,DEMO-B,SYN-IDX,buy,1,4200\n",
            "SQL-LEAD-OFF,+05:30 2026-01-01 10:00:00,DEMO-B,SYN-IDX,sell,1,4201\n",
            "SQL-LEAD-CST,CST 2026-01-01 10:00:00,DEMO-B,SYN-IDX,buy,1,4202\n",
        ),
    )
    .expect("write all-position csv");

    let pass1 = store
        .preview_csv_import(
            ImportInput::FilePath(&literal_csv_path),
            &literal_profile,
            &ImportPreviewOptions::default(),
        )
        .expect("pass 1 all-position preview");
    assert!(!pass1.ready_to_import);
    assert_eq!(pass1.summary.invalid_rows, 0);
    assert_eq!(pass1.summary.new_executions, 2);
    assert_eq!(pass1.summary.needs_user_input_rows, 1);
    assert_eq!(
        pass1.candidate_fills[0].timestamp_utc,
        "2026-01-01T10:00:00Z"
    );
    assert_eq!(
        pass1.candidate_fills[1].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );

    let mut cst_answers = BTreeMap::new();
    cst_answers.insert("CST".to_string(), "America/Chicago".to_string());
    let pass2 = store
        .preview_csv_import(
            ImportInput::FilePath(&literal_csv_path),
            &literal_profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: cst_answers,
                ..Default::default()
            },
        )
        .expect("pass 2 all-position preview");
    assert!(pass2.ready_to_import);
    assert_eq!(
        pass2.candidate_fills[2].timestamp_utc,
        "2026-01-01T16:00:00Z"
    );

    // 2. Synthetic CSV file with invalid UTF-8 bytes 41 FF and 41 FE reports lines 2 and 3 invalid.
    let bad_utf8_path = temp_dir.path().join("invalid_utf8_ids.csv");
    let mut bad_bytes = Vec::new();
    bad_bytes.extend_from_slice(b"fill_id,timestamp,account_id,contract,side,quantity,price\n");
    bad_bytes.extend_from_slice(&[0x41, 0xFF]);
    bad_bytes.extend_from_slice(b",2026-01-05T12:00:00Z,DEMO-B,SYN-IDX,buy,1,100\n");
    bad_bytes.extend_from_slice(&[0x41, 0xFE]);
    bad_bytes.extend_from_slice(b",2026-01-05T12:00:00Z,DEMO-B,SYN-IDX,buy,1,100\n");
    fs::write(&bad_utf8_path, &bad_bytes).expect("write invalid utf8 csv");

    let utf8_preview = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&bad_utf8_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("invalid utf8 preview");
    assert!(!utf8_preview.ready_to_import);
    assert_eq!(utf8_preview.summary.invalid_rows, 2);
    assert_eq!(utf8_preview.summary.new_executions, 0);
    assert_eq!(utf8_preview.summary.duplicate_in_file_executions, 0);
    assert_eq!(utf8_preview.rows[0].line_number, 2);
    assert_eq!(utf8_preview.rows[1].line_number, 3);

    assert_eq!(store.total_changes(), changes_before);
    assert_eq!(store.journal_info().expect("info after"), info_before);
}

#[test]
fn contract_sqlite_preview_honors_prefixed_offsets_bracketed_labels_and_fails_closed_without_writes(
) {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");

    let mut store = JournalStore::open(&db_path).expect("open temp store");
    seed_two_accounts_and_instrument(&mut store);

    let changes_before = store.total_changes();
    let info_before = store.journal_info().expect("info before");

    let mapping_json = r#"{
        "schemaVersion": 1,
        "mappingId": "shared-tz-classifier-test",
        "name": "Shared Timezone Classifier Test",
        "rowMode": "execution",
        "timestamp": {
            "formats": [
                "GMT+05:30 %F %T",
                "UTC+5:30 %F %T",
                "[CST]: %F %T",
                "(UTC): %F %T",
                "Mars/Olympus %F %T",
                "[bad-tz]: %F %T"
            ],
            "timezone": { "mode": "iana", "timezone": "America/New_York" }
        },
        "columns": {
            "fillId": { "header": "fill_id" },
            "timestamp": { "header": "timestamp" },
            "accountId": { "header": "account_id" },
            "contract": { "header": "contract" },
            "side": { "header": "side" },
            "quantity": { "header": "quantity" },
            "price": { "header": "price" }
        }
    }"#;
    let profile =
        filljournal_import::CsvMappingProfile::from_json_str(mapping_json).expect("valid profile");

    let csv_path = temp_dir.path().join("shared_tz_cases.csv");
    fs::write(
        &csv_path,
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price\n",
            "SQL-GMT,GMT+05:30 2026-01-01 10:00:00,DEMO-B,SYN-IDX,buy,1,4200\n",
            "SQL-UTC530,UTC+5:30 2026-01-01 10:00:00,DEMO-B,SYN-IDX,sell,1,4201\n",
            "SQL-BRK-CST,[CST]: 2026-01-01 10:00:00,DEMO-B,SYN-IDX,buy,1,4202\n",
            "SQL-PAR-UTC,(UTC): 2026-01-01 10:00:00,DEMO-B,SYN-IDX,sell,1,4203\n",
            "SQL-FC-IANA,Mars/Olympus 2026-01-01 10:00:00,DEMO-B,SYN-IDX,buy,1,4204\n",
            "SQL-FC-BAD,[bad-tz]: 2026-01-01 10:00:00,DEMO-B,SYN-IDX,sell,1,4205\n",
        ),
    )
    .expect("write shared tz csv");

    let pass1 = store
        .preview_csv_import(
            ImportInput::FilePath(&csv_path),
            &profile,
            &ImportPreviewOptions::default(),
        )
        .expect("pass 1");
    assert!(!pass1.ready_to_import);
    assert_eq!(pass1.summary.new_executions, 3);
    assert_eq!(pass1.summary.needs_user_input_rows, 1);
    assert_eq!(pass1.summary.invalid_rows, 2);
    assert_eq!(
        pass1.rows[0].executions[0].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(
        pass1.rows[1].executions[0].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(pass1.rows[2].line_number, 4);
    assert_eq!(pass1.rows[2].status, PreviewRowStatus::NeedsUserInput);
    assert_eq!(
        pass1.rows[3].executions[0].timestamp_utc,
        "2026-01-01T10:00:00Z"
    );
    assert_eq!(pass1.rows[4].line_number, 6);
    assert_eq!(pass1.rows[4].status, PreviewRowStatus::Invalid);
    assert_eq!(pass1.rows[5].line_number, 7);
    assert_eq!(pass1.rows[5].status, PreviewRowStatus::Invalid);

    let mut answers = BTreeMap::new();
    answers.insert("CST".to_string(), "America/Chicago".to_string());
    let pass2 = store
        .preview_csv_import(
            ImportInput::FilePath(&csv_path),
            &profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: answers,
                ..Default::default()
            },
        )
        .expect("pass 2");
    assert!(!pass2.ready_to_import);
    assert_eq!(pass2.summary.new_executions, 4);
    assert_eq!(pass2.summary.invalid_rows, 2);
    assert_eq!(
        pass2.rows[2].executions[0].timestamp_utc,
        "2026-01-01T16:00:00Z"
    );

    assert_eq!(store.total_changes(), changes_before);
    assert_eq!(store.journal_info().expect("info after"), info_before);
}

#[test]
fn contract_sqlite_preview_honors_atomic_spaced_offsets_and_prefixed_offset_specifiers_without_writes(
) {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");

    let mut store = JournalStore::open(&db_path).expect("open temp store");
    seed_two_accounts_and_instrument(&mut store);

    let changes_before = store.total_changes();
    let info_before = store.journal_info().expect("info before");

    let mapping_json = r#"{
        "schemaVersion": 1,
        "mappingId": "atomic-offsets-and-specifiers",
        "name": "Atomic Offsets and Prefixed Specifiers",
        "rowMode": "execution",
        "timestamp": {
            "formats": [
                "%F %T - 0800",
                "%F %T UTC - 0800",
                "%F %T GMT%:z",
                "%F %T UTC%z",
                "%F %T UTC 0800"
            ],
            "timezone": { "mode": "iana", "timezone": "America/New_York" }
        },
        "columns": {
            "fillId": { "header": "fill_id" },
            "timestamp": { "header": "timestamp" },
            "accountId": { "header": "account_id" },
            "contract": { "header": "contract" },
            "side": { "header": "side" },
            "quantity": { "header": "quantity" },
            "price": { "header": "price" }
        }
    }"#;
    let profile =
        filljournal_import::CsvMappingProfile::from_json_str(mapping_json).expect("valid profile");
    let csv_path = temp_dir.path().join("atomic_offsets_sql.csv");
    fs::write(
        &csv_path,
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price\n",
            "SQL-SP-NEG,2026-01-01 10:00:00 -0800,DEMO-B,SYN-IDX,buy,1,4200\n",
            "SQL-SP-UTC,2026-01-01 10:00:00 UTC-0800,DEMO-B,SYN-IDX,sell,1,4201\n",
            "SQL-GMT-SPEC,2026-01-01 10:00:00 GMT+05:30,DEMO-B,SYN-IDX,buy,1,4202\n",
            "SQL-UTC-SPEC,2026-01-01 10:00:00 UTC+0530,DEMO-B,SYN-IDX,sell,1,4203\n",
            "SQL-UNSIGNED,2026-01-01 10:00:00 UTC 0800,DEMO-B,SYN-IDX,buy,1,4204\n",
        ),
    )
    .expect("write atomic offsets sql csv");

    let preview = store
        .preview_csv_import(
            ImportInput::FilePath(&csv_path),
            &profile,
            &ImportPreviewOptions::default(),
        )
        .expect("atomic offset sqlite preview");
    assert!(!preview.ready_to_import);
    assert_eq!(preview.summary.new_executions, 4);
    assert_eq!(preview.summary.invalid_rows, 1);
    assert_eq!(
        preview.rows[0].executions[0].timestamp_utc,
        "2026-01-01T18:00:00Z"
    );
    assert_eq!(
        preview.rows[1].executions[0].timestamp_utc,
        "2026-01-01T18:00:00Z"
    );
    assert_eq!(
        preview.rows[2].executions[0].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(
        preview.rows[3].executions[0].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(preview.rows[4].line_number, 6);
    assert_eq!(preview.rows[4].status, PreviewRowStatus::Invalid);

    assert_eq!(store.total_changes(), changes_before);
    assert_eq!(store.journal_info().expect("info after"), info_before);
}

#[test]
fn contract_sqlite_preview_rejects_dropped_pm_unicode_tz_and_conflicting_tz_column_without_writes()
{
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");

    let mut store = JournalStore::open(&db_path).expect("open temp store");
    seed_two_accounts_and_instrument(&mut store);

    let changes_before = store.total_changes();
    let info_before = store.journal_info().expect("info before");

    let csv_path = temp_dir.path().join("pm_unicode_conflict_sql.csv");
    fs::write(
        &csv_path,
        concat!(
            "fill_id,timestamp,timezone,account_id,contract,side,quantity,price\n",
            "SQL-PM,2026-01-01 10:00:00 PM UTC,,DEMO-B,SYN-IDX,buy,1,4200\n",
            "SQL-UNI,2026-01-01 10:00:00 ÅÅ,,DEMO-B,SYN-IDX,buy,1,4200\n",
            "SQL-CONF,2026-01-01 10:00:00-0800,+0530,DEMO-B,SYN-IDX,buy,1,4200\n",
            "SQL-AGREE,2026-01-01 10:00:00-0800,-08:00,DEMO-B,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write sql csv");

    let preview = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("sqlite preview should not panic and should reject invalid rows");
    assert!(!preview.ready_to_import);
    assert_eq!(preview.summary.invalid_rows, 3);
    assert_eq!(preview.summary.new_executions, 1);
    assert_eq!(preview.rows[0].line_number, 2);
    assert_eq!(preview.rows[0].status, PreviewRowStatus::Invalid);
    assert_eq!(preview.rows[1].line_number, 3);
    assert_eq!(preview.rows[1].status, PreviewRowStatus::Invalid);
    assert_eq!(preview.rows[2].line_number, 4);
    assert_eq!(preview.rows[2].status, PreviewRowStatus::Invalid);
    assert_eq!(preview.rows[3].line_number, 5);
    assert_eq!(preview.rows[3].status, PreviewRowStatus::New);
    assert_eq!(
        preview.rows[3].executions[0].timestamp_utc,
        "2026-01-01T18:00:00Z"
    );

    assert_eq!(store.total_changes(), changes_before);
    assert_eq!(store.journal_info().expect("info after"), info_before);
}

#[test]
fn contract_sqlite_preview_rejects_sub_nanosecond_truncation_and_prompts_for_ambiguous_tz_column_without_writes(
) {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");

    let mut store = JournalStore::open(&db_path).expect("open temp store");
    seed_two_accounts_and_instrument(&mut store);

    let changes_before = store.total_changes();
    let info_before = store.journal_info().expect("info before");

    // 1. Sub-nanosecond fractional seconds (>9 digits) must be rejected with line numbers, never truncated into duplicates.
    let frac_csv_path = temp_dir.path().join("sub_ns_sql.csv");
    fs::write(
        &frac_csv_path,
        concat!(
            "timestamp,account_id,contract,side,quantity,price\n",
            "2026-01-01T10:00:00.1234567891Z,DEMO-B,SYN-IDX,buy,1,4200\n",
            "2026-01-01T10:00:00.1234567899Z,DEMO-B,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write sub-ns sql csv");

    let frac_preview = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&frac_csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("sub-ns sqlite preview");
    assert!(!frac_preview.ready_to_import);
    assert_eq!(frac_preview.summary.invalid_rows, 2);
    assert_eq!(frac_preview.summary.new_executions, 0);
    assert_eq!(frac_preview.summary.duplicate_in_file_executions, 0);
    assert_eq!(frac_preview.rows[0].line_number, 2);
    assert_eq!(frac_preview.rows[1].line_number, 3);

    // 2. Explicit `-0600` + ambiguous `CST` timezone column prompts, accepts America/Chicago, and rejects Asia/Shanghai.
    let cst_csv_path = temp_dir.path().join("cst_column_sql.csv");
    fs::write(
        &cst_csv_path,
        concat!(
            "fill_id,timestamp,timezone,account_id,contract,side,quantity,price\n",
            "SQL-CST,2026-01-01 10:00:00-0600,CST,DEMO-B,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write cst sql csv");

    let pass1 = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&cst_csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("cst sql pass 1");
    assert!(!pass1.ready_to_import);
    assert_eq!(pass1.summary.invalid_rows, 0);
    assert_eq!(pass1.summary.needs_user_input_rows, 1);
    assert_eq!(pass1.questions.len(), 1);

    let mut chicago = BTreeMap::new();
    chicago.insert("CST".to_string(), "America/Chicago".to_string());
    let pass2_ok = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&cst_csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions {
                abbreviation_resolutions: chicago,
                ..Default::default()
            },
        )
        .expect("cst sql pass 2 chicago");
    assert!(pass2_ok.ready_to_import);
    assert_eq!(
        pass2_ok.candidate_fills[0].timestamp_utc,
        "2026-01-01T16:00:00Z"
    );

    let mut shanghai = BTreeMap::new();
    shanghai.insert("CST".to_string(), "Asia/Shanghai".to_string());
    let pass2_bad = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&cst_csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions {
                abbreviation_resolutions: shanghai,
                ..Default::default()
            },
        )
        .expect("cst sql pass 2 shanghai");
    assert!(!pass2_bad.ready_to_import);
    assert_eq!(pass2_bad.summary.invalid_rows, 1);
    assert_eq!(pass2_bad.rows[0].line_number, 2);

    assert_eq!(store.total_changes(), changes_before);
    assert_eq!(store.journal_info().expect("info after"), info_before);
}

#[test]
fn contract_sqlite_preview_reconciles_compatible_timezones_during_dst_transitions_without_writes() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");

    let mut store = JournalStore::open(&db_path).expect("open temp store");
    seed_two_accounts_and_instrument(&mut store);

    let changes_before = store.total_changes();
    let info_before = store.journal_info().expect("info before");

    // 1. 2026-11-01 01:30:00 CST + timezone column America/Chicago with CST resolved to -06:00 -> 07:30:00Z.
    let fold_csv_path = temp_dir.path().join("sql_dst_fold_cst.csv");
    fs::write(
        &fold_csv_path,
        concat!(
            "fill_id,timestamp,timezone,account_id,contract,side,quantity,price\n",
            "SQL-FOLD,2026-11-01 01:30:00 CST,America/Chicago,DEMO-B,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write sql fold csv");

    let mut cst_minus6 = BTreeMap::new();
    cst_minus6.insert("CST".to_string(), "-06:00".to_string());
    let fold_res = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&fold_csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions {
                abbreviation_resolutions: cst_minus6,
                ..Default::default()
            },
        )
        .expect("sql fold preview");
    assert!(fold_res.ready_to_import);
    assert_eq!(fold_res.summary.invalid_rows, 0);
    assert_eq!(
        fold_res.candidate_fills[0].timestamp_utc,
        "2026-11-01T07:30:00Z"
    );

    // 2. 2026-03-08 02:30:00 America/Chicago + timezone column US/Central -> asks DST gap then resolves.
    let gap_csv_path = temp_dir.path().join("sql_dst_gap_alias.csv");
    fs::write(
        &gap_csv_path,
        concat!(
            "fill_id,timestamp,timezone,account_id,contract,side,quantity,price\n",
            "SQL-GAP,2026-03-08 02:30:00 America/Chicago,US/Central,DEMO-B,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write sql gap csv");

    let gap_pass1 = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&gap_csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions::default(),
        )
        .expect("sql gap pass 1");
    assert!(!gap_pass1.ready_to_import);
    assert_eq!(gap_pass1.summary.invalid_rows, 0);
    assert_eq!(gap_pass1.summary.needs_user_input_rows, 1);
    assert_eq!(gap_pass1.questions.len(), 1);

    let mut dst_pre = BTreeMap::new();
    dst_pre.insert(
        "dst-gap:line-2:timestamp".to_string(),
        DstResolutionChoice::PreTransitionOffset,
    );
    let gap_pass2 = store
        .preview_csv_import_by_mapping_id(
            ImportInput::FilePath(&gap_csv_path),
            "generic-executions-iso",
            &ImportPreviewOptions {
                dst_resolutions: dst_pre,
                ..Default::default()
            },
        )
        .expect("sql gap pass 2");
    assert!(gap_pass2.ready_to_import);
    assert_eq!(
        gap_pass2.candidate_fills[0].timestamp_utc,
        "2026-03-08T08:30:00Z"
    );

    assert_eq!(store.total_changes(), changes_before);
    assert_eq!(store.journal_info().expect("info after"), info_before);
}
