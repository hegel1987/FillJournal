pub mod ipc;

use std::path::{Path, PathBuf};

use filljournal_calc::{
    engine_status, summarize_fill, CalculationOutput, FillInput, FillSummary, Position, Trade,
};
use filljournal_storage::{
    AccountRecord, CreateAccountInput, CreateInstrumentInput, InstrumentRecord, JournalInfo,
    NewFillInput, StoredFill, StoredTradeRisk, TradeRiskAnchor, TradeRiskInput, UpdateAccountInput,
    UpdateInstrumentInput, CURRENT_SCHEMA_VERSION,
};
use serde::{Deserialize, Serialize};
use tauri::{Manager, State};

pub use ipc::{DeleteResult, IpcError, IpcResponse, JournalState, IPC_API_VERSION};

/// Dedicated filename for FillJournal's local SQLite database inside the
/// operating system's application data directory.
pub const JOURNAL_DB_FILENAME: &str = "filljournal.sqlite3";

/// Resolves the FillJournal database path strictly inside the given OS
/// application data directory.
pub fn resolve_app_journal_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(JOURNAL_DB_FILENAME)
}

/// Status payload returned to the frontend over Tauri IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatus {
    pub app_name: String,
    pub app_version: String,
    pub ipc_transport: String,
    pub ipc_api_version: u32,
    pub schema_version: u32,
    pub calc_status: String,
    pub sample_summary: FillSummary,
}

/// Builds a deterministic status payload reporting app, IPC, schema, and
/// calculation crate readiness.
pub fn build_app_status() -> Result<AppStatus, String> {
    let sample_summary = summarize_fill(FillInput {
        gross_pnl_cents: 12_500,
        commission_cents: 450,
        fees_cents: 125,
    })
    .map_err(|err| err.to_string())?;

    Ok(AppStatus {
        app_name: "FillJournal".to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        ipc_transport: "tauri-ipc".to_string(),
        ipc_api_version: IPC_API_VERSION,
        schema_version: CURRENT_SCHEMA_VERSION,
        calc_status: engine_status().to_string(),
        sample_summary,
    })
}

#[tauri::command]
fn get_app_status() -> Result<AppStatus, String> {
    build_app_status()
}

#[tauri::command]
fn v1_get_journal_info(
    state: State<'_, JournalState>,
) -> Result<IpcResponse<JournalInfo>, IpcError> {
    ipc::handle_v1_get_journal_info(&state)
}

#[tauri::command]
fn v1_list_accounts(
    state: State<'_, JournalState>,
    include_archived: Option<bool>,
) -> Result<IpcResponse<Vec<AccountRecord>>, IpcError> {
    ipc::handle_v1_list_accounts(&state, include_archived)
}

#[tauri::command]
fn v1_create_account(
    state: State<'_, JournalState>,
    input: CreateAccountInput,
) -> Result<IpcResponse<AccountRecord>, IpcError> {
    ipc::handle_v1_create_account(&state, input)
}

#[tauri::command]
fn v1_update_account(
    state: State<'_, JournalState>,
    input: UpdateAccountInput,
) -> Result<IpcResponse<AccountRecord>, IpcError> {
    ipc::handle_v1_update_account(&state, input)
}

#[tauri::command]
fn v1_set_account_archived(
    state: State<'_, JournalState>,
    account_id: String,
    archived: bool,
) -> Result<IpcResponse<AccountRecord>, IpcError> {
    ipc::handle_v1_set_account_archived(&state, account_id, archived)
}

#[tauri::command]
fn v1_delete_account(
    state: State<'_, JournalState>,
    account_id: String,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    ipc::handle_v1_delete_account(&state, account_id)
}

#[tauri::command]
fn v1_list_instruments(
    state: State<'_, JournalState>,
) -> Result<IpcResponse<Vec<InstrumentRecord>>, IpcError> {
    ipc::handle_v1_list_instruments(&state)
}

#[tauri::command]
fn v1_create_instrument(
    state: State<'_, JournalState>,
    input: CreateInstrumentInput,
) -> Result<IpcResponse<InstrumentRecord>, IpcError> {
    ipc::handle_v1_create_instrument(&state, input)
}

#[tauri::command]
fn v1_update_instrument(
    state: State<'_, JournalState>,
    input: UpdateInstrumentInput,
) -> Result<IpcResponse<InstrumentRecord>, IpcError> {
    ipc::handle_v1_update_instrument(&state, input)
}

#[tauri::command]
fn v1_delete_instrument(
    state: State<'_, JournalState>,
    symbol: String,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    ipc::handle_v1_delete_instrument(&state, symbol)
}

#[tauri::command]
fn v1_list_fills(
    state: State<'_, JournalState>,
    account_id: Option<String>,
    contract: Option<String>,
) -> Result<IpcResponse<Vec<StoredFill>>, IpcError> {
    ipc::handle_v1_list_fills(&state, account_id, contract)
}

#[tauri::command]
fn v1_record_fill(
    state: State<'_, JournalState>,
    input: NewFillInput,
) -> Result<IpcResponse<StoredFill>, IpcError> {
    ipc::handle_v1_record_fill(&state, input)
}

#[tauri::command]
fn v1_record_fills(
    state: State<'_, JournalState>,
    inputs: Vec<NewFillInput>,
) -> Result<IpcResponse<Vec<StoredFill>>, IpcError> {
    ipc::handle_v1_record_fills(&state, inputs)
}

#[tauri::command]
fn v1_delete_fill(
    state: State<'_, JournalState>,
    fill_row_id: i64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    ipc::handle_v1_delete_fill(&state, fill_row_id)
}

#[tauri::command]
fn v1_list_trade_risks(
    state: State<'_, JournalState>,
    account_id: Option<String>,
) -> Result<IpcResponse<Vec<StoredTradeRisk>>, IpcError> {
    ipc::handle_v1_list_trade_risks(&state, account_id)
}

#[tauri::command]
fn v1_set_trade_risk(
    state: State<'_, JournalState>,
    input: TradeRiskInput,
) -> Result<IpcResponse<StoredTradeRisk>, IpcError> {
    ipc::handle_v1_set_trade_risk(&state, input)
}

#[tauri::command]
fn v1_delete_trade_risk(
    state: State<'_, JournalState>,
    anchor: TradeRiskAnchor,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    ipc::handle_v1_delete_trade_risk(&state, anchor)
}

#[tauri::command]
fn v1_recalculate_trades(
    state: State<'_, JournalState>,
    account_id: Option<String>,
) -> Result<IpcResponse<CalculationOutput>, IpcError> {
    ipc::handle_v1_recalculate_trades(&state, account_id)
}

#[tauri::command]
fn v1_list_trades(
    state: State<'_, JournalState>,
    account_id: Option<String>,
) -> Result<IpcResponse<Vec<Trade>>, IpcError> {
    ipc::handle_v1_list_trades(&state, account_id)
}

#[tauri::command]
fn v1_list_positions(
    state: State<'_, JournalState>,
    account_id: Option<String>,
) -> Result<IpcResponse<Vec<Position>>, IpcError> {
    ipc::handle_v1_list_positions(&state, account_id)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .map_err(|err| format!("failed to resolve OS application data directory: {err}"))?;
            let db_path = resolve_app_journal_path(&app_data_dir);
            let state = JournalState::open(&db_path).map_err(|err| {
                format!(
                    "failed to initialize FillJournal SQLite database at '{}': {err}",
                    db_path.display()
                )
            })?;
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_app_status,
            v1_get_journal_info,
            v1_list_accounts,
            v1_create_account,
            v1_update_account,
            v1_set_account_archived,
            v1_delete_account,
            v1_list_instruments,
            v1_create_instrument,
            v1_update_instrument,
            v1_delete_instrument,
            v1_list_fills,
            v1_record_fill,
            v1_record_fills,
            v1_delete_fill,
            v1_list_trade_risks,
            v1_set_trade_risk,
            v1_delete_trade_risk,
            v1_recalculate_trades,
            v1_list_trades,
            v1_list_positions,
        ])
        .run(tauri::generate_context!())
        .expect("error while running FillJournal desktop application");
}

#[cfg(test)]
mod tests {
    use super::*;
    use filljournal_calc::{MonetaryAmount, RMultiple, Side};
    use filljournal_storage::{AccountKind, AssetClass};
    use tempfile::TempDir;

    struct TempJournalState {
        state: JournalState,
        _temp_dir: TempDir,
    }

    fn temp_state() -> TempJournalState {
        let temp_dir = TempDir::new().expect("create temp app data dir");
        let db_path = resolve_app_journal_path(temp_dir.path());
        let state = JournalState::open(&db_path).expect("open temp journal state");
        TempJournalState {
            state,
            _temp_dir: temp_dir,
        }
    }

    #[test]
    fn get_app_status_returns_expected_payload() {
        let status = get_app_status().expect("status command should succeed");

        assert_eq!(status.app_name, "FillJournal");
        assert_eq!(status.app_version, env!("CARGO_PKG_VERSION"));
        assert_eq!(status.ipc_transport, "tauri-ipc");
        assert_eq!(status.ipc_api_version, IPC_API_VERSION);
        assert_eq!(status.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(status.calc_status, "filljournal-calc placeholder ready");
        assert_eq!(status.sample_summary.net_pnl_cents, 11_925);
    }

    #[test]
    fn app_status_serializes_with_camel_case_keys() {
        let status = build_app_status().expect("status should build");
        let json = serde_json::to_value(&status).expect("status should serialize");

        assert_eq!(json["appName"], "FillJournal");
        assert_eq!(json["ipcTransport"], "tauri-ipc");
        assert_eq!(json["ipcApiVersion"], IPC_API_VERSION);
        assert_eq!(json["schemaVersion"], CURRENT_SCHEMA_VERSION);
        assert_eq!(json["sampleSummary"]["netPnlCents"], 11_925);
    }

    #[test]
    fn resolve_app_journal_path_uses_dedicated_filename_inside_app_data_dir() {
        let temp_dir = TempDir::new().expect("create temp dir");
        let resolved = resolve_app_journal_path(temp_dir.path());
        assert_eq!(resolved.parent(), Some(temp_dir.path()));
        assert_eq!(
            resolved.file_name().and_then(|name| name.to_str()),
            Some(JOURNAL_DB_FILENAME)
        );
    }

    #[test]
    fn versioned_v1_ipc_handlers_manage_accounts_instruments_fills_and_recalculate() {
        let temp = temp_state();
        let state = &temp.state;

        let initial_info = ipc::handle_v1_get_journal_info(state).expect("journal info");
        assert_eq!(initial_info.api_version, IPC_API_VERSION);
        assert_eq!(initial_info.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(initial_info.data.journal_mode, "wal");
        assert!(initial_info.data.foreign_keys_enabled);
        assert_eq!(initial_info.data.account_count, 0);

        let acc_a = ipc::handle_v1_create_account(
            state,
            CreateAccountInput {
                account_id: "DEMO-A".to_string(),
                display_name: "Demo Primary".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: Some("Synthetic Broker".to_string()),
                notes: None,
            },
        )
        .expect("create DEMO-A");
        assert_eq!(acc_a.api_version, IPC_API_VERSION);
        assert_eq!(acc_a.data.account_id, "DEMO-A");

        ipc::handle_v1_create_account(
            state,
            CreateAccountInput {
                account_id: "DEMO-B".to_string(),
                display_name: "Demo Secondary".to_string(),
                account_kind: AccountKind::Paper,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            },
        )
        .expect("create DEMO-B");

        let dup_err = ipc::handle_v1_create_account(
            state,
            CreateAccountInput {
                account_id: "DEMO-A".to_string(),
                display_name: "Duplicate".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            },
        )
        .expect_err("duplicate account must return structured IpcError");
        assert_eq!(dup_err.api_version, IPC_API_VERSION);
        assert_eq!(dup_err.code, "DUPLICATE_ACCOUNT");

        ipc::handle_v1_create_instrument(
            state,
            CreateInstrumentInput {
                symbol: "SYN-IDX".to_string(),
                root_symbol: Some("SYN-IDX".to_string()),
                name: "Synthetic Index".to_string(),
                asset_class: AssetClass::Future,
                currency: "USD".to_string(),
                multiplier: "5".to_string(),
                tick_size: Some("0.25".to_string()),
            },
        )
        .expect("create SYN-IDX");

        ipc::handle_v1_record_fills(
            state,
            vec![
                NewFillInput {
                    fill_id: "F-1".to_string(),
                    order_id: Some("O-1".to_string()),
                    sequence: Some(1),
                    timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                    account_id: "DEMO-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Buy,
                    quantity: "2".to_string(),
                    price: "4200".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
                NewFillInput {
                    fill_id: "F-2".to_string(),
                    order_id: Some("O-2".to_string()),
                    sequence: Some(2),
                    timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                    account_id: "DEMO-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Sell,
                    quantity: "2".to_string(),
                    price: "4204".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
                NewFillInput {
                    fill_id: "F-1".to_string(),
                    order_id: Some("O-B1".to_string()),
                    sequence: Some(1),
                    timestamp_utc: "2026-01-05T14:32:00Z".to_string(),
                    account_id: "DEMO-B".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Sell,
                    quantity: "1".to_string(),
                    price: "4202".to_string(),
                    commission: Some("0.50".to_string()),
                    fee: None,
                },
            ],
        )
        .expect("record synthetic fills");

        let recalc = ipc::handle_v1_recalculate_trades(state, None).expect("recalculate all");
        assert_eq!(recalc.api_version, IPC_API_VERSION);
        assert_eq!(recalc.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(recalc.data.trades.len(), 2);
        assert_eq!(recalc.data.positions.len(), 1);

        let demo_a_opening_fill_id = recalc
            .data
            .trades
            .iter()
            .find(|t| t.account_id == "DEMO-A")
            .expect("DEMO-A trade")
            .legs[0]
            .fill_id
            .clone();

        ipc::handle_v1_set_trade_risk(
            state,
            TradeRiskInput {
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                opening_fill_id: demo_a_opening_fill_id,
                currency: "USD".to_string(),
                initial_risk: Some("18.5".to_string()),
            },
        )
        .expect("set trade risk");

        let recalc_a = ipc::handle_v1_recalculate_trades(state, Some("DEMO-A".to_string()))
            .expect("recalculate DEMO-A");
        assert_eq!(recalc_a.data.trades.len(), 1);
        assert_eq!(
            recalc_a.data.trades[0].realized_net_pnl,
            MonetaryAmount::Known(filljournal_calc::Decimal::new(37, 0))
        );
        assert_eq!(
            recalc_a.data.trades[0].r_multiple,
            RMultiple::Calculated(filljournal_calc::Decimal::new(2, 0))
        );

        // Verify JSON serialization carries version envelope and decimal strings.
        let serialized = serde_json::to_value(&recalc_a).expect("serialize ipc response");
        assert_eq!(serialized["apiVersion"], IPC_API_VERSION);
        assert_eq!(serialized["schemaVersion"], CURRENT_SCHEMA_VERSION);
        assert!(serialized["data"]["trades"][0]["realizedGrossPnl"].is_string());
        assert_eq!(
            serialized["data"]["trades"][0]["realizedNetPnl"]["state"],
            "known"
        );
        assert!(serialized["data"]["trades"][0]["realizedNetPnl"]["value"].is_string());

        let stored_positions =
            ipc::handle_v1_list_positions(state, Some("DEMO-B".to_string())).expect("positions");
        assert_eq!(stored_positions.data.len(), 1);
        assert_eq!(stored_positions.data[0].open_fee, MonetaryAmount::Unknown);

        // Archive DEMO-B and verify list filtering.
        ipc::handle_v1_set_account_archived(state, "DEMO-B".to_string(), true)
            .expect("archive DEMO-B");
        assert_eq!(
            ipc::handle_v1_list_accounts(state, Some(false))
                .expect("active accounts")
                .data
                .len(),
            1
        );
        assert_eq!(
            ipc::handle_v1_list_accounts(state, Some(true))
                .expect("all accounts")
                .data
                .len(),
            2
        );
    }

    #[test]
    fn journal_state_rejects_newer_schema_version_with_structured_ipc_error() {
        let temp_dir = TempDir::new().expect("create temp dir");
        let db_path = resolve_app_journal_path(temp_dir.path());

        // Write a temporary v2 database using the storage crate's migration hook.
        {
            let v2 = filljournal_storage::Migration {
                version: 2,
                name: "future_schema_v2",
                sql: "CREATE TABLE future_table (id INTEGER PRIMARY KEY NOT NULL) STRICT;",
            };
            let _store = filljournal_storage::JournalStore::open_with_migrations(
                &db_path,
                &[filljournal_storage::BUILTIN_MIGRATIONS[0], v2],
            )
            .expect("create temporary v2 database");
        }

        let before = std::fs::read(&db_path).expect("read v2 bytes");
        let err = JournalState::open(&db_path)
            .err()
            .expect("v1 state must reject v2 db");
        let ipc_err = IpcError::from(err);
        assert_eq!(ipc_err.api_version, IPC_API_VERSION);
        assert_eq!(ipc_err.code, "UNSUPPORTED_NEWER_SCHEMA_VERSION");
        assert_eq!(
            std::fs::read(&db_path).expect("read v2 bytes after"),
            before
        );
    }

    #[test]
    fn v1_ipc_rejects_unsafe_sequence_and_cross_account_trade_risk() {
        let temp = temp_state();
        let state = &temp.state;

        ipc::handle_v1_create_account(
            state,
            CreateAccountInput {
                account_id: "ACC-A".to_string(),
                display_name: "Account A".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            },
        )
        .expect("create ACC-A");
        ipc::handle_v1_create_account(
            state,
            CreateAccountInput {
                account_id: "ACC-B".to_string(),
                display_name: "Account B".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            },
        )
        .expect("create ACC-B");
        ipc::handle_v1_create_instrument(
            state,
            CreateInstrumentInput {
                symbol: "SYN-X".to_string(),
                root_symbol: Some("SYN-X".to_string()),
                name: "Synthetic X".to_string(),
                asset_class: AssetClass::Future,
                currency: "USD".to_string(),
                multiplier: "1".to_string(),
                tick_size: Some("0.01".to_string()),
            },
        )
        .expect("create SYN-X");

        let seq_err = ipc::handle_v1_record_fill(
            state,
            NewFillInput {
                fill_id: "F-UNSAFE-SEQ".to_string(),
                order_id: None,
                sequence: Some(9_007_199_254_740_993),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "100".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
        )
        .expect_err("unsafe sequence must return VALIDATION_ERROR");
        assert_eq!(seq_err.api_version, IPC_API_VERSION);
        assert_eq!(seq_err.code, "VALIDATION_ERROR");

        let cross_err = ipc::handle_v1_set_trade_risk(
            state,
            TradeRiskInput {
                account_id: "ACC-B".to_string(),
                contract: "SYN-X".to_string(),
                opening_fill_id: "F-1".to_string(),
                currency: "USD".to_string(),
                initial_risk: Some("5".to_string()),
            },
        )
        .expect_err("cross-account trade risk must return TRADE_NOT_FOUND");
        assert_eq!(cross_err.api_version, IPC_API_VERSION);
        assert_eq!(cross_err.code, "TRADE_NOT_FOUND");
    }

    #[test]
    fn v1_ipc_deletes_invalidated_risk_by_stable_anchor_and_guards_currency_conflict() {
        let temp = temp_state();
        let state = &temp.state;

        ipc::handle_v1_create_account(
            state,
            CreateAccountInput {
                account_id: "ACC-A".to_string(),
                display_name: "Account A".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            },
        )
        .expect("create ACC-A");
        ipc::handle_v1_create_instrument(
            state,
            CreateInstrumentInput {
                symbol: "SYN-Y".to_string(),
                root_symbol: Some("SYN-Y".to_string()),
                name: "Synthetic Y".to_string(),
                asset_class: AssetClass::Future,
                currency: "USD".to_string(),
                multiplier: "1".to_string(),
                tick_size: Some("0.01".to_string()),
            },
        )
        .expect("create SYN-Y");

        ipc::handle_v1_record_fills(
            state,
            vec![
                NewFillInput {
                    fill_id: "M-3".to_string(),
                    order_id: None,
                    sequence: Some(1),
                    timestamp_utc: "2026-01-05T00:00:03Z".to_string(),
                    account_id: "ACC-A".to_string(),
                    contract: "SYN-Y".to_string(),
                    side: Side::Buy,
                    quantity: "2".to_string(),
                    price: "100".to_string(),
                    commission: Some("0".to_string()),
                    fee: Some("0".to_string()),
                },
                NewFillInput {
                    fill_id: "M-4".to_string(),
                    order_id: None,
                    sequence: Some(2),
                    timestamp_utc: "2026-01-05T00:00:04Z".to_string(),
                    account_id: "ACC-A".to_string(),
                    contract: "SYN-Y".to_string(),
                    side: Side::Sell,
                    quantity: "2".to_string(),
                    price: "105".to_string(),
                    commission: Some("0".to_string()),
                    fee: Some("0".to_string()),
                },
            ],
        )
        .expect("record M-3..M-4");

        ipc::handle_v1_set_trade_risk(
            state,
            TradeRiskInput {
                account_id: "ACC-A".to_string(),
                contract: "SYN-Y".to_string(),
                opening_fill_id: "M-3".to_string(),
                currency: "USD".to_string(),
                initial_risk: Some("4".to_string()),
            },
        )
        .expect("set risk on Buy 2 opening fill M-3");

        // Changing SYN-Y currency to EUR while USD risk exists returns structured conflict error.
        let currency_err = ipc::handle_v1_update_instrument(
            state,
            UpdateInstrumentInput {
                symbol: "SYN-Y".to_string(),
                root_symbol: "SYN-Y".to_string(),
                name: "Synthetic Y".to_string(),
                asset_class: AssetClass::Future,
                currency: "EUR".to_string(),
                multiplier: "1".to_string(),
                tick_size: Some("0.01".to_string()),
            },
        )
        .expect_err("conflicting currency update must fail");
        assert_eq!(currency_err.api_version, IPC_API_VERSION);
        assert_eq!(currency_err.code, "INSTRUMENT_CURRENCY_CONFLICT");

        // Insert earlier Sell 1 so M-3 turns into a reversal and its risk becomes invalidated (tradeId: null).
        ipc::handle_v1_record_fill(
            state,
            NewFillInput {
                fill_id: "M-0".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T00:00:01Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-Y".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "102".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
        )
        .expect("insert earlier Sell 1");

        ipc::handle_v1_recalculate_trades(state, None).expect("recalculate after reversal");

        let risks = ipc::handle_v1_list_trade_risks(state, Some("ACC-A".to_string()))
            .expect("list invalidated risks");
        assert_eq!(risks.data.len(), 1);
        assert_eq!(risks.data[0].trade_id, None);
        assert_eq!(risks.data[0].opening_fill_id, "M-3");

        // Delete the invalidated risk through v1 IPC using its stable opening-fill anchor.
        let deleted = ipc::handle_v1_delete_trade_risk(
            state,
            TradeRiskAnchor {
                account_id: risks.data[0].account_id.clone(),
                contract: risks.data[0].contract.clone(),
                opening_fill_id: risks.data[0].opening_fill_id.clone(),
            },
        )
        .expect("delete invalidated risk via v1 IPC");
        assert!(deleted.data.deleted);

        let remaining = ipc::handle_v1_list_trade_risks(state, Some("ACC-A".to_string()))
            .expect("list remaining risks");
        assert!(remaining.data.is_empty());
    }
}
