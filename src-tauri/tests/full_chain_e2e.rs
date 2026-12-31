//! Phase 15 full-chain end-to-end test covering the entire desktop IPC stack
//! against temporary SQLite databases using synthetic data only:
//!
//! 1. CSV inspect, read-only preview, atomic confirmation, and duplicate protection
//! 2. Trade Log pagination, filtering, exact decimal sorting, Trade Detail, and R-multiple
//! 3. Reusable tags CRUD, attachment, and tag-filtered Trade Log queries
//! 4. Trade notes persistence and literal storage
//! 5. Performance reports, groupings, realized result curve, and Trade Log parity
//! 6. WAL-compatible backup, formula-safe CSV export, and checked restore into an empty profile
//! 7. Separate Demo Mode entry, mutation, reset, exit, and removal without touching user data

use std::fs;
use std::path::Path;

use filljournal_calc::{Decimal, MonetaryAmount, RMultiple, ReportAccountScope};
use filljournal_import::{CsvInspectOptions, ImportPreviewOptions};
use filljournal_lib::ipc::{
    handle_v1_attach_trade_tag, handle_v1_confirm_csv_import, handle_v1_create_account,
    handle_v1_create_backup, handle_v1_create_instrument, handle_v1_create_tag,
    handle_v1_enter_demo_mode, handle_v1_exit_demo_mode, handle_v1_export_csv,
    handle_v1_get_demo_status, handle_v1_get_journal_info, handle_v1_get_trade_annotations,
    handle_v1_get_trade_by_identity, handle_v1_inspect_backup, handle_v1_inspect_csv_source,
    handle_v1_list_accounts, handle_v1_list_backups, handle_v1_list_import_batches,
    handle_v1_list_tags, handle_v1_preview_csv_import, handle_v1_query_report,
    handle_v1_query_trades, handle_v1_remove_demo_data, handle_v1_rename_tag,
    handle_v1_reset_demo_mode, handle_v1_restore_backup, handle_v1_set_trade_note,
    handle_v1_set_trade_risk, BackupSource, CreateBackupRequest, CsvImportConfirmRequest,
    CsvImportPreviewRequest, CsvInspectRequest, CsvPreviewMapping, CsvPreviewSource,
    EnterDemoModeRequest, InspectBackupRequest, JournalState, RestoreBackupRequest,
    DEMO_WORKSPACE_ID, INITIAL_WORKSPACE_EPOCH, IPC_API_VERSION, USER_WORKSPACE_ID,
};
use filljournal_lib::resolve_app_journal_path;
use filljournal_storage::{
    resolve_backups_dir, resolve_demo_db_path, resolve_demo_dir, seed_demo_store, AccountKind,
    AssetClass, BackupRestoreOptions, CreateAccountInput, CreateInstrumentInput, CreateTagInput,
    CsvExportDataset, CsvExportQuery, ImportCommitStatus, ImportConfirmationExpectation,
    JournalStore, RenameTagInput, SetTradeNoteInput, SortDirection, TagFilterMode, TradeLogQuery,
    TradeReportQuery, TradeRiskInput, TradeSortField, TradeTagMutationInput, WorkspaceMode,
    CURRENT_SCHEMA_VERSION, DEFAULT_DEMO_SEED, FILLJOURNAL_APPLICATION_ID, SQLITE_HEADER_MAGIC,
};
use tempfile::TempDir;

fn dec(value: &str) -> Decimal {
    Decimal::from_str_exact(value).expect("valid exact decimal")
}

fn decode_base64(input: &str) -> Vec<u8> {
    fn val(b: u8) -> u8 {
        match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            other => panic!("unexpected base64 byte: {other}"),
        }
    }
    let bytes = input.as_bytes();
    assert_eq!(bytes.len() % 4, 0, "base64 length must be multiple of 4");
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let mut i = 0;
    while i + 4 <= bytes.len() {
        let a = val(bytes[i]);
        let b = val(bytes[i + 1]);
        out.push((a << 2) | (b >> 4));
        if bytes[i + 2] != b'=' {
            let c = val(bytes[i + 2]);
            out.push((b << 4) | (c >> 2));
            if bytes[i + 3] != b'=' {
                let d = val(bytes[i + 3]);
                out.push((c << 6) | d);
            }
        }
        i += 4;
    }
    out
}

fn assert_sqlite_application_id_and_schema(db_path: &Path) {
    let bytes = fs::read(db_path).expect("read sqlite file bytes");
    assert!(bytes.len() >= 100);
    assert_eq!(&bytes[..16], SQLITE_HEADER_MAGIC);
    // SQLite header big-endian offsets:
    // - 60..64: PRAGMA user_version
    // - 68..72: PRAGMA application_id
    let user_version = u32::from_be_bytes([bytes[60], bytes[61], bytes[62], bytes[63]]);
    let app_id = i32::from_be_bytes([bytes[68], bytes[69], bytes[70], bytes[71]]);
    assert_eq!(user_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(app_id, FILLJOURNAL_APPLICATION_ID);
}

#[test]
fn full_chain_e2e_import_trade_log_tag_note_report_backup_restore_and_demo_isolation() {
    let primary_dir = TempDir::new().expect("create temporary app data directory");
    let user_db_path = resolve_app_journal_path(primary_dir.path());
    let state = JournalState::open(&user_db_path).expect("open primary temporary journal");

    // Step 0: Verify fresh journal state and strict application_id identification.
    let mut epoch = state.active_workspace_epoch().expect("initial epoch");
    assert_eq!(epoch, INITIAL_WORKSPACE_EPOCH);
    assert_eq!(
        state.active_workspace_id().expect("initial workspace id"),
        USER_WORKSPACE_ID
    );
    let initial_info = handle_v1_get_journal_info(&state).expect("initial journal info");
    assert_eq!(initial_info.api_version, IPC_API_VERSION);
    assert_eq!(initial_info.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(initial_info.workspace_id, USER_WORKSPACE_ID);
    assert_eq!(initial_info.workspace_epoch, epoch);
    assert_eq!(initial_info.data.journal_mode, "wal");
    assert!(initial_info.data.foreign_keys_enabled);
    assert_eq!(initial_info.data.trade_count, 0);
    assert_sqlite_application_id_and_schema(&user_db_path);

    // Step 1: Create synthetic accounts (one live, one sim) and fictional instruments.
    handle_v1_create_account(
        &state,
        CreateAccountInput {
            account_id: "SYN-LIVE-1".to_string(),
            display_name: "Synthetic Live Account".to_string(),
            account_kind: AccountKind::Live,
            base_currency: "USD".to_string(),
            broker: Some("Synthetic Broker".to_string()),
            notes: Some("Synthetic end-to-end test account".to_string()),
        },
        epoch,
    )
    .expect("create SYN-LIVE-1");
    handle_v1_create_account(
        &state,
        CreateAccountInput {
            account_id: "SYN-SIM-1".to_string(),
            display_name: "Synthetic Simulation Account".to_string(),
            account_kind: AccountKind::Sim,
            base_currency: "USD".to_string(),
            broker: Some("Synthetic Broker".to_string()),
            notes: None,
        },
        epoch,
    )
    .expect("create SYN-SIM-1");

    handle_v1_create_instrument(
        &state,
        CreateInstrumentInput {
            symbol: "SYN-IDX".to_string(),
            root_symbol: Some("SYN-IDX".to_string()),
            name: "Synthetic Index Micro".to_string(),
            asset_class: AssetClass::Future,
            currency: "USD".to_string(),
            multiplier: "5".to_string(),
            tick_size: Some("0.25".to_string()),
        },
        epoch,
    )
    .expect("create SYN-IDX");
    handle_v1_create_instrument(
        &state,
        CreateInstrumentInput {
            symbol: "SYN-MET".to_string(),
            root_symbol: Some("SYN-MET".to_string()),
            name: "Synthetic Metals Micro".to_string(),
            asset_class: AssetClass::Commodity,
            currency: "USD".to_string(),
            multiplier: "10".to_string(),
            tick_size: Some("0.10".to_string()),
        },
        epoch,
    )
    .expect("create SYN-MET");

    // Step 2: CSV Inspect -> Read-Only Preview -> Atomic Confirmation -> Idempotent Re-import.
    // Includes:
    // - SYN-LIVE-1 SYN-IDX trade 1 (2-part entry, full close, known costs):
    //     Buy 1 @ 4200.00 + Buy 1 @ 4202.00 -> avg entry 4201.00, qty 2
    //     Sell 2 @ 4206.00 -> gross = (4206 - 4201) * 2 * 5 = +50.00 USD
    //     comm = 0.65 + 0.65 + 1.30 = 2.60 USD, fee = 0.28 + 0.28 + 0.56 = 1.12 USD
    //     cost = 3.72 USD, net = 46.28 USD
    // - SYN-LIVE-1 SYN-MET trade 2 (missing fee on exit):
    //     Sell 1 @ 2450.00 -> Buy 1 @ 2448.00 -> gross = +20.00 USD
    //     fee missing -> realized_cost = Unknown, realized_net_pnl = Unknown
    // - SYN-SIM-1 SYN-IDX trade 3 (separate sim account on same instrument):
    //     Buy 1 @ 4200.00 -> Sell 1 @ 4198.00 -> gross = -10.00 USD
    //     comm = 1.30, fee = 0.56 -> cost = 1.86 USD, net = -11.86 USD
    let synthetic_csv = concat!(
        "fill_id,order_id,sequence,timestamp,timezone,account_id,contract,side,quantity,price,commission,fee\n",
        "E2E-001,ORD-1,1,2026-01-05T14:30:00Z,,SYN-LIVE-1,SYN-IDX,buy,1,4200.00,0.65,0.28\n",
        "E2E-002,ORD-1,2,2026-01-05T14:30:10Z,,SYN-LIVE-1,SYN-IDX,buy,1,4202.00,0.65,0.28\n",
        "E2E-003,ORD-2,3,2026-01-05T14:40:00Z,,SYN-LIVE-1,SYN-IDX,sell,2,4206.00,1.30,0.56\n",
        "E2E-004,ORD-3,4,2026-01-05T15:00:00Z,,SYN-LIVE-1,SYN-MET,sell,1,2450.00,0.75,0.35\n",
        "E2E-005,ORD-4,5,2026-01-05T15:10:00Z,,SYN-LIVE-1,SYN-MET,buy,1,2448.00,0.75,\n",
        "E2E-006,ORD-5,6,2026-01-06T14:30:00Z,,SYN-SIM-1,SYN-IDX,buy,1,4200.00,0.65,0.28\n",
        "E2E-007,ORD-6,7,2026-01-06T14:35:00Z,,SYN-SIM-1,SYN-IDX,sell,1,4198.00,0.65,0.28\n",
    );

    let csv_source = CsvPreviewSource::InlineText {
        label: "synthetic-e2e-fills.csv".to_string(),
        content: synthetic_csv.to_string(),
    };
    let mapping = CsvPreviewMapping::ById {
        mapping_id: "generic-executions-iso".to_string(),
    };

    let inspected = handle_v1_inspect_csv_source(
        &state,
        CsvInspectRequest {
            source: csv_source.clone(),
            options: CsvInspectOptions::default(),
        },
    )
    .expect("inspect synthetic CSV");
    assert_eq!(inspected.data.headers.len(), 12);
    assert_eq!(inspected.data.sample_rows.len(), 5);

    let preview = handle_v1_preview_csv_import(
        &state,
        CsvImportPreviewRequest {
            source: csv_source.clone(),
            mapping: mapping.clone(),
            options: ImportPreviewOptions::default(),
        },
    )
    .expect("read-only preview synthetic CSV");
    assert!(preview.data.ready_to_import);
    assert_eq!(preview.data.summary.new_executions, 7);
    assert_eq!(preview.data.summary.invalid_rows, 0);

    // Strictly read-only preview must not write any fills or trades.
    assert_eq!(
        handle_v1_get_journal_info(&state)
            .expect("info after preview")
            .data
            .fill_count,
        0
    );

    let expectation = ImportConfirmationExpectation::from_preview(&preview.data)
        .expect("build strict preview confirmation expectation");
    let commit = handle_v1_confirm_csv_import(
        &state,
        CsvImportConfirmRequest {
            source: csv_source.clone(),
            mapping: mapping.clone(),
            options: ImportPreviewOptions::default(),
            expectation,
        },
        epoch,
    )
    .expect("confirm CSV import");
    assert_eq!(commit.data.status, ImportCommitStatus::Committed);
    assert_eq!(commit.data.imported_executions, 7);
    assert_eq!(
        handle_v1_list_import_batches(&state, Some(false))
            .expect("list batches")
            .data
            .len(),
        1
    );

    // Re-importing the exact same file must detect all 7 executions as database duplicates.
    let re_preview = handle_v1_preview_csv_import(
        &state,
        CsvImportPreviewRequest {
            source: csv_source.clone(),
            mapping: mapping.clone(),
            options: ImportPreviewOptions::default(),
        },
    )
    .expect("re-preview duplicate CSV");
    assert_eq!(re_preview.data.summary.new_executions, 0);
    assert_eq!(re_preview.data.summary.duplicate_in_database_executions, 7);
    let re_commit = handle_v1_confirm_csv_import(
        &state,
        CsvImportConfirmRequest {
            source: csv_source,
            mapping,
            options: ImportPreviewOptions::default(),
            expectation: ImportConfirmationExpectation::from_preview(&re_preview.data)
                .expect("re-preview expectation"),
        },
        epoch,
    )
    .expect("confirm duplicate CSV");
    assert_eq!(re_commit.data.status, ImportCommitStatus::NoNewExecutions);
    assert_eq!(re_commit.data.imported_executions, 0);

    // Step 3: Trade Log query, exact decimal sorting, Trade Detail, and Initial Risk -> R-multiple.
    let log_page = handle_v1_query_trades(
        &state,
        Some(TradeLogQuery {
            sort_by: TradeSortField::RealizedNetPnl,
            sort_direction: SortDirection::Desc,
            ..Default::default()
        }),
    )
    .expect("query trade log");
    assert_eq!(log_page.data.total_items, 3);
    // Exact decimal sort descending puts known +46.28 first, -11.86 second, Unknown last.
    assert_eq!(
        log_page.data.items[0].realized_net_pnl,
        MonetaryAmount::Known(dec("46.28"))
    );
    assert_eq!(
        log_page.data.items[1].realized_net_pnl,
        MonetaryAmount::Known(dec("-11.86"))
    );
    assert_eq!(
        log_page.data.items[2].realized_net_pnl,
        MonetaryAmount::Unknown
    );

    let live_known_identity = log_page.data.items[0].trade_identity.clone();
    let sim_identity = log_page.data.items[1].trade_identity.clone();
    let live_missing_fee_identity = log_page.data.items[2].trade_identity.clone();

    let detail_known = handle_v1_get_trade_by_identity(&state, live_known_identity.clone())
        .expect("get known trade detail");
    assert_eq!(detail_known.data.legs.len(), 3);
    assert_eq!(detail_known.data.average_entry_price, dec("4201"));
    assert_eq!(detail_known.data.realized_gross_pnl, dec("50"));
    assert_eq!(
        detail_known.data.realized_cost,
        MonetaryAmount::Known(dec("3.72"))
    );

    handle_v1_set_trade_risk(
        &state,
        TradeRiskInput {
            expected_identity: live_known_identity.clone(),
            initial_risk: Some("23.14".to_string()),
        },
        epoch,
    )
    .expect("set known trade initial risk");
    handle_v1_set_trade_risk(
        &state,
        TradeRiskInput {
            expected_identity: live_missing_fee_identity.clone(),
            initial_risk: Some("20.00".to_string()),
        },
        epoch,
    )
    .expect("set missing-fee trade initial risk");

    let detail_known_after_risk =
        handle_v1_get_trade_by_identity(&state, live_known_identity.clone())
            .expect("get trade after risk");
    assert_eq!(
        detail_known_after_risk.data.r_multiple,
        RMultiple::Calculated(dec("2"))
    );
    let detail_missing_after_risk =
        handle_v1_get_trade_by_identity(&state, live_missing_fee_identity.clone())
            .expect("get missing-fee trade after risk");
    assert_eq!(
        detail_missing_after_risk.data.r_multiple,
        RMultiple::Unknown
    );

    // Step 4: Tags CRUD, attachment, and tag-filtered Trade Log queries.
    let breakout_tag = handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "Breakout".to_string(),
        },
        epoch,
    )
    .expect("create Breakout tag")
    .data;
    let draft_tag = handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "DraftTag".to_string(),
        },
        epoch,
    )
    .expect("create DraftTag")
    .data;
    let renamed_tag = handle_v1_rename_tag(
        &state,
        RenameTagInput {
            tag_id: draft_tag.tag_id,
            name: "Missing Fee Review".to_string(),
        },
        epoch,
    )
    .expect("rename tag")
    .data;
    assert_eq!(renamed_tag.name, "Missing Fee Review");

    handle_v1_attach_trade_tag(
        &state,
        TradeTagMutationInput {
            expected_identity: live_known_identity.clone(),
            tag_id: breakout_tag.tag_id,
        },
        epoch,
    )
    .expect("attach Breakout tag");
    handle_v1_attach_trade_tag(
        &state,
        TradeTagMutationInput {
            expected_identity: live_missing_fee_identity.clone(),
            tag_id: renamed_tag.tag_id,
        },
        epoch,
    )
    .expect("attach Missing Fee Review tag");

    let tag_filtered_log = handle_v1_query_trades(
        &state,
        Some(TradeLogQuery {
            tag_ids: vec![breakout_tag.tag_id],
            tag_match_mode: TagFilterMode::All,
            ..Default::default()
        }),
    )
    .expect("query trades filtered by Breakout tag");
    assert_eq!(tag_filtered_log.data.total_items, 1);
    assert_eq!(
        tag_filtered_log.data.items[0].trade_identity,
        live_known_identity
    );

    // Step 5: Trade Notes (including formula-like prefix to verify CSV export neutralization
    // and literal HTML-like text to verify verbatim non-executed storage).
    let note_body =
        "=SUM(A1:A2) synthetic note with **safe markdown** and literal <script>noop()</script>."
            .to_string();
    handle_v1_set_trade_note(
        &state,
        SetTradeNoteInput {
            expected_identity: live_known_identity.clone(),
            body: note_body.clone(),
        },
        epoch,
    )
    .expect("save trade note");

    let annotations = handle_v1_get_trade_annotations(&state, live_known_identity.clone())
        .expect("get trade annotations");
    assert_eq!(annotations.data.tags.len(), 1);
    assert_eq!(annotations.data.tags[0].name, "Breakout");
    assert_eq!(
        annotations.data.note.as_ref().expect("saved note").body,
        note_body
    );

    // Step 6: Performance Report with live/simulation separation and Trade Log parity.
    let report = handle_v1_query_report(
        &state,
        Some(TradeReportQuery {
            separate_simulation_accounts: true,
            ..Default::default()
        }),
    )
    .expect("query performance report")
    .data;
    assert!(!report.is_empty);
    assert_eq!(report.total_trade_count, 3);
    assert_eq!(report.live_trade_count, 2);
    assert_eq!(report.simulation_trade_count, 1);
    assert_eq!(report.missing_cost_trade_count, 1);
    assert_eq!(report.currencies, vec!["USD"]);
    assert_eq!(report.sections.len(), 2);

    let live_section = report
        .sections
        .iter()
        .find(|s| s.scope == ReportAccountScope::Live)
        .expect("live report section");
    assert_eq!(live_section.trade_count, 2);
    assert_eq!(
        live_section.currencies[0].summary.realized_gross_pnl,
        dec("70")
    );
    assert_eq!(
        live_section.currencies[0].summary.realized_net_pnl,
        MonetaryAmount::Unknown
    );
    assert!(
        live_section.currencies[0]
            .realized_curve
            .has_unknown_net_segment
    );
    assert!(live_section.currencies[0]
        .by_tag
        .iter()
        .any(|row| row.tag_name == "Breakout" && row.metrics.trade_count == 1));

    let sim_section = report
        .sections
        .iter()
        .find(|s| s.scope == ReportAccountScope::Simulation)
        .expect("simulation report section");
    assert_eq!(sim_section.trade_count, 1);
    assert_eq!(
        sim_section.currencies[0].summary.realized_net_pnl,
        MonetaryAmount::Known(dec("-11.86"))
    );

    // Tag-filtered report must match tag-filtered trade log.
    let breakout_report = handle_v1_query_report(
        &state,
        Some(TradeReportQuery {
            tag_ids: vec![breakout_tag.tag_id],
            tag_match_mode: TagFilterMode::All,
            separate_simulation_accounts: true,
            ..Default::default()
        }),
    )
    .expect("query breakout report")
    .data;
    assert_eq!(breakout_report.total_trade_count, 1);
    assert_eq!(
        breakout_report.sections[0].currencies[0]
            .summary
            .realized_net_pnl,
        MonetaryAmount::Known(dec("46.28"))
    );
    assert_eq!(
        breakout_report.sections[0].currencies[0].summary.average_r,
        RMultiple::Calculated(dec("2"))
    );

    // Step 7: WAL-Compatible Backup, Formula-Safe CSV Export, & Restore into Empty Profile.
    let backup_payload = handle_v1_create_backup(
        &state,
        Some(CreateBackupRequest {
            include_bytes: true,
        }),
        epoch,
    )
    .expect("create WAL-safe backup")
    .data;
    assert_eq!(backup_payload.backup.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(backup_payload.backup.account_count, 2);
    assert_eq!(backup_payload.backup.instrument_count, 2);
    assert_eq!(backup_payload.backup.fill_count, 7);
    assert_eq!(backup_payload.backup.trade_count, 3);
    assert_eq!(backup_payload.backup.tag_count, 2);
    assert_eq!(backup_payload.backup.note_count, 1);

    let backup_bytes_b64 = backup_payload
        .bytes_base64
        .clone()
        .expect("backup includes base64 bytes");
    let backup_bytes = decode_base64(&backup_bytes_b64);
    assert_eq!(&backup_bytes[..16], SQLITE_HEADER_MAGIC);

    // Export formula-safe CSV for trades and verify leading '=' note cell is neutralized.
    let csv_export = handle_v1_export_csv(
        &state,
        Some(CsvExportQuery {
            dataset: CsvExportDataset::Trades,
            ..Default::default()
        }),
    )
    .expect("export safe trades CSV")
    .data;
    assert_eq!(csv_export.row_count, 3);
    assert!(
        csv_export.sanitized_cell_count >= 1,
        "formula-prefixed note must be neutralized"
    );
    assert!(csv_export.csv_content.contains("'=SUM(A1:A2)"));

    // Restore the backup into a brand-new empty profile and verify full fidelity.
    let restore_dir = TempDir::new().expect("create temporary restore profile directory");
    let restore_db_path = resolve_app_journal_path(restore_dir.path());
    let restore_state =
        JournalState::open(&restore_db_path).expect("open empty temporary restore journal");
    assert_eq!(
        handle_v1_get_journal_info(&restore_state)
            .expect("empty restore info")
            .data
            .trade_count,
        0
    );

    let backup_source = BackupSource::InlineBytes {
        label: backup_payload.backup.backup_id.clone(),
        bytes_base64: backup_bytes_b64,
    };
    let inspection = handle_v1_inspect_backup(
        &restore_state,
        InspectBackupRequest {
            source: backup_source.clone(),
            options: BackupRestoreOptions::default(),
        },
    )
    .expect("inspect backup read-only")
    .data;
    assert_eq!(inspection.sha256, backup_payload.backup.sha256);
    assert_eq!(inspection.trade_count, 3);
    assert_eq!(inspection.tag_count, 2);
    assert_eq!(inspection.note_count, 1);

    let restored = handle_v1_restore_backup(
        &restore_state,
        RestoreBackupRequest {
            source: backup_source,
            options: BackupRestoreOptions {
                max_file_bytes: None,
                expected_sha256: Some(inspection.sha256),
            },
        },
        INITIAL_WORKSPACE_EPOCH,
    )
    .expect("restore verified backup")
    .data;
    assert_eq!(restored.active_schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(restored.journal_info.trade_count, 3);
    assert_eq!(
        handle_v1_get_trade_annotations(&restore_state, live_known_identity.clone())
            .expect("restored annotations")
            .data
            .note
            .expect("restored note")
            .body,
        note_body
    );
    let restored_report = handle_v1_query_report(
        &restore_state,
        Some(TradeReportQuery {
            separate_simulation_accounts: true,
            ..Default::default()
        }),
    )
    .expect("restored report")
    .data;
    assert_eq!(restored_report, report);

    // Step 8: Separate Demo Mode lifecycle & safe removal without touching user data.
    let user_backups_before = handle_v1_list_backups(&state)
        .expect("list user backups before demo")
        .data;
    assert_eq!(user_backups_before.len(), 1);

    let demo_status_before = handle_v1_get_demo_status(&state)
        .expect("demo status before")
        .data;
    assert_eq!(demo_status_before.active_mode, WorkspaceMode::User);
    assert!(!demo_status_before.demo_exists);

    let entered_resp = handle_v1_enter_demo_mode(&state, None).expect("enter isolated demo mode");
    assert_eq!(entered_resp.workspace_id, DEMO_WORKSPACE_ID);
    assert!(entered_resp.workspace_epoch > epoch);
    epoch = entered_resp.workspace_epoch;
    let entered = entered_resp.data;
    assert!(entered.seeded_fresh);
    assert_eq!(entered.status.active_mode, WorkspaceMode::Demo);
    assert_eq!(entered.status.demo_seed, DEFAULT_DEMO_SEED);
    assert_eq!(entered.journal_info.account_count, 3);
    assert!(entered.journal_info.trade_count >= 6);

    let demo_accounts: Vec<String> = handle_v1_list_accounts(&state, Some(true))
        .expect("list demo accounts")
        .data
        .into_iter()
        .map(|a| a.account_id)
        .collect();
    assert_eq!(demo_accounts, vec!["DEMO-A", "DEMO-B", "PAPER-A"]);

    // Verify demo DB uses FillJournal's application_id and is physically separate.
    let demo_db_path = resolve_demo_db_path(&user_db_path);
    assert_ne!(demo_db_path, user_db_path);
    assert_sqlite_application_id_and_schema(&demo_db_path);

    // Mutate Demo Mode (add tag + demo backup), then exit and re-enter to verify persistence.
    handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "Demo Experiment Tag".to_string(),
        },
        epoch,
    )
    .expect("create tag inside demo mode");
    handle_v1_create_backup(&state, None, epoch).expect("create backup inside demo mode");

    let exited_resp = handle_v1_exit_demo_mode(&state).expect("exit demo mode");
    assert_eq!(exited_resp.workspace_id, USER_WORKSPACE_ID);
    assert!(exited_resp.workspace_epoch > epoch);
    epoch = exited_resp.workspace_epoch;
    let exited = exited_resp.data;
    assert_eq!(exited.status.active_mode, WorkspaceMode::User);
    assert!(exited.status.demo_exists);
    assert_eq!(exited.status.demo_backup_count, 1);
    assert_eq!(exited.journal_info.account_count, 2);
    assert_eq!(exited.journal_info.trade_count, 3);

    // Reset Demo Mode to clean seed and create another demo backup.
    let reset_resp = handle_v1_reset_demo_mode(&state, None).expect("reset demo mode");
    assert_eq!(reset_resp.workspace_id, DEMO_WORKSPACE_ID);
    assert!(reset_resp.workspace_epoch > epoch);
    epoch = reset_resp.workspace_epoch;
    let reset = reset_resp.data;
    assert!(reset.seeded_fresh);
    assert_eq!(reset.status.active_mode, WorkspaceMode::Demo);
    assert_eq!(reset.status.demo_backup_count, 0);
    assert!(!handle_v1_list_tags(&state)
        .expect("list demo tags after reset")
        .data
        .iter()
        .any(|t| t.name == "Demo Experiment Tag"));
    handle_v1_create_backup(&state, None, epoch).expect("create second demo backup");

    // Remove Demo Data directly while in Demo Mode -> must switch back and preserve user journal.
    let removed_resp = handle_v1_remove_demo_data(&state).expect("remove demo data");
    assert_eq!(removed_resp.workspace_id, USER_WORKSPACE_ID);
    assert!(removed_resp.workspace_epoch > epoch);
    let removed = removed_resp.data;
    assert!(removed.switched_to_user_journal);
    assert!(removed.removed_demo_database);
    assert_eq!(removed.removed_demo_backups, 1);
    assert_eq!(removed.status.active_mode, WorkspaceMode::User);
    assert!(!removed.status.demo_exists);
    assert!(!demo_db_path.exists());

    // Confirm user's accounts, trades, tags, notes, reports, and managed backups are untouched.
    let user_accounts_after: Vec<String> = handle_v1_list_accounts(&state, Some(true))
        .expect("user accounts after demo removal")
        .data
        .into_iter()
        .map(|a| a.account_id)
        .collect();
    assert_eq!(user_accounts_after, vec!["SYN-LIVE-1", "SYN-SIM-1"]);
    assert_eq!(
        handle_v1_get_trade_by_identity(&state, sim_identity)
            .expect("user sim trade still exists")
            .data
            .realized_net_pnl,
        MonetaryAmount::Known(dec("-11.86"))
    );
    assert_eq!(
        handle_v1_get_trade_annotations(&state, live_known_identity)
            .expect("user annotations intact")
            .data
            .note
            .expect("user note intact")
            .body,
        note_body
    );
    assert_eq!(
        handle_v1_query_report(
            &state,
            Some(TradeReportQuery {
                separate_simulation_accounts: true,
                ..Default::default()
            }),
        )
        .expect("user report intact")
        .data,
        report
    );
    let user_backups_after = handle_v1_list_backups(&state)
        .expect("user backups after demo removal")
        .data;
    assert_eq!(user_backups_after, user_backups_before);

    // Step 9: Renderer cannot inject arbitrary paths into EnterDemoModeRequest.
    let bad_req = serde_json::json!({
        "seed": 20260105,
        "path": "/etc/passwd"
    });
    assert!(
        serde_json::from_value::<EnterDemoModeRequest>(bad_req).is_err(),
        "EnterDemoModeRequest must reject arbitrary path fields"
    );
}

#[cfg(unix)]
#[test]
fn demo_reset_refuses_when_personal_backups_symlink_points_to_demo_backups() {
    use std::os::unix::fs::symlink;

    let temp_dir = TempDir::new().expect("create temp app data dir");
    let user_db_path = resolve_app_journal_path(temp_dir.path());
    let demo_db_path = resolve_demo_db_path(&user_db_path);
    let demo_backups_dir = resolve_backups_dir(&demo_db_path);
    let user_backups_dir = resolve_backups_dir(&user_db_path);

    let state = JournalState::open(&user_db_path).expect("open state");
    // Enter Demo Mode first and create a demo backup, then alias personal backups -> demo/backups.
    let demo_epoch = handle_v1_enter_demo_mode(&state, None)
        .expect("enter demo mode")
        .workspace_epoch;
    let backup = handle_v1_create_backup(&state, None, demo_epoch)
        .expect("create demo backup")
        .data
        .backup;
    let backup_path = demo_backups_dir.join(&backup.backup_id);
    assert!(backup_path.exists());

    symlink(&demo_backups_dir, &user_backups_dir).expect("symlink personal backups to demo");

    let reset_err = handle_v1_reset_demo_mode(&state, None)
        .expect_err("demo reset must refuse when personal backups directory resolves into demo");
    assert_eq!(reset_err.code, "VALIDATION_ERROR");
    assert!(
        backup_path.exists(),
        "personal/aliased backup must not be deleted by refused demo reset"
    );
    assert_eq!(
        handle_v1_get_demo_status(&state)
            .expect("status after refused reset")
            .data
            .active_mode,
        WorkspaceMode::Demo
    );
}

#[test]
fn demo_entry_rejects_hard_linked_personal_journal() {
    let temp_dir = TempDir::new().expect("create temp app data dir");
    let user_db_path = resolve_app_journal_path(temp_dir.path());
    let demo_dir = resolve_demo_dir(&user_db_path);
    let demo_db_path = resolve_demo_db_path(&user_db_path);

    let state = JournalState::open(&user_db_path).expect("open personal state");
    handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "PersonalOnly".to_string(),
        },
        INITIAL_WORKSPACE_EPOCH,
    )
    .expect("create personal tag");

    fs::create_dir_all(&demo_dir).expect("create demo dir");
    fs::hard_link(&user_db_path, &demo_db_path)
        .expect("hard-link personal journal into demo database path");

    let enter_err = handle_v1_enter_demo_mode(&state, None)
        .expect_err("entering Demo Mode must reject a demo DB hard-linked to the personal journal");
    assert_eq!(enter_err.code, "VALIDATION_ERROR");

    // Backend must remain on the personal journal and not delete it on remove_demo_data.
    let remove_err = handle_v1_remove_demo_data(&state)
        .expect_err("removing demo data must refuse when demo DB hard-links personal journal");
    assert_eq!(remove_err.code, "VALIDATION_ERROR");
    assert!(user_db_path.exists());
    let personal_tags = handle_v1_list_tags(&state)
        .expect("list personal tags")
        .data;
    assert_eq!(personal_tags.len(), 1);
    assert_eq!(personal_tags[0].name, "PersonalOnly");
}

#[cfg(unix)]
#[test]
fn demo_entry_rejects_personal_journal_symlink_pointing_to_demo_database() {
    use std::os::unix::fs::symlink;

    let temp_dir = TempDir::new().expect("create temp app data dir");
    let user_db_path = resolve_app_journal_path(temp_dir.path());
    let demo_dir = resolve_demo_dir(&user_db_path);
    let demo_db_path = resolve_demo_db_path(&user_db_path);

    fs::create_dir_all(&demo_dir).expect("create demo dir");
    {
        let mut store = JournalStore::open(&demo_db_path).expect("create demo db target");
        seed_demo_store(&mut store, DEFAULT_DEMO_SEED).expect("seed target");
    }
    symlink(&demo_db_path, &user_db_path).expect("symlink personal journal path to demo database");

    let state = JournalState::open(&user_db_path).expect("open symlinked personal state");
    let enter_err = handle_v1_enter_demo_mode(&state, None)
        .expect_err("entering Demo Mode must reject personal journal symlink pointing into demo");
    assert_eq!(enter_err.code, "VALIDATION_ERROR");
}

#[cfg(unix)]
#[test]
fn demo_entry_rejects_directory_alias_overlapping_personal_journal() {
    use std::os::unix::fs::symlink;

    let temp_dir = TempDir::new().expect("create temp app data dir");
    let user_db_path = resolve_app_journal_path(temp_dir.path());
    let demo_dir = resolve_demo_dir(&user_db_path);

    // Alias demo/ -> app_data_dir so demo/ shares the personal journal's directory.
    let state = JournalState::open(&user_db_path).expect("open personal state");
    symlink(temp_dir.path(), &demo_dir).expect("symlink demo dir to app data dir");

    let enter_err = handle_v1_enter_demo_mode(&state, None)
        .expect_err("entering Demo Mode must reject a directory alias pointing to personal dir");
    assert_eq!(enter_err.code, "VALIDATION_ERROR");
}

#[test]
fn failed_demo_removal_and_reset_never_redirect_demo_writes_to_personal_journal() {
    let temp_dir = TempDir::new().expect("create temp app data dir");
    let user_db_path = resolve_app_journal_path(temp_dir.path());
    let demo_dir = resolve_demo_dir(&user_db_path);

    let state = JournalState::open(&user_db_path).expect("open personal state");
    handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "PersonalBaseline".to_string(),
        },
        INITIAL_WORKSPACE_EPOCH,
    )
    .expect("create personal tag");

    let demo_epoch = handle_v1_enter_demo_mode(&state, None)
        .expect("enter demo mode")
        .workspace_epoch;

    // Place an unverified file inside a demo staging directory to force demo cleanup failure.
    let blocked_staging = demo_dir.join(".filljournal-staging-blocked");
    fs::create_dir_all(&blocked_staging).expect("create blocked staging dir");
    let unexpected_file = blocked_staging.join("unexpected.txt");
    fs::write(&unexpected_file, b"keep me").expect("write unexpected file");

    // 1. Failed removal must keep backend in Demo Mode; subsequent writes go to Demo, not Personal.
    let remove_err = handle_v1_remove_demo_data(&state)
        .expect_err("remove_demo_data must fail on unverified staging file");
    assert_eq!(remove_err.code, "VALIDATION_ERROR");
    assert!(unexpected_file.exists());
    assert_eq!(
        handle_v1_get_demo_status(&state)
            .expect("status after failed remove")
            .data
            .active_mode,
        WorkspaceMode::Demo
    );

    handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "DemoAfterFailedRemove".to_string(),
        },
        demo_epoch,
    )
    .expect("write after failed remove should stay in demo");

    // 2. Failed reset must also keep backend in Demo Mode; subsequent writes go to Demo, not Personal.
    let reset_err = handle_v1_reset_demo_mode(&state, None)
        .expect_err("reset_demo_mode must fail on unverified staging file");
    assert_eq!(reset_err.code, "VALIDATION_ERROR");
    assert!(unexpected_file.exists());
    assert_eq!(
        handle_v1_get_demo_status(&state)
            .expect("status after failed reset")
            .data
            .active_mode,
        WorkspaceMode::Demo
    );

    handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "DemoAfterFailedReset".to_string(),
        },
        demo_epoch,
    )
    .expect("write after failed reset should stay in demo");

    // Exit Demo Mode and verify personal journal received ZERO demo writes.
    handle_v1_exit_demo_mode(&state).expect("exit demo mode");
    let personal_tags: Vec<String> = handle_v1_list_tags(&state)
        .expect("list personal tags")
        .data
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(personal_tags, vec!["PersonalBaseline"]);

    // Clean the unverified fixture and verify Demo Mode removal succeeds cleanly afterwards.
    fs::remove_dir_all(&blocked_staging).expect("remove test staging blocker");
    handle_v1_enter_demo_mode(&state, None).expect("re-enter demo mode");
    let removed = handle_v1_remove_demo_data(&state)
        .expect("remove demo data once blocker is gone")
        .data;
    assert!(removed.switched_to_user_journal);
    assert!(removed.removed_demo_database);
    assert_eq!(removed.status.active_mode, WorkspaceMode::User);
}

fn read_tag_names_directly(db_path: &Path) -> Vec<String> {
    let conn = rusqlite::Connection::open(db_path).expect("open sqlite db directly");
    let mut stmt = conn
        .prepare("SELECT name FROM tags ORDER BY name ASC")
        .expect("prepare tags query");
    stmt.query_map([], |row| row.get::<_, String>(0))
        .expect("query tag names")
        .map(|row| row.expect("decode tag name"))
        .collect()
}

#[test]
fn late_demo_removal_and_exit_failures_never_redirect_writes_to_personal_journal() {
    let temp_dir = TempDir::new().expect("create temp app data dir");
    let user_db_path = resolve_app_journal_path(temp_dir.path());
    let demo_db_path = resolve_demo_db_path(&user_db_path);

    let state = JournalState::open(&user_db_path).expect("open personal state");
    handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "PersonalBaseline".to_string(),
        },
        INITIAL_WORKSPACE_EPOCH,
    )
    .expect("create personal baseline tag");

    let demo_epoch = handle_v1_enter_demo_mode(&state, None)
        .expect("enter demo mode")
        .workspace_epoch;

    // Break the personal journal in a way that passes JournalStore::open
    // (valid application_id and schema_version == 4) but causes journal_info()
    // to fail late with SQLITE_ERROR.
    {
        let conn = rusqlite::Connection::open(&user_db_path).expect("open personal db directly");
        conn.execute("DROP TABLE positions", [])
            .expect("drop positions table in synthetic personal db");
    }

    // 1. Late demo removal failure must not publish a switch to the personal journal,
    // must not delete the demo database, and must not redirect writes to personal DB.
    let remove_err = handle_v1_remove_demo_data(&state)
        .expect_err("remove_demo_data must fail when personal journal_info fails");
    assert_eq!(remove_err.code, "SQLITE_ERROR");
    assert!(
        demo_db_path.exists(),
        "demo database must remain intact when personal target validation fails"
    );
    assert_eq!(
        handle_v1_get_demo_status(&state)
            .expect("status after failed late remove")
            .data
            .active_mode,
        WorkspaceMode::Demo
    );

    handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "DemoAfterLateRemoveFailure".to_string(),
        },
        demo_epoch,
    )
    .expect("tag write after failed late remove must remain in demo workspace");

    // 2. Equivalent late exit failure must also keep backend on Demo Mode and
    // never redirect subsequent writes to the personal journal.
    let exit_err = handle_v1_exit_demo_mode(&state)
        .expect_err("exit_demo_mode must fail when personal journal_info fails");
    assert_eq!(exit_err.code, "SQLITE_ERROR");
    assert_eq!(
        handle_v1_get_demo_status(&state)
            .expect("status after failed late exit")
            .data
            .active_mode,
        WorkspaceMode::Demo
    );

    handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "DemoAfterLateExitFailure".to_string(),
        },
        demo_epoch,
    )
    .expect("tag write after failed late exit must remain in demo workspace");

    // Personal journal must have received ZERO demo writes.
    assert_eq!(
        read_tag_names_directly(&user_db_path),
        vec!["PersonalBaseline"]
    );

    // Demo journal must still hold both demo writes cleanly.
    let demo_tags: Vec<String> = handle_v1_list_tags(&state)
        .expect("list demo tags")
        .data
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert!(demo_tags.iter().any(|t| t == "DemoAfterLateRemoveFailure"));
    assert!(demo_tags.iter().any(|t| t == "DemoAfterLateExitFailure"));
}

#[test]
fn late_demo_entry_failure_on_broken_demo_journal_preserves_personal_workspace() {
    let temp_dir = TempDir::new().expect("create temp app data dir");
    let user_db_path = resolve_app_journal_path(temp_dir.path());
    let demo_db_path = resolve_demo_db_path(&user_db_path);

    let state = JournalState::open(&user_db_path).expect("open personal state");
    handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "PersonalBaseline".to_string(),
        },
        INITIAL_WORKSPACE_EPOCH,
    )
    .expect("create personal tag");

    handle_v1_enter_demo_mode(&state, None).expect("initial enter demo mode");
    let user_epoch = handle_v1_exit_demo_mode(&state)
        .expect("exit demo mode")
        .workspace_epoch;

    // Break the inactive demo DB so JournalStore::open succeeds but journal_info fails.
    {
        let conn = rusqlite::Connection::open(&demo_db_path).expect("open demo db directly");
        conn.execute("DROP TABLE positions", [])
            .expect("drop positions table in synthetic demo db");
    }

    let enter_err = handle_v1_enter_demo_mode(&state, None)
        .expect_err("entering demo must fail when demo journal_info fails");
    assert_eq!(enter_err.code, "SQLITE_ERROR");

    // Backend must remain cleanly on the personal journal.
    handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "PersonalAfterFailedEnter".to_string(),
        },
        user_epoch,
    )
    .expect("write after failed enter must remain in personal journal");
    assert_eq!(
        read_tag_names_directly(&user_db_path),
        vec!["PersonalAfterFailedEnter", "PersonalBaseline"]
    );

    // Resetting Demo Mode replaces the broken demo DB cleanly while preserving personal data.
    let reset = handle_v1_reset_demo_mode(&state, None)
        .expect("reset demo mode should rebuild broken demo db")
        .data;
    assert_eq!(reset.status.active_mode, WorkspaceMode::Demo);
    assert!(reset.seeded_fresh);
    handle_v1_exit_demo_mode(&state).expect("exit back to personal journal");
    assert_eq!(
        read_tag_names_directly(&user_db_path),
        vec!["PersonalAfterFailedEnter", "PersonalBaseline"]
    );
}

#[cfg(unix)]
#[test]
fn late_demo_reset_failure_fails_closed_without_redirecting_to_personal_journal() {
    use std::os::unix::fs::PermissionsExt;

    struct RestorePermissionsGuard {
        dir: std::path::PathBuf,
        file: std::path::PathBuf,
    }
    impl Drop for RestorePermissionsGuard {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o755));
            let _ = fs::set_permissions(&self.file, fs::Permissions::from_mode(0o644));
        }
    }

    let temp_dir = TempDir::new().expect("create temp app data dir");
    let user_db_path = resolve_app_journal_path(temp_dir.path());
    let demo_dir = resolve_demo_dir(&user_db_path);
    let demo_db_path = resolve_demo_db_path(&user_db_path);

    let state = JournalState::open(&user_db_path).expect("open personal state");
    handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "PersonalBaseline".to_string(),
        },
        INITIAL_WORKSPACE_EPOCH,
    )
    .expect("create personal tag");

    let demo_epoch = handle_v1_enter_demo_mode(&state, None)
        .expect("enter demo mode")
        .workspace_epoch;

    // Make demo DB read-only and demo directory non-writable so Phase 1 preflight
    // and Phase 2 auxiliary cleanup pass, and Phase 3 database unlink fails AFTER
    // the active demo handle has been released.
    let _perm_guard = RestorePermissionsGuard {
        dir: demo_dir.clone(),
        file: demo_db_path.clone(),
    };
    fs::set_permissions(&demo_db_path, fs::Permissions::from_mode(0o444))
        .expect("mark demo db read-only");
    fs::set_permissions(&demo_dir, fs::Permissions::from_mode(0o555))
        .expect("mark demo dir non-writable");

    let reset_err = handle_v1_reset_demo_mode(&state, None);
    if reset_err.is_ok() {
        // Running as root ignores chmod 0o555/0o444; skip permission-based failure assertion.
        return;
    }
    let reset_err = reset_err.expect_err("reset must fail when demo database cannot be unlinked");
    assert_eq!(reset_err.code, "IO_ERROR");

    // Backend must remain on Demo Mode and fail closed on writes (never redirecting to personal).
    assert_eq!(
        handle_v1_get_demo_status(&state)
            .expect("status after failed late reset")
            .data
            .active_mode,
        WorkspaceMode::Demo
    );

    let write_err = handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "TagAfterFailedLateReset".to_string(),
        },
        demo_epoch,
    )
    .expect_err("writes after failed late reset must fail rather than reaching personal journal");
    assert!(
        matches!(
            write_err.code.as_str(),
            "STORAGE_UNAVAILABLE" | "SQLITE_ERROR"
        ),
        "expected fail-closed STORAGE_UNAVAILABLE or read-only demo SQLITE_ERROR, got {}",
        write_err.code
    );

    // Personal journal must remain untouched.
    assert_eq!(
        read_tag_names_directly(&user_db_path),
        vec!["PersonalBaseline"]
    );

    // Exiting Demo Mode back to the healthy personal journal still recovers cleanly.
    let exited = handle_v1_exit_demo_mode(&state)
        .expect("exit demo mode should recover cleanly to healthy personal journal")
        .data;
    assert_eq!(exited.status.active_mode, WorkspaceMode::User);
    assert_eq!(
        read_tag_names_directly(&user_db_path),
        vec!["PersonalBaseline"]
    );
}

#[test]
fn stale_epoch_writes_are_rejected_atomically_across_journal_switches() {
    use std::sync::{Arc, Barrier};

    let temp_dir = TempDir::new().expect("create temp app data dir");
    let user_db_path = resolve_app_journal_path(temp_dir.path());
    let state = Arc::new(JournalState::open(&user_db_path).expect("open personal state"));

    let initial_epoch = state.active_workspace_epoch().expect("initial epoch");
    assert_eq!(initial_epoch, INITIAL_WORKSPACE_EPOCH);
    assert_eq!(
        state.active_workspace_id().expect("initial workspace id"),
        USER_WORKSPACE_ID
    );

    handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "PersonalOnly".to_string(),
        },
        initial_epoch,
    )
    .expect("create baseline personal tag");

    // Enter Demo Mode -> epoch advances and workspace_id switches to "demo".
    let entered = handle_v1_enter_demo_mode(&state, None).expect("enter demo mode");
    let demo_epoch = entered.workspace_epoch;
    assert_eq!(entered.workspace_id, DEMO_WORKSPACE_ID);
    assert!(demo_epoch > initial_epoch);

    let demo_trades = handle_v1_query_trades(&state, None)
        .expect("list demo trades")
        .data
        .items;
    let demo_trade_identity = demo_trades[0].trade_identity.clone();

    // A stale write carrying the pre-switch personal epoch must be rejected in Demo Mode.
    let stale_in_demo = handle_v1_create_tag(
        &state,
        CreateTagInput {
            name: "StaleUserTag".to_string(),
        },
        initial_epoch,
    )
    .expect_err("stale personal epoch write must be rejected in Demo Mode");
    assert_eq!(stale_in_demo.code, "WORKSPACE_EPOCH_MISMATCH");

    // Exit Demo Mode -> epoch advances and workspace_id returns to "user".
    let exited = handle_v1_exit_demo_mode(&state).expect("exit demo mode");
    let user_epoch_after_exit = exited.workspace_epoch;
    assert_eq!(exited.workspace_id, USER_WORKSPACE_ID);
    assert!(user_epoch_after_exit > demo_epoch);

    // Every writing IPC operation carrying the stale demo_epoch must be rejected
    // atomically without writing a single byte to the personal journal.
    assert_eq!(
        handle_v1_create_tag(
            &state,
            CreateTagInput {
                name: "LeakedDemoTag".to_string(),
            },
            demo_epoch,
        )
        .expect_err("stale demo create_tag must fail")
        .code,
        "WORKSPACE_EPOCH_MISMATCH"
    );
    assert_eq!(
        handle_v1_create_account(
            &state,
            CreateAccountInput {
                account_id: "LEAK-ACC".to_string(),
                display_name: "Leaked Account".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            },
            demo_epoch,
        )
        .expect_err("stale demo create_account must fail")
        .code,
        "WORKSPACE_EPOCH_MISMATCH"
    );
    assert_eq!(
        handle_v1_create_instrument(
            &state,
            CreateInstrumentInput {
                symbol: "SYN-LEAK".to_string(),
                root_symbol: Some("SYN-LEAK".to_string()),
                name: "Leaked Instrument".to_string(),
                asset_class: AssetClass::Future,
                currency: "USD".to_string(),
                multiplier: "1".to_string(),
                tick_size: None,
            },
            demo_epoch,
        )
        .expect_err("stale demo create_instrument must fail")
        .code,
        "WORKSPACE_EPOCH_MISMATCH"
    );
    assert_eq!(
        handle_v1_set_trade_note(
            &state,
            SetTradeNoteInput {
                expected_identity: demo_trade_identity.clone(),
                body: "Leaked demo note".to_string(),
            },
            demo_epoch,
        )
        .expect_err("stale demo set_trade_note must fail")
        .code,
        "WORKSPACE_EPOCH_MISMATCH"
    );
    assert_eq!(
        handle_v1_set_trade_risk(
            &state,
            TradeRiskInput {
                expected_identity: demo_trade_identity,
                initial_risk: Some("10.00".to_string()),
            },
            demo_epoch,
        )
        .expect_err("stale demo set_trade_risk must fail")
        .code,
        "WORKSPACE_EPOCH_MISMATCH"
    );
    assert_eq!(
        handle_v1_create_backup(&state, None, demo_epoch)
            .expect_err("stale demo create_backup must fail")
            .code,
        "WORKSPACE_EPOCH_MISMATCH"
    );

    // Personal journal must contain ONLY the baseline tag and zero leaked accounts/backups.
    assert_eq!(read_tag_names_directly(&user_db_path), vec!["PersonalOnly"]);
    assert!(handle_v1_list_accounts(&state, Some(true))
        .expect("list personal accounts")
        .data
        .is_empty());
    assert!(handle_v1_list_backups(&state)
        .expect("list personal backups")
        .data
        .is_empty());

    // Resetting Demo Mode must also advance the epoch so pre-reset writes are rejected.
    let reentered = handle_v1_enter_demo_mode(&state, None).expect("re-enter demo mode");
    let pre_reset_epoch = reentered.workspace_epoch;
    let reset = handle_v1_reset_demo_mode(&state, None).expect("reset demo mode");
    assert!(reset.workspace_epoch > pre_reset_epoch);
    assert_eq!(
        handle_v1_create_tag(
            &state,
            CreateTagInput {
                name: "PreResetTag".to_string(),
            },
            pre_reset_epoch,
        )
        .expect_err("pre-reset epoch write must fail after reset")
        .code,
        "WORKSPACE_EPOCH_MISMATCH"
    );

    // Concurrent race check: one thread exits Demo Mode while another thread tries
    // to create a tag with the Demo epoch. Under the shared mutex lock, the write
    // either succeeds in Demo before exit or is rejected with WORKSPACE_EPOCH_MISMATCH;
    // it can NEVER persist into the personal journal.
    let active_demo_epoch = reset.workspace_epoch;
    let barrier = Arc::new(Barrier::new(2));
    let state_exit = Arc::clone(&state);
    let barrier_exit = Arc::clone(&barrier);
    let exit_handle = std::thread::spawn(move || {
        barrier_exit.wait();
        handle_v1_exit_demo_mode(&state_exit)
    });

    let state_write = Arc::clone(&state);
    let barrier_write = Arc::clone(&barrier);
    let write_handle = std::thread::spawn(move || {
        barrier_write.wait();
        handle_v1_create_tag(
            &state_write,
            CreateTagInput {
                name: "ConcurrentDemoTag".to_string(),
            },
            active_demo_epoch,
        )
    });

    let exit_res = exit_handle.join().expect("join exit thread");
    assert!(exit_res.is_ok(), "exit must succeed: {exit_res:?}");
    let write_res = write_handle.join().expect("join write thread");
    match write_res {
        Ok(resp) => assert_eq!(resp.workspace_id, DEMO_WORKSPACE_ID),
        Err(err) => assert_eq!(err.code, "WORKSPACE_EPOCH_MISMATCH"),
    }

    assert_eq!(read_tag_names_directly(&user_db_path), vec!["PersonalOnly"]);
}
