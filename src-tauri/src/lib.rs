pub mod ipc;

use std::path::{Path, PathBuf};

use filljournal_calc::{
    engine_status, summarize_fill, CalculationOutput, FillInput, FillSummary, Position, Trade,
    TradeReport,
};
use filljournal_import::{CsvInspectResult, ImportPreviewResult};
use filljournal_storage::{
    AccountRecord, BackupInspection, BackupRecord, CreateAccountInput, CreateInstrumentInput,
    CreateTagInput, CsvExportQuery, CsvExportResult, DemoModeStatus, DemoModeTransitionResult,
    ImportBatchRecord, ImportCommitResult, InstrumentRecord, JournalInfo, NewFillInput,
    RemoveDemoDataResult, RenameTagInput, RestoreBackupResult, SaveImportMappingInput,
    SetTradeNoteInput, StoredFill, StoredImportMapping, StoredTradeRisk, TagRecord,
    TradeAnnotations, TradeIdentity, TradeLogPage, TradeLogQuery, TradeNoteRecord,
    TradeReportQuery, TradeRiskAnchor, TradeRiskInput, TradeTagMutationInput,
    UndoImportBatchResult, UpdateAccountInput, UpdateInstrumentInput, CURRENT_SCHEMA_VERSION,
};
use serde::{Deserialize, Serialize};
use tauri::{Manager, State};

pub use ipc::{
    BackupDownloadPayload, BackupSource, CreateBackupRequest, CsvImportConfirmRequest,
    CsvImportPreviewRequest, CsvInspectRequest, CsvPreviewMapping, CsvPreviewSource, DeleteResult,
    EnterDemoModeRequest, InspectBackupRequest, IpcError, IpcResponse, JournalState,
    RestoreBackupRequest, DEMO_WORKSPACE_ID, INITIAL_WORKSPACE_EPOCH, IPC_API_VERSION,
    USER_WORKSPACE_ID,
};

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
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<AccountRecord>, IpcError> {
    ipc::handle_v1_create_account(&state, input, expected_workspace_epoch)
}

#[tauri::command]
fn v1_update_account(
    state: State<'_, JournalState>,
    input: UpdateAccountInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<AccountRecord>, IpcError> {
    ipc::handle_v1_update_account(&state, input, expected_workspace_epoch)
}

#[tauri::command]
fn v1_set_account_archived(
    state: State<'_, JournalState>,
    account_id: String,
    archived: bool,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<AccountRecord>, IpcError> {
    ipc::handle_v1_set_account_archived(&state, account_id, archived, expected_workspace_epoch)
}

#[tauri::command]
fn v1_delete_account(
    state: State<'_, JournalState>,
    account_id: String,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    ipc::handle_v1_delete_account(&state, account_id, expected_workspace_epoch)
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
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<InstrumentRecord>, IpcError> {
    ipc::handle_v1_create_instrument(&state, input, expected_workspace_epoch)
}

#[tauri::command]
fn v1_update_instrument(
    state: State<'_, JournalState>,
    input: UpdateInstrumentInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<InstrumentRecord>, IpcError> {
    ipc::handle_v1_update_instrument(&state, input, expected_workspace_epoch)
}

#[tauri::command]
fn v1_delete_instrument(
    state: State<'_, JournalState>,
    symbol: String,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    ipc::handle_v1_delete_instrument(&state, symbol, expected_workspace_epoch)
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
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<StoredFill>, IpcError> {
    ipc::handle_v1_record_fill(&state, input, expected_workspace_epoch)
}

#[tauri::command]
fn v1_record_fills(
    state: State<'_, JournalState>,
    inputs: Vec<NewFillInput>,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<Vec<StoredFill>>, IpcError> {
    ipc::handle_v1_record_fills(&state, inputs, expected_workspace_epoch)
}

#[tauri::command]
fn v1_delete_fill(
    state: State<'_, JournalState>,
    fill_row_id: i64,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    ipc::handle_v1_delete_fill(&state, fill_row_id, expected_workspace_epoch)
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
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<StoredTradeRisk>, IpcError> {
    ipc::handle_v1_set_trade_risk(&state, input, expected_workspace_epoch)
}

#[tauri::command]
fn v1_delete_trade_risk(
    state: State<'_, JournalState>,
    expected_identity: TradeIdentity,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    ipc::handle_v1_delete_trade_risk(&state, expected_identity, expected_workspace_epoch)
}

#[tauri::command]
fn v1_delete_invalidated_trade_risk(
    state: State<'_, JournalState>,
    expected_identity: TradeIdentity,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    ipc::handle_v1_delete_invalidated_trade_risk(
        &state,
        expected_identity,
        expected_workspace_epoch,
    )
}

#[tauri::command]
fn v1_recalculate_trades(
    state: State<'_, JournalState>,
    account_id: Option<String>,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<CalculationOutput>, IpcError> {
    ipc::handle_v1_recalculate_trades(&state, account_id, expected_workspace_epoch)
}

#[tauri::command]
fn v1_list_trades(
    state: State<'_, JournalState>,
    account_id: Option<String>,
) -> Result<IpcResponse<Vec<Trade>>, IpcError> {
    ipc::handle_v1_list_trades(&state, account_id)
}

#[tauri::command]
fn v1_query_trades(
    state: State<'_, JournalState>,
    query: Option<TradeLogQuery>,
) -> Result<IpcResponse<TradeLogPage>, IpcError> {
    ipc::handle_v1_query_trades(&state, query)
}

#[tauri::command]
fn v1_query_report(
    state: State<'_, JournalState>,
    query: Option<TradeReportQuery>,
) -> Result<IpcResponse<TradeReport>, IpcError> {
    ipc::handle_v1_query_report(&state, query)
}

#[tauri::command]
fn v1_get_trade(
    state: State<'_, JournalState>,
    trade_id: String,
) -> Result<IpcResponse<Trade>, IpcError> {
    ipc::handle_v1_get_trade(&state, trade_id)
}

#[tauri::command]
fn v1_get_trade_by_anchor(
    state: State<'_, JournalState>,
    anchor: TradeRiskAnchor,
) -> Result<IpcResponse<Trade>, IpcError> {
    ipc::handle_v1_get_trade_by_anchor(&state, anchor)
}

#[tauri::command]
fn v1_get_trade_by_identity(
    state: State<'_, JournalState>,
    expected_identity: TradeIdentity,
) -> Result<IpcResponse<Trade>, IpcError> {
    ipc::handle_v1_get_trade_by_identity(&state, expected_identity)
}

#[tauri::command]
fn v1_list_positions(
    state: State<'_, JournalState>,
    account_id: Option<String>,
) -> Result<IpcResponse<Vec<Position>>, IpcError> {
    ipc::handle_v1_list_positions(&state, account_id)
}

#[tauri::command]
fn v1_list_import_mappings(
    state: State<'_, JournalState>,
) -> Result<IpcResponse<Vec<StoredImportMapping>>, IpcError> {
    ipc::handle_v1_list_import_mappings(&state)
}

#[tauri::command]
fn v1_save_import_mapping(
    state: State<'_, JournalState>,
    input: SaveImportMappingInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<StoredImportMapping>, IpcError> {
    ipc::handle_v1_save_import_mapping(&state, input, expected_workspace_epoch)
}

#[tauri::command]
fn v1_delete_import_mapping(
    state: State<'_, JournalState>,
    mapping_id: String,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    ipc::handle_v1_delete_import_mapping(&state, mapping_id, expected_workspace_epoch)
}

#[tauri::command]
fn v1_inspect_csv_source(
    state: State<'_, JournalState>,
    request: CsvInspectRequest,
) -> Result<IpcResponse<CsvInspectResult>, IpcError> {
    ipc::handle_v1_inspect_csv_source(&state, request)
}

#[tauri::command]
fn v1_preview_csv_import(
    state: State<'_, JournalState>,
    request: CsvImportPreviewRequest,
) -> Result<IpcResponse<ImportPreviewResult>, IpcError> {
    ipc::handle_v1_preview_csv_import(&state, request)
}

#[tauri::command]
fn v1_confirm_csv_import(
    state: State<'_, JournalState>,
    request: CsvImportConfirmRequest,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<ImportCommitResult>, IpcError> {
    ipc::handle_v1_confirm_csv_import(&state, request, expected_workspace_epoch)
}

#[tauri::command]
fn v1_list_import_batches(
    state: State<'_, JournalState>,
    include_undone: Option<bool>,
) -> Result<IpcResponse<Vec<ImportBatchRecord>>, IpcError> {
    ipc::handle_v1_list_import_batches(&state, include_undone)
}

#[tauri::command]
fn v1_undo_import_batch(
    state: State<'_, JournalState>,
    batch_id: String,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<UndoImportBatchResult>, IpcError> {
    ipc::handle_v1_undo_import_batch(&state, batch_id, expected_workspace_epoch)
}

#[tauri::command]
fn v1_list_tags(state: State<'_, JournalState>) -> Result<IpcResponse<Vec<TagRecord>>, IpcError> {
    ipc::handle_v1_list_tags(&state)
}

#[tauri::command]
fn v1_create_tag(
    state: State<'_, JournalState>,
    input: CreateTagInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<TagRecord>, IpcError> {
    ipc::handle_v1_create_tag(&state, input, expected_workspace_epoch)
}

#[tauri::command]
fn v1_rename_tag(
    state: State<'_, JournalState>,
    input: RenameTagInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<TagRecord>, IpcError> {
    ipc::handle_v1_rename_tag(&state, input, expected_workspace_epoch)
}

#[tauri::command]
fn v1_delete_tag(
    state: State<'_, JournalState>,
    tag_id: i64,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    ipc::handle_v1_delete_tag(&state, tag_id, expected_workspace_epoch)
}

#[tauri::command]
fn v1_get_trade_annotations(
    state: State<'_, JournalState>,
    expected_identity: TradeIdentity,
) -> Result<IpcResponse<TradeAnnotations>, IpcError> {
    ipc::handle_v1_get_trade_annotations(&state, expected_identity)
}

#[tauri::command]
fn v1_attach_trade_tag(
    state: State<'_, JournalState>,
    input: TradeTagMutationInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<TradeAnnotations>, IpcError> {
    ipc::handle_v1_attach_trade_tag(&state, input, expected_workspace_epoch)
}

#[tauri::command]
fn v1_detach_trade_tag(
    state: State<'_, JournalState>,
    input: TradeTagMutationInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<TradeAnnotations>, IpcError> {
    ipc::handle_v1_detach_trade_tag(&state, input, expected_workspace_epoch)
}

#[tauri::command]
fn v1_set_trade_note(
    state: State<'_, JournalState>,
    input: SetTradeNoteInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<TradeNoteRecord>, IpcError> {
    ipc::handle_v1_set_trade_note(&state, input, expected_workspace_epoch)
}

#[tauri::command]
fn v1_delete_trade_note(
    state: State<'_, JournalState>,
    expected_identity: TradeIdentity,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    ipc::handle_v1_delete_trade_note(&state, expected_identity, expected_workspace_epoch)
}

#[tauri::command]
fn v1_list_backups(
    state: State<'_, JournalState>,
) -> Result<IpcResponse<Vec<BackupRecord>>, IpcError> {
    ipc::handle_v1_list_backups(&state)
}

#[tauri::command]
fn v1_create_backup(
    state: State<'_, JournalState>,
    request: Option<CreateBackupRequest>,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<BackupDownloadPayload>, IpcError> {
    ipc::handle_v1_create_backup(&state, request, expected_workspace_epoch)
}

#[tauri::command]
fn v1_download_backup(
    state: State<'_, JournalState>,
    backup_id: String,
) -> Result<IpcResponse<BackupDownloadPayload>, IpcError> {
    ipc::handle_v1_download_backup(&state, backup_id)
}

#[tauri::command]
fn v1_inspect_backup(
    state: State<'_, JournalState>,
    request: InspectBackupRequest,
) -> Result<IpcResponse<BackupInspection>, IpcError> {
    ipc::handle_v1_inspect_backup(&state, request)
}

#[tauri::command]
fn v1_restore_backup(
    state: State<'_, JournalState>,
    request: RestoreBackupRequest,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<RestoreBackupResult>, IpcError> {
    ipc::handle_v1_restore_backup(&state, request, expected_workspace_epoch)
}

#[tauri::command]
fn v1_export_csv(
    state: State<'_, JournalState>,
    query: Option<CsvExportQuery>,
) -> Result<IpcResponse<CsvExportResult>, IpcError> {
    ipc::handle_v1_export_csv(&state, query)
}

#[tauri::command]
fn v1_get_demo_status(
    state: State<'_, JournalState>,
) -> Result<IpcResponse<DemoModeStatus>, IpcError> {
    ipc::handle_v1_get_demo_status(&state)
}

#[tauri::command]
fn v1_enter_demo_mode(
    state: State<'_, JournalState>,
    request: Option<EnterDemoModeRequest>,
) -> Result<IpcResponse<DemoModeTransitionResult>, IpcError> {
    ipc::handle_v1_enter_demo_mode(&state, request)
}

#[tauri::command]
fn v1_exit_demo_mode(
    state: State<'_, JournalState>,
) -> Result<IpcResponse<DemoModeTransitionResult>, IpcError> {
    ipc::handle_v1_exit_demo_mode(&state)
}

#[tauri::command]
fn v1_reset_demo_mode(
    state: State<'_, JournalState>,
    request: Option<EnterDemoModeRequest>,
) -> Result<IpcResponse<DemoModeTransitionResult>, IpcError> {
    ipc::handle_v1_reset_demo_mode(&state, request)
}

#[tauri::command]
fn v1_remove_demo_data(
    state: State<'_, JournalState>,
) -> Result<IpcResponse<RemoveDemoDataResult>, IpcError> {
    ipc::handle_v1_remove_demo_data(&state)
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
            v1_delete_invalidated_trade_risk,
            v1_recalculate_trades,
            v1_list_trades,
            v1_query_trades,
            v1_query_report,
            v1_get_trade,
            v1_get_trade_by_anchor,
            v1_get_trade_by_identity,
            v1_list_positions,
            v1_list_import_mappings,
            v1_save_import_mapping,
            v1_delete_import_mapping,
            v1_inspect_csv_source,
            v1_preview_csv_import,
            v1_confirm_csv_import,
            v1_list_import_batches,
            v1_undo_import_batch,
            v1_list_tags,
            v1_create_tag,
            v1_rename_tag,
            v1_delete_tag,
            v1_get_trade_annotations,
            v1_attach_trade_tag,
            v1_detach_trade_tag,
            v1_set_trade_note,
            v1_delete_trade_note,
            v1_list_backups,
            v1_create_backup,
            v1_download_backup,
            v1_inspect_backup,
            v1_restore_backup,
            v1_export_csv,
            v1_get_demo_status,
            v1_enter_demo_mode,
            v1_exit_demo_mode,
            v1_reset_demo_mode,
            v1_remove_demo_data,
        ])
        .run(tauri::generate_context!())
        .expect("error while running FillJournal desktop application");
}

#[cfg(test)]
mod tests {
    use super::*;
    use filljournal_calc::{LegRole, MonetaryAmount, PositionSide, RMultiple, Side};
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
            INITIAL_WORKSPACE_EPOCH,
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
            INITIAL_WORKSPACE_EPOCH,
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
            INITIAL_WORKSPACE_EPOCH,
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
            INITIAL_WORKSPACE_EPOCH,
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
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("record synthetic fills");

        let recalc = ipc::handle_v1_recalculate_trades(state, None, INITIAL_WORKSPACE_EPOCH)
            .expect("recalculate all");
        assert_eq!(recalc.api_version, IPC_API_VERSION);
        assert_eq!(recalc.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(recalc.data.trades.len(), 2);
        assert_eq!(recalc.data.positions.len(), 1);

        let demo_a_trade = recalc
            .data
            .trades
            .iter()
            .find(|t| t.account_id == "DEMO-A")
            .expect("DEMO-A trade");

        ipc::handle_v1_set_trade_risk(
            state,
            TradeRiskInput {
                expected_identity: TradeIdentity::from_trade(demo_a_trade)
                    .expect("DEMO-A trade identity"),
                initial_risk: Some("18.5".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("set trade risk");

        let recalc_a = ipc::handle_v1_recalculate_trades(
            state,
            Some("DEMO-A".to_string()),
            INITIAL_WORKSPACE_EPOCH,
        )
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
        ipc::handle_v1_set_account_archived(
            state,
            "DEMO-B".to_string(),
            true,
            INITIAL_WORKSPACE_EPOCH,
        )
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

        // Write a temporary future-version database using the storage crate's migration hook.
        {
            let future_version = CURRENT_SCHEMA_VERSION + 1;
            let future = filljournal_storage::Migration {
                version: future_version,
                name: "future_schema_next",
                sql: "CREATE TABLE future_table (id INTEGER PRIMARY KEY NOT NULL) STRICT;",
            };
            let mut migrations = filljournal_storage::BUILTIN_MIGRATIONS.to_vec();
            migrations.push(future);
            let _store =
                filljournal_storage::JournalStore::open_with_migrations(&db_path, &migrations)
                    .expect("create temporary future database");
        }

        let before = std::fs::read(&db_path).expect("read future bytes");
        let err = JournalState::open(&db_path)
            .err()
            .expect("current state must reject future db");
        let ipc_err = IpcError::from(err);
        assert_eq!(ipc_err.api_version, IPC_API_VERSION);
        assert_eq!(ipc_err.code, "UNSUPPORTED_NEWER_SCHEMA_VERSION");
        assert_eq!(
            std::fs::read(&db_path).expect("read future bytes after"),
            before
        );
    }

    #[test]
    fn v1_ipc_manages_declarative_mappings_and_runs_readonly_csv_preview() {
        let temp = temp_state();
        let state = &temp.state;

        ipc::handle_v1_create_account(
            state,
            CreateAccountInput {
                account_id: "DEMO-A".to_string(),
                display_name: "Demo Primary".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create DEMO-A");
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
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create DEMO-B");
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
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create SYN-IDX");

        // Record one existing fill on DEMO-A to verify per-account duplicate detection.
        ipc::handle_v1_record_fill(
            state,
            NewFillInput {
                fill_id: "EXEC-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "4200".to_string(),
                commission: Some("0.65".to_string()),
                fee: Some("0.28".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("record existing fill");

        let builtin_list = ipc::handle_v1_list_import_mappings(state).expect("list mappings");
        assert_eq!(builtin_list.api_version, IPC_API_VERSION);
        assert_eq!(builtin_list.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(builtin_list.data.len(), 3);
        assert!(builtin_list.data.iter().all(|m| m.is_built_in));

        // Save a custom declarative JSON mapping.
        let mut custom_profile =
            filljournal_import::get_builtin_csv_mapping("generic-executions-iso")
                .expect("iso preset");
        custom_profile.mapping_id = "custom-synthetic-exec".to_string();
        custom_profile.name = "Custom Synthetic Executions".to_string();
        let custom_json = custom_profile.to_json_pretty().expect("serialize");

        let saved = ipc::handle_v1_save_import_mapping(
            state,
            SaveImportMappingInput {
                mapping_json: custom_json,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("save custom mapping");
        assert!(!saved.data.is_built_in);
        assert_eq!(saved.data.mapping_id, "custom-synthetic-exec");
        assert_eq!(
            ipc::handle_v1_list_import_mappings(state)
                .expect("list after save")
                .data
                .len(),
            4
        );

        let before_info = ipc::handle_v1_get_journal_info(state)
            .expect("info before preview")
            .data;

        let synthetic_csv = concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
            "EXEC-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,1,4200,0.65,0.28\n",
            "EXEC-1,2026-01-05T14:30:00Z,DEMO-B,SYN-IDX,buy,1,4200,0.65,0.28\n",
            "EXEC-2,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,sell,1,4204,0.65,0.28\n",
            "EXEC-BAD,2026-01-05T14:36:00Z,DEMO-A,SYN-IDX,buy,-2,4205,0.65,0.28\n",
        );

        let preview = ipc::handle_v1_preview_csv_import(
            state,
            CsvImportPreviewRequest {
                source: CsvPreviewSource::InlineText {
                    label: "synthetic.csv".to_string(),
                    content: synthetic_csv.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "custom-synthetic-exec".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions::default(),
            },
        )
        .expect("preview synthetic csv");

        assert_eq!(preview.data.summary.total_data_rows, 4);
        assert_eq!(preview.data.summary.duplicate_in_database_executions, 1);
        assert_eq!(preview.data.summary.new_executions, 2);
        assert_eq!(preview.data.summary.invalid_rows, 1);
        assert_eq!(preview.data.rows[3].line_number, 5);
        assert_eq!(
            preview.data.rows[3].status,
            filljournal_import::PreviewRowStatus::Invalid
        );

        // Preview MUST NOT write to the database.
        let after_info = ipc::handle_v1_get_journal_info(state)
            .expect("info after preview")
            .data;
        assert_eq!(after_info, before_info);

        // Oversized input returns structured FILE_TOO_LARGE IPC error.
        let too_large = ipc::handle_v1_preview_csv_import(
            state,
            CsvImportPreviewRequest {
                source: CsvPreviewSource::InlineText {
                    label: "oversized.csv".to_string(),
                    content: synthetic_csv.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "generic-executions-iso".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions {
                    max_file_bytes: Some(32),
                    ..Default::default()
                },
            },
        )
        .expect_err("oversized input must fail with FILE_TOO_LARGE");
        assert_eq!(too_large.api_version, IPC_API_VERSION);
        assert_eq!(too_large.code, "FILE_TOO_LARGE");

        // Preview via InlineText + InlineJson also stays strictly read-only.
        let inline_json = filljournal_import::get_builtin_csv_mapping("generic-executions-iso")
            .expect("iso preset")
            .to_json_pretty()
            .expect("serialize");
        let inline_preview = ipc::handle_v1_preview_csv_import(
            state,
            CsvImportPreviewRequest {
                source: CsvPreviewSource::InlineText {
                    label: "synthetic_inline.csv".to_string(),
                    content: synthetic_csv.to_string(),
                },
                mapping: CsvPreviewMapping::InlineJson {
                    mapping_json: inline_json,
                },
                options: filljournal_import::ImportPreviewOptions::default(),
            },
        )
        .expect("inlineText + inlineJson preview succeeds");
        assert_eq!(inline_preview.data.summary.new_executions, 2);
        assert_eq!(
            ipc::handle_v1_get_journal_info(state)
                .expect("info after inline preview")
                .data,
            before_info
        );

        // Deleting custom mapping succeeds; deleting built-in mapping fails.
        let deleted = ipc::handle_v1_delete_import_mapping(
            state,
            "custom-synthetic-exec".to_string(),
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("delete custom mapping");
        assert!(deleted.data.deleted);

        let builtin_del_err = ipc::handle_v1_delete_import_mapping(
            state,
            "generic-executions-iso".to_string(),
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect_err("built-in mapping must not be deletable");
        assert_eq!(builtin_del_err.code, "BUILTIN_IMPORT_MAPPING_IMMUTABLE");
    }

    #[test]
    fn v1_ipc_preview_rejects_arbitrary_file_path_source_and_never_echoes_file_contents() {
        let temp_dir = TempDir::new().expect("create temp dir");
        let private_file = temp_dir.path().join("synthetic-private.txt");
        std::fs::write(&private_file, "synthetic-secret\n").expect("write synthetic private file");

        let hostile_payload = serde_json::json!({
            "source": {
                "kind": "filePath",
                "path": private_file.to_string_lossy(),
            },
            "mapping": {
                "kind": "inlineJson",
                "mappingJson": r#"{
                    "schemaVersion": 1,
                    "mappingId": "probe",
                    "name": "Probe",
                    "rowMode": "execution",
                    "csv": { "hasHeader": false },
                    "timestamp": { "formats": ["rfc3339"], "timezone": { "mode": "requireExplicit" } },
                    "defaults": { "accountId": "DEMO-A", "contract": "SYN-IDX" },
                    "columns": {
                        "timestamp": { "index": 0 },
                        "side": { "index": 1 },
                        "quantity": { "index": 2 },
                        "price": { "index": 3 }
                    }
                }"#,
            },
            "options": {}
        });

        let err = serde_json::from_value::<CsvImportPreviewRequest>(hostile_payload)
            .expect_err("renderer IPC must reject arbitrary filePath source");
        let err_text = err.to_string();
        assert!(
            err_text.contains("filePath") || err_text.contains("unknown variant"),
            "unexpected deserialization error: {err_text}"
        );
        assert!(
            !err_text.contains("synthetic-secret"),
            "error must never contain local file contents"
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
            INITIAL_WORKSPACE_EPOCH,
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
            INITIAL_WORKSPACE_EPOCH,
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
            INITIAL_WORKSPACE_EPOCH,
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
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect_err("unsafe sequence must return VALIDATION_ERROR");
        assert_eq!(seq_err.api_version, IPC_API_VERSION);
        assert_eq!(seq_err.code, "VALIDATION_ERROR");

        let cross_err = ipc::handle_v1_set_trade_risk(
            state,
            TradeRiskInput {
                expected_identity: TradeIdentity {
                    account_id: "ACC-B".to_string(),
                    contract: "SYN-X".to_string(),
                    opening_fill_id: "F-1".to_string(),
                    opening_side: PositionSide::Long,
                    opening_role: LegRole::Open,
                    opening_quantity: "1".to_string(),
                    currency: "USD".to_string(),
                },
                initial_risk: Some("5".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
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
            INITIAL_WORKSPACE_EPOCH,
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
            INITIAL_WORKSPACE_EPOCH,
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
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("record M-3..M-4");

        let m3_identity = TradeIdentity {
            account_id: "ACC-A".to_string(),
            contract: "SYN-Y".to_string(),
            opening_fill_id: "M-3".to_string(),
            opening_side: PositionSide::Long,
            opening_role: LegRole::Open,
            opening_quantity: "2".to_string(),
            currency: "USD".to_string(),
        };
        ipc::handle_v1_set_trade_risk(
            state,
            TradeRiskInput {
                expected_identity: m3_identity.clone(),
                initial_risk: Some("4".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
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
            INITIAL_WORKSPACE_EPOCH,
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
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("insert earlier Sell 1");

        ipc::handle_v1_recalculate_trades(state, None, INITIAL_WORKSPACE_EPOCH)
            .expect("recalculate after reversal");

        let risks = ipc::handle_v1_list_trade_risks(state, Some("ACC-A".to_string()))
            .expect("list invalidated risks");
        assert_eq!(risks.data.len(), 1);
        assert_eq!(risks.data[0].trade_id, None);
        assert_eq!(risks.data[0].opening_fill_id, "M-3");

        // Active clear rejects because M-3's live trade identity changed to ReversalOpen qty 1.
        let active_del_err =
            ipc::handle_v1_delete_trade_risk(state, m3_identity, INITIAL_WORKSPACE_EPOCH)
                .expect_err("active delete must reject changed trade identity");
        assert_eq!(active_del_err.api_version, IPC_API_VERSION);
        assert_eq!(active_del_err.code, "TRADE_IDENTITY_MISMATCH");

        // Delete the invalidated risk through v1 IPC using its stored canonical TradeIdentity.
        let deleted = ipc::handle_v1_delete_invalidated_trade_risk(
            state,
            risks.data[0].trade_identity.clone(),
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("delete invalidated risk via v1 IPC");
        assert!(deleted.data.deleted);

        let remaining = ipc::handle_v1_list_trade_risks(state, Some("ACC-A".to_string()))
            .expect("list remaining risks");
        assert!(remaining.data.is_empty());
    }

    fn encode_test_base64(input: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
        for chunk in input.chunks(3) {
            let b0 = chunk[0];
            let b1 = *chunk.get(1).unwrap_or(&0);
            let b2 = *chunk.get(2).unwrap_or(&0);
            out.push(TABLE[(b0 >> 2) as usize] as char);
            out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
            if chunk.len() > 1 {
                out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
            } else {
                out.push('=');
            }
            if chunk.len() > 2 {
                out.push(TABLE[(b2 & 0x3f) as usize] as char);
            } else {
                out.push('=');
            }
        }
        out
    }

    #[test]
    fn v1_ipc_preview_inline_bytes_reports_invalid_utf8_line_numbers_without_replacement_or_writes()
    {
        let dir = TempDir::new().expect("create temp dir");
        let db_path = dir.path().join("filljournal.sqlite3");
        let state = JournalState::open(&db_path).expect("open temp journal state");
        let info_before = ipc::handle_v1_get_journal_info(&state).expect("info before");

        let mut raw_csv = Vec::new();
        raw_csv.extend_from_slice(b"fill_id,timestamp,account_id,contract,side,quantity,price\n");
        raw_csv.extend_from_slice(&[0x41, 0xFF]);
        raw_csv.extend_from_slice(b",2026-01-05T12:00:00Z,DEMO-A,SYN-IDX,buy,1,100\n");
        raw_csv.extend_from_slice(&[0x41, 0xFE]);
        raw_csv.extend_from_slice(b",2026-01-05T12:00:00Z,DEMO-A,SYN-IDX,buy,1,100\n");

        let res = ipc::handle_v1_preview_csv_import(
            &state,
            CsvImportPreviewRequest {
                source: CsvPreviewSource::InlineBytes {
                    label: "invalid_utf8.csv".to_string(),
                    bytes_base64: encode_test_base64(&raw_csv),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "generic-executions-iso".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions::default(),
            },
        )
        .expect("inlineBytes preview should return invalid row report");

        assert!(!res.data.ready_to_import);
        assert_eq!(res.data.summary.invalid_rows, 2);
        assert_eq!(res.data.summary.new_executions, 0);
        assert_eq!(res.data.summary.duplicate_in_file_executions, 0);
        assert_eq!(res.data.rows[0].line_number, 2);
        assert!(res.data.rows[0].issues[0].message.contains("invalid UTF-8"));
        assert_eq!(res.data.rows[1].line_number, 3);
        assert!(res.data.rows[1].issues[0].message.contains("invalid UTF-8"));

        // Oversized inlineBytes payload is rejected before allocating full decoded output.
        let too_large = ipc::handle_v1_preview_csv_import(
            &state,
            CsvImportPreviewRequest {
                source: CsvPreviewSource::InlineBytes {
                    label: "oversized.csv".to_string(),
                    bytes_base64: encode_test_base64(&raw_csv),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "generic-executions-iso".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions {
                    max_file_bytes: Some(16),
                    ..Default::default()
                },
            },
        )
        .expect_err("oversized inlineBytes must fail with FILE_TOO_LARGE");
        assert_eq!(too_large.code, "FILE_TOO_LARGE");

        // Malformed base64 returns structured INVALID_BASE64.
        let bad_b64 = ipc::handle_v1_preview_csv_import(
            &state,
            CsvImportPreviewRequest {
                source: CsvPreviewSource::InlineBytes {
                    label: "bad_b64.csv".to_string(),
                    bytes_base64: "!!!".to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "generic-executions-iso".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions::default(),
            },
        )
        .expect_err("invalid base64 must fail cleanly");
        assert_eq!(bad_b64.code, "INVALID_BASE64");

        // Preview wrote nothing to SQLite.
        let info_after = ipc::handle_v1_get_journal_info(&state).expect("info after");
        assert_eq!(info_after.data, info_before.data);
    }

    #[test]
    fn v1_ipc_confirms_csv_import_handles_reimport_detects_db_change_and_undoes_batch() {
        let temp = temp_state();
        let state = &temp.state;

        ipc::handle_v1_create_account(
            state,
            CreateAccountInput {
                account_id: "DEMO-A".to_string(),
                display_name: "Demo Primary".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create DEMO-A");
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
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create DEMO-B");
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
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create SYN-IDX");

        let csv_text = concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
            "IPC-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,2,4200,1.00,0.50\n",
            "IPC-2,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,sell,2,4204,1.00,0.50\n",
            "IPC-1,2026-01-05T14:30:00Z,DEMO-B,SYN-IDX,buy,1,4200,0.50,\n",
        );

        let preview1 = ipc::handle_v1_preview_csv_import(
            state,
            CsvImportPreviewRequest {
                source: CsvPreviewSource::InlineText {
                    label: "ipc_batch.csv".to_string(),
                    content: csv_text.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "generic-executions-iso".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions::default(),
            },
        )
        .expect("preview 1");
        assert!(preview1.data.ready_to_import);
        let expect1 =
            filljournal_storage::ImportConfirmationExpectation::from_preview(&preview1.data)
                .expect("expect 1");

        // Confirm import #1 atomically.
        let commit1 = ipc::handle_v1_confirm_csv_import(
            state,
            CsvImportConfirmRequest {
                source: CsvPreviewSource::InlineText {
                    label: "ipc_batch.csv".to_string(),
                    content: csv_text.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "generic-executions-iso".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions::default(),
                expectation: expect1.clone(),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("confirm 1");
        assert_eq!(commit1.api_version, IPC_API_VERSION);
        assert_eq!(commit1.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(
            commit1.data.status,
            filljournal_storage::ImportCommitStatus::Committed
        );
        assert_eq!(commit1.data.imported_executions, 3);
        let batch_id = commit1.data.batch.as_ref().expect("batch").batch_id.clone();

        // Stale fingerprint replay fails with DATABASE_STATE_CHANGED.
        let stale_err = ipc::handle_v1_confirm_csv_import(
            state,
            CsvImportConfirmRequest {
                source: CsvPreviewSource::InlineText {
                    label: "ipc_batch.csv".to_string(),
                    content: csv_text.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "generic-executions-iso".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions::default(),
                expectation: expect1,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect_err("stale confirm must fail");
        assert_eq!(stale_err.code, "DATABASE_STATE_CHANGED");

        // Re-preview & re-confirm same file -> NoNewExecutions, zero added fills.
        let preview2 = ipc::handle_v1_preview_csv_import(
            state,
            CsvImportPreviewRequest {
                source: CsvPreviewSource::InlineText {
                    label: "ipc_batch.csv".to_string(),
                    content: csv_text.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "generic-executions-iso".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions::default(),
            },
        )
        .expect("preview 2");
        assert_eq!(preview2.data.summary.new_executions, 0);
        assert_eq!(preview2.data.summary.duplicate_in_database_executions, 3);
        let expect2 =
            filljournal_storage::ImportConfirmationExpectation::from_preview(&preview2.data)
                .expect("expect 2");
        let commit2 = ipc::handle_v1_confirm_csv_import(
            state,
            CsvImportConfirmRequest {
                source: CsvPreviewSource::InlineText {
                    label: "ipc_batch.csv".to_string(),
                    content: csv_text.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "generic-executions-iso".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions::default(),
                expectation: expect2,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("confirm 2");
        assert_eq!(
            commit2.data.status,
            filljournal_storage::ImportCommitStatus::NoNewExecutions
        );
        assert_eq!(commit2.data.imported_executions, 0);
        assert_eq!(
            ipc::handle_v1_list_fills(state, None, None)
                .expect("fills")
                .data
                .len(),
            3
        );

        // List batches & undo batch via IPC.
        let batches = ipc::handle_v1_list_import_batches(state, Some(false)).expect("list batches");
        assert_eq!(batches.data.len(), 1);
        assert_eq!(batches.data[0].batch_id, batch_id);

        let undone =
            ipc::handle_v1_undo_import_batch(state, batch_id.clone(), INITIAL_WORKSPACE_EPOCH)
                .expect("undo");
        assert_eq!(undone.data.removed_executions, 3);
        assert_eq!(
            undone.data.batch.status,
            filljournal_storage::ImportBatchStatus::Undone
        );
        assert!(ipc::handle_v1_list_fills(state, None, None)
            .expect("fills after undo")
            .data
            .is_empty());
        assert!(ipc::handle_v1_list_trades(state, None)
            .expect("trades after undo")
            .data
            .is_empty());
        assert!(ipc::handle_v1_list_import_batches(state, Some(false))
            .expect("committed batches after undo")
            .data
            .is_empty());
        assert_eq!(
            ipc::handle_v1_list_import_batches(state, Some(true))
                .expect("all batches after undo")
                .data
                .len(),
            1
        );

        let double_undo =
            ipc::handle_v1_undo_import_batch(state, batch_id, INITIAL_WORKSPACE_EPOCH)
                .expect_err("double undo fails");
        assert_eq!(double_undo.code, "IMPORT_BATCH_ALREADY_UNDONE");
    }

    #[test]
    fn v1_ipc_confirm_rejects_arbitrary_file_path_source_and_never_echoes_file_contents() {
        let temp_dir = TempDir::new().expect("create temp dir");
        let private_file = temp_dir.path().join("synthetic-private-confirm.txt");
        std::fs::write(&private_file, "synthetic-confirm-secret\n")
            .expect("write synthetic private file");

        let hostile_payload = serde_json::json!({
            "source": {
                "kind": "filePath",
                "path": private_file.to_string_lossy(),
            },
            "mapping": {
                "kind": "byId",
                "mappingId": "generic-executions-iso",
            },
            "options": {},
            "expectation": {
                "expectedDatabaseStateFingerprint": "0000000000000000000000000000000000000000000000000000000000000000",
                "expectedSourceSha256": "1111111111111111111111111111111111111111111111111111111111111111",
                "expectedDecisionFingerprint": "2222222222222222222222222222222222222222222222222222222222222222"
            }
        });

        let err = serde_json::from_value::<CsvImportConfirmRequest>(hostile_payload)
            .expect_err("confirm IPC must reject arbitrary filePath source");
        let err_text = err.to_string();
        assert!(
            err_text.contains("filePath") || err_text.contains("unknown variant"),
            "unexpected deserialization error: {err_text}"
        );
        assert!(
            !err_text.contains("synthetic-confirm-secret"),
            "error must never contain local file contents"
        );
    }

    #[test]
    fn v1_ipc_confirm_rejects_omitted_source_or_decision_fingerprint_and_swapped_csv() {
        let temp = temp_state();
        let state = &temp.state;

        for (id, name) in [("DEMO-A", "Demo Primary"), ("DEMO-B", "Demo Secondary")] {
            ipc::handle_v1_create_account(
                state,
                CreateAccountInput {
                    account_id: id.to_string(),
                    display_name: name.to_string(),
                    account_kind: AccountKind::Demo,
                    base_currency: "USD".to_string(),
                    broker: None,
                    notes: None,
                },
                INITIAL_WORKSPACE_EPOCH,
            )
            .expect("create account");
        }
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
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create SYN-IDX");

        let csv_a = concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price\n",
            "IPC-A1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,1,4200\n",
            "IPC-A2,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,sell,1,4204\n",
        );
        let csv_b = concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price\n",
            "IPC-B1,2026-01-05T14:30:00Z,DEMO-B,SYN-IDX,buy,1,4210\n",
            "IPC-B2,2026-01-05T14:35:00Z,DEMO-B,SYN-IDX,sell,1,4214\n",
        );

        let preview_a = ipc::handle_v1_preview_csv_import(
            state,
            CsvImportPreviewRequest {
                source: CsvPreviewSource::InlineText {
                    label: "demo_a.csv".to_string(),
                    content: csv_a.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "generic-executions-iso".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions::default(),
            },
        )
        .expect("preview DEMO-A");
        let db_fp = preview_a
            .data
            .database_state_fingerprint
            .clone()
            .expect("db fp");

        // IPC payloads omitting expectedSourceSha256 and/or expectedDecisionFingerprint must be rejected.
        let incomplete_expectations = [
            serde_json::json!({
                "expectedDatabaseStateFingerprint": db_fp,
            }),
            serde_json::json!({
                "expectedDatabaseStateFingerprint": db_fp,
                "expectedSourceSha256": preview_a.data.source_sha256,
            }),
            serde_json::json!({
                "expectedDatabaseStateFingerprint": db_fp,
                "expectedDecisionFingerprint": preview_a.data.decision_fingerprint,
            }),
            serde_json::json!({
                "expectedDatabaseStateFingerprint": db_fp,
                "expectedSourceSha256": null,
                "expectedDecisionFingerprint": null,
            }),
        ];
        for expectation in incomplete_expectations {
            let payload = serde_json::json!({
                "source": {
                    "kind": "inlineText",
                    "label": "demo_b.csv",
                    "content": csv_b,
                },
                "mapping": {
                    "kind": "byId",
                    "mappingId": "generic-executions-iso",
                },
                "options": {},
                "expectation": expectation,
            });
            assert!(
                serde_json::from_value::<CsvImportConfirmRequest>(payload).is_err(),
                "IPC must reject confirmation payload missing source or decision fingerprint"
            );
        }

        // Confirming DEMO-B CSV using DEMO-A's full expectation must fail with IMPORT_INPUT_CHANGED.
        let expect_a =
            filljournal_storage::ImportConfirmationExpectation::from_preview(&preview_a.data)
                .expect("expect A");
        let swapped_err = ipc::handle_v1_confirm_csv_import(
            state,
            CsvImportConfirmRequest {
                source: CsvPreviewSource::InlineText {
                    label: "demo_b.csv".to_string(),
                    content: csv_b.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "generic-executions-iso".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions::default(),
                expectation: expect_a,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect_err("swapped CSV must fail confirmation");
        assert_eq!(swapped_err.code, "IMPORT_INPUT_CHANGED");
        assert!(ipc::handle_v1_list_fills(state, None, None)
            .expect("fills")
            .data
            .is_empty());
    }

    #[test]
    fn v1_ipc_queries_paginated_sorted_filtered_trade_log_and_fetches_trade_detail() {
        let temp = temp_state();
        let state = &temp.state;

        for (id, name, kind) in [
            ("DEMO-A", "Demo Primary", AccountKind::Demo),
            ("DEMO-B", "Demo Secondary", AccountKind::Paper),
        ] {
            ipc::handle_v1_create_account(
                state,
                CreateAccountInput {
                    account_id: id.to_string(),
                    display_name: name.to_string(),
                    account_kind: kind,
                    base_currency: "USD".to_string(),
                    broker: Some("Synthetic Broker".to_string()),
                    notes: None,
                },
                INITIAL_WORKSPACE_EPOCH,
            )
            .expect("create account");
        }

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
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create SYN-IDX");
        ipc::handle_v1_create_instrument(
            state,
            CreateInstrumentInput {
                symbol: "SYN-MET".to_string(),
                root_symbol: Some("SYN-MET".to_string()),
                name: "Synthetic Metals".to_string(),
                asset_class: AssetClass::Commodity,
                currency: "USD".to_string(),
                multiplier: "10".to_string(),
                tick_size: Some("0.10".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create SYN-MET");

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
                    timestamp_utc: "2026-01-06T10:00:00Z".to_string(),
                    account_id: "DEMO-B".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Sell,
                    quantity: "1".to_string(),
                    price: "4210".to_string(),
                    commission: Some("0.50".to_string()),
                    fee: None,
                },
                NewFillInput {
                    fill_id: "F-2".to_string(),
                    order_id: Some("O-B2".to_string()),
                    sequence: Some(2),
                    timestamp_utc: "2026-01-06T10:15:00Z".to_string(),
                    account_id: "DEMO-B".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Buy,
                    quantity: "1".to_string(),
                    price: "4202".to_string(),
                    commission: Some("0.50".to_string()),
                    fee: Some("0.25".to_string()),
                },
                NewFillInput {
                    fill_id: "M-1".to_string(),
                    order_id: Some("O-M1".to_string()),
                    sequence: Some(1),
                    timestamp_utc: "2026-01-07T09:00:00Z".to_string(),
                    account_id: "DEMO-A".to_string(),
                    contract: "SYN-MET".to_string(),
                    side: Side::Buy,
                    quantity: "1".to_string(),
                    price: "2450".to_string(),
                    commission: Some("0.75".to_string()),
                    fee: Some("0.35".to_string()),
                },
            ],
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("record fills");

        let recalc_q = ipc::handle_v1_recalculate_trades(state, None, INITIAL_WORKSPACE_EPOCH)
            .expect("recalculate");
        let demo_a_f1_trade = recalc_q
            .data
            .trades
            .iter()
            .find(|t| t.account_id == "DEMO-A" && t.contract == "SYN-IDX")
            .expect("DEMO-A SYN-IDX trade");

        ipc::handle_v1_set_trade_risk(
            state,
            TradeRiskInput {
                expected_identity: TradeIdentity::from_trade(demo_a_f1_trade)
                    .expect("DEMO-A SYN-IDX identity"),
                initial_risk: Some("18.5".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("set risk");
        ipc::handle_v1_recalculate_trades(
            state,
            Some("DEMO-A".to_string()),
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("recalculate DEMO-A");

        // Page 1 (size 2, default openedAt DESC) returns DEMO-A SYN-MET then DEMO-B SYN-IDX.
        let page1 = ipc::handle_v1_query_trades(
            state,
            Some(TradeLogQuery {
                page: 1,
                page_size: 2,
                ..Default::default()
            }),
        )
        .expect("query page 1");
        assert_eq!(page1.api_version, IPC_API_VERSION);
        assert_eq!(page1.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(page1.data.total_items, 3);
        assert_eq!(page1.data.total_pages, 2);
        assert!(!page1.data.has_previous_page);
        assert!(page1.data.has_next_page);
        assert_eq!(page1.data.account_ids, vec!["DEMO-A", "DEMO-B"]);
        assert_eq!(page1.data.items.len(), 2);
        assert_eq!(page1.data.items[0].account_id, "DEMO-A");
        assert_eq!(page1.data.items[0].contract, "SYN-MET");
        assert_eq!(page1.data.items[1].account_id, "DEMO-B");
        assert_eq!(page1.data.items[1].contract, "SYN-IDX");

        // Verify JSON serialization uses exact decimal strings (never numbers) and camelCase keys.
        let page_json = serde_json::to_value(&page1).expect("serialize page");
        assert_eq!(page_json["apiVersion"], IPC_API_VERSION);
        assert!(page_json["data"]["items"][1]["realizedGrossPnl"].is_string());
        assert_eq!(
            page_json["data"]["items"][1]["realizedNetPnl"]["state"],
            "unknown"
        );

        // Filter by account + instrument + date range.
        let filtered = ipc::handle_v1_query_trades(
            state,
            Some(TradeLogQuery {
                account_id: Some("DEMO-A".to_string()),
                instrument: Some("SYN-IDX".to_string()),
                date_from: Some("2026-01-05".to_string()),
                date_to: Some("2026-01-05".to_string()),
                ..Default::default()
            }),
        )
        .expect("filtered query");
        assert_eq!(filtered.data.total_items, 1);
        let trade_id = filtered.data.items[0].trade_id.clone();

        // Fetch full trade detail with execution legs and exact Rust calculations.
        let detail = ipc::handle_v1_get_trade(state, trade_id).expect("get trade detail");
        assert_eq!(detail.api_version, IPC_API_VERSION);
        assert_eq!(detail.data.account_id, "DEMO-A");
        assert_eq!(detail.data.legs.len(), 2);
        assert_eq!(
            detail.data.realized_net_pnl,
            MonetaryAmount::Known(filljournal_calc::Decimal::new(37, 0))
        );
        assert_eq!(
            detail.data.r_multiple,
            RMultiple::Calculated(filljournal_calc::Decimal::new(2, 0))
        );

        // Unknown trade ID returns structured TRADE_NOT_FOUND error.
        let missing = ipc::handle_v1_get_trade(state, "MISSING:TRADE:99".to_string())
            .expect_err("missing trade must error");
        assert_eq!(missing.api_version, IPC_API_VERSION);
        assert_eq!(missing.code, "TRADE_NOT_FOUND");
        assert!(missing.message.contains("MISSING:TRADE:99"));
    }

    #[test]
    fn v1_ipc_get_trade_by_anchor_and_atomic_instrument_risk_recalculation() {
        let temp = temp_state();
        let state = &temp.state;

        ipc::handle_v1_create_account(
            state,
            CreateAccountInput {
                account_id: "DEMO-A".to_string(),
                display_name: "Demo Primary".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create account");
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
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create instrument");

        ipc::handle_v1_record_fills(
            state,
            vec![
                NewFillInput {
                    fill_id: "F-1".to_string(),
                    order_id: None,
                    sequence: Some(1),
                    timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                    account_id: "DEMO-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Buy,
                    quantity: "1".to_string(),
                    price: "100".to_string(),
                    commission: Some("0".to_string()),
                    fee: Some("0".to_string()),
                },
                NewFillInput {
                    fill_id: "F-2".to_string(),
                    order_id: None,
                    sequence: Some(2),
                    timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                    account_id: "DEMO-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Sell,
                    quantity: "1".to_string(),
                    price: "110".to_string(),
                    commission: Some("0".to_string()),
                    fee: Some("0".to_string()),
                },
            ],
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("record fills");
        ipc::handle_v1_recalculate_trades(state, None, INITIAL_WORKSPACE_EPOCH)
            .expect("recalculate");

        let anchor = TradeRiskAnchor {
            account_id: "DEMO-A".to_string(),
            contract: "SYN-IDX".to_string(),
            opening_fill_id: "F-1".to_string(),
        };

        // Initial gross P&L is 50 at multiplier 5.
        let initial = ipc::handle_v1_get_trade_by_anchor(state, anchor.clone())
            .expect("get by anchor initial");
        assert_eq!(
            initial.data.realized_gross_pnl,
            filljournal_calc::Decimal::new(50, 0)
        );

        // Changing multiplier to 10 recalculates affected trades immediately without a separate recalculate IPC call.
        ipc::handle_v1_update_instrument(
            state,
            UpdateInstrumentInput {
                symbol: "SYN-IDX".to_string(),
                root_symbol: "SYN-IDX".to_string(),
                name: "Synthetic Index".to_string(),
                asset_class: AssetClass::Future,
                currency: "USD".to_string(),
                multiplier: "10".to_string(),
                tick_size: Some("0.25".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("update multiplier to 10");

        let updated_log = ipc::handle_v1_query_trades(state, None).expect("query trades");
        assert_eq!(
            updated_log.data.items[0].realized_gross_pnl,
            filljournal_calc::Decimal::new(100, 0)
        );
        let updated_detail = ipc::handle_v1_get_trade_by_anchor(state, anchor.clone())
            .expect("get by anchor after multiplier update");
        assert_eq!(
            updated_detail.data.realized_gross_pnl,
            filljournal_calc::Decimal::new(100, 0)
        );

        let identity = TradeIdentity {
            account_id: "DEMO-A".to_string(),
            contract: "SYN-IDX".to_string(),
            opening_fill_id: "F-1".to_string(),
            opening_side: PositionSide::Long,
            opening_role: LegRole::Open,
            opening_quantity: "1".to_string(),
            currency: "USD".to_string(),
        };

        // Setting and deleting risk immediately recalculates R in the same transaction.
        ipc::handle_v1_set_trade_risk(
            state,
            TradeRiskInput {
                expected_identity: identity.clone(),
                initial_risk: Some("25".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("set risk 25");
        let with_risk = ipc::handle_v1_get_trade_by_identity(state, identity.clone())
            .expect("get by identity after risk");
        assert_eq!(
            with_risk.data.r_multiple,
            RMultiple::Calculated(filljournal_calc::Decimal::new(4, 0))
        );

        ipc::handle_v1_delete_trade_risk(state, identity.clone(), INITIAL_WORKSPACE_EPOCH)
            .expect("delete risk");
        let cleared = ipc::handle_v1_get_trade_by_identity(state, identity)
            .expect("get by identity after clear");
        assert_eq!(cleared.data.r_multiple, RMultiple::NotCalculable);

        // Unknown anchor returns TRADE_NOT_FOUND.
        let missing = ipc::handle_v1_get_trade_by_anchor(
            state,
            TradeRiskAnchor {
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                opening_fill_id: "MISSING-FILL".to_string(),
            },
        )
        .expect_err("missing anchor must return TRADE_NOT_FOUND");
        assert_eq!(missing.code, "TRADE_NOT_FOUND");
    }

    #[test]
    fn v1_ipc_rejects_stale_trade_identity_on_reversal_change_after_batch_undo() {
        let temp = temp_state();
        let state = &temp.state;

        ipc::handle_v1_create_account(
            state,
            CreateAccountInput {
                account_id: "DEMO-A".to_string(),
                display_name: "Demo Primary".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create account");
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
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create instrument");

        let mapping = ipc::CsvPreviewMapping::ById {
            mapping_id: "generic-executions-iso".to_string(),
        };

        // Batch 1: Sell 1 @ 4200
        let b1_csv = concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
            "B1-SHORT-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,sell,1,4200,0,0\n",
        );
        let p1 = ipc::handle_v1_preview_csv_import(
            state,
            ipc::CsvImportPreviewRequest {
                source: ipc::CsvPreviewSource::InlineText {
                    label: "batch1.csv".to_string(),
                    content: b1_csv.to_string(),
                },
                mapping: mapping.clone(),
                options: Default::default(),
            },
        )
        .expect("preview batch 1");
        let exp1 = filljournal_storage::ImportConfirmationExpectation::from_preview(&p1.data)
            .expect("exp 1");
        let c1 = ipc::handle_v1_confirm_csv_import(
            state,
            ipc::CsvImportConfirmRequest {
                source: ipc::CsvPreviewSource::InlineText {
                    label: "batch1.csv".to_string(),
                    content: b1_csv.to_string(),
                },
                mapping: mapping.clone(),
                options: Default::default(),
                expectation: exp1,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("confirm batch 1");
        let batch1_id = c1.data.batch.expect("batch 1").batch_id;

        // Batch 2: Buy 2 @ 4210, Sell 2 @ 4220
        let b2_csv = concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
            "B2-BUY-2,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,buy,2,4210,0,0\n",
            "B2-SELL-2,2026-01-05T14:40:00Z,DEMO-A,SYN-IDX,sell,2,4220,0,0\n",
        );
        let p2 = ipc::handle_v1_preview_csv_import(
            state,
            ipc::CsvImportPreviewRequest {
                source: ipc::CsvPreviewSource::InlineText {
                    label: "batch2.csv".to_string(),
                    content: b2_csv.to_string(),
                },
                mapping: mapping.clone(),
                options: Default::default(),
            },
        )
        .expect("preview batch 2");
        let exp2 = filljournal_storage::ImportConfirmationExpectation::from_preview(&p2.data)
            .expect("exp 2");
        ipc::handle_v1_confirm_csv_import(
            state,
            ipc::CsvImportConfirmRequest {
                source: ipc::CsvPreviewSource::InlineText {
                    label: "batch2.csv".to_string(),
                    content: b2_csv.to_string(),
                },
                mapping,
                options: Default::default(),
                expectation: exp2,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("confirm batch 2");

        let log = ipc::handle_v1_query_trades(state, None).expect("query trades");
        let reversal_identity = log
            .data
            .items
            .iter()
            .find(|item| item.opening_fill_id == "B2-BUY-2")
            .expect("reversal-opened long trade")
            .trade_identity
            .clone();
        assert_eq!(reversal_identity.opening_role, LegRole::ReversalOpen);
        assert_eq!(reversal_identity.opening_quantity, "1");

        // Undo Batch 1: B2-BUY-2 becomes a regular 2-contract open trade.
        ipc::handle_v1_undo_import_batch(state, batch1_id, INITIAL_WORKSPACE_EPOCH)
            .expect("undo batch 1");

        // Direct IPC lookup and risk save with stale reversal identity fail with TRADE_IDENTITY_MISMATCH.
        let get_err = ipc::handle_v1_get_trade_by_identity(state, reversal_identity.clone())
            .expect_err("stale identity lookup must fail");
        assert_eq!(get_err.api_version, IPC_API_VERSION);
        assert_eq!(get_err.code, "TRADE_IDENTITY_MISMATCH");

        let save_err = ipc::handle_v1_set_trade_risk(
            state,
            TradeRiskInput {
                expected_identity: reversal_identity.clone(),
                initial_risk: Some("25".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect_err("stale identity risk save must fail");
        assert_eq!(save_err.api_version, IPC_API_VERSION);
        assert_eq!(save_err.code, "TRADE_IDENTITY_MISMATCH");

        // Verify the live trade was NOT assigned risk 25 or 4R.
        let log_after = ipc::handle_v1_query_trades(state, None).expect("query after undo");
        assert_eq!(log_after.data.items.len(), 1);
        let live_identity = log_after.data.items[0].trade_identity.clone();
        assert_eq!(live_identity.opening_role, LegRole::Open);
        assert_eq!(live_identity.opening_quantity, "2");
        assert_eq!(log_after.data.items[0].initial_risk, None);
        assert_eq!(log_after.data.items[0].r_multiple, RMultiple::NotCalculable);

        // Save risk with the live identity, then verify stale clear also fails with TRADE_IDENTITY_MISMATCH.
        ipc::handle_v1_set_trade_risk(
            state,
            TradeRiskInput {
                expected_identity: live_identity.clone(),
                initial_risk: Some("25".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("save with live identity");
        let clear_err =
            ipc::handle_v1_delete_trade_risk(state, reversal_identity, INITIAL_WORKSPACE_EPOCH)
                .expect_err("stale identity clear must fail");
        assert_eq!(clear_err.api_version, IPC_API_VERSION);
        assert_eq!(clear_err.code, "TRADE_IDENTITY_MISMATCH");

        let still_active = ipc::handle_v1_get_trade_by_identity(state, live_identity)
            .expect("live trade still has 4R");
        assert_eq!(
            still_active.data.r_multiple,
            RMultiple::Calculated(filljournal_calc::Decimal::new(4, 0))
        );
    }

    #[test]
    fn v1_ipc_undo_invalidated_risk_removed_unblocks_instrument_currency_change() {
        let temp = temp_state();
        let state = &temp.state;

        ipc::handle_v1_create_account(
            state,
            CreateAccountInput {
                account_id: "DEMO-A".to_string(),
                display_name: "Demo Primary".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create account");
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
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create instrument");

        let mapping = ipc::CsvPreviewMapping::ById {
            mapping_id: "generic-executions-iso".to_string(),
        };

        // Batch 1: Sell 1 @ 4200
        let b1_csv = concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
            "B1-SHORT-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,sell,1,4200,0,0\n",
        );
        let p1 = ipc::handle_v1_preview_csv_import(
            state,
            ipc::CsvImportPreviewRequest {
                source: ipc::CsvPreviewSource::InlineText {
                    label: "batch1.csv".to_string(),
                    content: b1_csv.to_string(),
                },
                mapping: mapping.clone(),
                options: Default::default(),
            },
        )
        .expect("preview batch 1");
        let exp1 = filljournal_storage::ImportConfirmationExpectation::from_preview(&p1.data)
            .expect("exp 1");
        let c1 = ipc::handle_v1_confirm_csv_import(
            state,
            ipc::CsvImportConfirmRequest {
                source: ipc::CsvPreviewSource::InlineText {
                    label: "batch1.csv".to_string(),
                    content: b1_csv.to_string(),
                },
                mapping: mapping.clone(),
                options: Default::default(),
                expectation: exp1,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("confirm batch 1");
        let batch1_id = c1.data.batch.expect("batch 1").batch_id;

        // Batch 2: Buy 2 @ 4210, Sell 2 @ 4220
        let b2_csv = concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
            "B2-BUY-2,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,buy,2,4210,0,0\n",
            "B2-SELL-2,2026-01-05T14:40:00Z,DEMO-A,SYN-IDX,sell,2,4220,0,0\n",
        );
        let p2 = ipc::handle_v1_preview_csv_import(
            state,
            ipc::CsvImportPreviewRequest {
                source: ipc::CsvPreviewSource::InlineText {
                    label: "batch2.csv".to_string(),
                    content: b2_csv.to_string(),
                },
                mapping: mapping.clone(),
                options: Default::default(),
            },
        )
        .expect("preview batch 2");
        let exp2 = filljournal_storage::ImportConfirmationExpectation::from_preview(&p2.data)
            .expect("exp 2");
        ipc::handle_v1_confirm_csv_import(
            state,
            ipc::CsvImportConfirmRequest {
                source: ipc::CsvPreviewSource::InlineText {
                    label: "batch2.csv".to_string(),
                    content: b2_csv.to_string(),
                },
                mapping,
                options: Default::default(),
                expectation: exp2,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("confirm batch 2");

        // Save risk 25 on the final reversal-opened short trade (B2-SELL-2).
        let log_before = ipc::handle_v1_query_trades(state, None).expect("query before undo");
        let final_reversal = log_before
            .data
            .items
            .iter()
            .find(|item| item.opening_fill_id == "B2-SELL-2")
            .expect("final reversal-opened trade exists");
        assert_eq!(
            final_reversal.trade_identity.opening_side,
            PositionSide::Short
        );
        assert_eq!(
            final_reversal.trade_identity.opening_role,
            LegRole::ReversalOpen
        );
        assert_eq!(final_reversal.trade_identity.opening_quantity, "1");

        ipc::handle_v1_set_trade_risk(
            state,
            TradeRiskInput {
                expected_identity: final_reversal.trade_identity.clone(),
                initial_risk: Some("25".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("save risk 25 on final reversal-opened trade");

        // Undo batch 1 -> B2-SELL-2 no longer opens a trade; its risk stays invalidated (trade_id: None).
        ipc::handle_v1_undo_import_batch(state, batch1_id, INITIAL_WORKSPACE_EPOCH)
            .expect("undo batch 1");

        let risks_after_undo =
            ipc::handle_v1_list_trade_risks(state, None).expect("list risks after undo");
        assert_eq!(risks_after_undo.data.len(), 1);
        assert_eq!(risks_after_undo.data[0].trade_id, None);
        assert_eq!(risks_after_undo.data[0].opening_fill_id, "B2-SELL-2");

        // Currency safeguard still rejects changing USD -> EUR while invalidated USD risk exists.
        let conflict_err = ipc::handle_v1_update_instrument(
            state,
            UpdateInstrumentInput {
                symbol: "SYN-IDX".to_string(),
                root_symbol: "SYN-IDX".to_string(),
                name: "Synthetic Index".to_string(),
                asset_class: AssetClass::Future,
                currency: "EUR".to_string(),
                multiplier: "5".to_string(),
                tick_size: Some("0.25".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect_err("invalidated USD risk must still block currency change");
        assert_eq!(conflict_err.api_version, IPC_API_VERSION);
        assert_eq!(conflict_err.code, "INSTRUMENT_CURRENCY_CONFLICT");

        // Remove the invalidated risk via v1_delete_invalidated_trade_risk.
        let deleted = ipc::handle_v1_delete_invalidated_trade_risk(
            state,
            risks_after_undo.data[0].trade_identity.clone(),
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("delete invalidated risk");
        assert!(deleted.data.deleted);
        assert!(ipc::handle_v1_list_trade_risks(state, None)
            .expect("list remaining risks")
            .data
            .is_empty());

        // Changing SYN-IDX currency from USD to EUR now succeeds and recalculates trades to EUR.
        let updated_inst = ipc::handle_v1_update_instrument(
            state,
            UpdateInstrumentInput {
                symbol: "SYN-IDX".to_string(),
                root_symbol: "SYN-IDX".to_string(),
                name: "Synthetic Index".to_string(),
                asset_class: AssetClass::Future,
                currency: "EUR".to_string(),
                multiplier: "5".to_string(),
                tick_size: Some("0.25".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("currency edit succeeds after removing invalidated risk");
        assert_eq!(updated_inst.data.currency, "EUR");

        let log_after = ipc::handle_v1_query_trades(state, None).expect("query after currency");
        assert_eq!(log_after.data.items.len(), 1);
        assert_eq!(log_after.data.items[0].currency, "EUR");
        assert_eq!(
            log_after.data.items[0].realized_gross_pnl,
            filljournal_calc::Decimal::new(100, 0)
        );
    }

    #[test]
    fn v1_ipc_inspect_csv_source_rejects_arbitrary_file_path_and_preserves_utf8_and_limits() {
        let temp = temp_state();
        let state = &temp.state;
        let info_before = ipc::handle_v1_get_journal_info(state)
            .expect("info before")
            .data;

        let secret_dir = TempDir::new().expect("create secret temp dir");
        let secret_file = secret_dir.path().join("synthetic-inspect-secret.txt");
        std::fs::write(&secret_file, "synthetic-inspect-secret-payload\n")
            .expect("write secret file");

        let hostile_payload = serde_json::json!({
            "source": {
                "kind": "filePath",
                "path": secret_file.to_string_lossy(),
            },
            "options": {}
        });
        let err = serde_json::from_value::<CsvInspectRequest>(hostile_payload)
            .expect_err("inspect IPC must reject arbitrary filePath source");
        let err_text = err.to_string();
        assert!(
            err_text.contains("filePath") || err_text.contains("unknown variant"),
            "unexpected deserialization error: {err_text}"
        );
        assert!(
            !err_text.contains("synthetic-inspect-secret-payload"),
            "error must never echo local file contents"
        );

        // Semicolon CSV inspected with default comma delimiter produces a delimiter hint.
        let semi_csv = concat!(
            "ExecRef;TradeDate;TradeTime;Sym;Action;Lots;FillPx\n",
            "EX-1;05.01.2026;14:30:00;SYN-IDX;BUY;2;4200,50\n",
        );
        let hinted = ipc::handle_v1_inspect_csv_source(
            state,
            CsvInspectRequest {
                source: CsvPreviewSource::InlineText {
                    label: "synthetic_semi.csv".to_string(),
                    content: semi_csv.to_string(),
                },
                options: filljournal_import::CsvInspectOptions::default(),
            },
        )
        .expect("inspect semicolon csv with default comma");
        assert_eq!(hinted.api_version, IPC_API_VERSION);
        assert_eq!(hinted.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(hinted.data.column_count, 1);
        assert_eq!(hinted.data.detected_delimiter_hint.as_deref(), Some(";"));

        // Invalid UTF-8 bytes in sample rows are reported with exact line numbers.
        let mut raw_invalid = Vec::new();
        raw_invalid.extend_from_slice(b"fill_id,timestamp,contract,side,quantity,price\n");
        raw_invalid.extend_from_slice(&[0x45, 0xFF]);
        raw_invalid.extend_from_slice(b",2026-01-05T14:30:00Z,SYN-IDX,buy,1,4200\n");

        let inspected_bad_utf8 = ipc::handle_v1_inspect_csv_source(
            state,
            CsvInspectRequest {
                source: CsvPreviewSource::InlineBytes {
                    label: "invalid_utf8_inspect.csv".to_string(),
                    bytes_base64: encode_test_base64(&raw_invalid),
                },
                options: filljournal_import::CsvInspectOptions::default(),
            },
        )
        .expect("inspect with invalid UTF-8 row reports sample issue");
        assert_eq!(inspected_bad_utf8.data.headers.len(), 6);
        assert_eq!(inspected_bad_utf8.data.sample_issues.len(), 1);
        assert_eq!(inspected_bad_utf8.data.sample_issues[0].line_number, 2);
        assert!(inspected_bad_utf8.data.sample_issues[0]
            .message
            .contains("invalid UTF-8"));

        // Oversized input returns structured FILE_TOO_LARGE error.
        let too_large = ipc::handle_v1_inspect_csv_source(
            state,
            CsvInspectRequest {
                source: CsvPreviewSource::InlineText {
                    label: "oversized.csv".to_string(),
                    content: semi_csv.to_string(),
                },
                options: filljournal_import::CsvInspectOptions {
                    max_file_bytes: Some(16),
                    ..Default::default()
                },
            },
        )
        .expect_err("oversized inspect must return FILE_TOO_LARGE");
        assert_eq!(too_large.code, "FILE_TOO_LARGE");

        // Inspection never modifies SQLite.
        let info_after = ipc::handle_v1_get_journal_info(state)
            .expect("info after")
            .data;
        assert_eq!(info_after, info_before);
    }

    #[test]
    fn v1_ipc_phase11_end_to_end_csv_import_custom_mapping_trade_log_and_undo() {
        let temp = temp_state();
        let state = &temp.state;

        // 1. Setup synthetic accounts and instruments in a temporary SQLite database.
        for (id, name, kind) in [
            ("DEMO-A", "Demo Primary", AccountKind::Demo),
            ("DEMO-B", "Demo Secondary", AccountKind::Paper),
        ] {
            ipc::handle_v1_create_account(
                state,
                CreateAccountInput {
                    account_id: id.to_string(),
                    display_name: name.to_string(),
                    account_kind: kind,
                    base_currency: "USD".to_string(),
                    broker: Some("Synthetic Broker".to_string()),
                    notes: None,
                },
                INITIAL_WORKSPACE_EPOCH,
            )
            .expect("create synthetic account");
        }
        ipc::handle_v1_create_instrument(
            state,
            CreateInstrumentInput {
                symbol: "SYN-IDX".to_string(),
                root_symbol: Some("SYN-IDX".to_string()),
                name: "Synthetic Index Micro".to_string(),
                asset_class: AssetClass::Future,
                currency: "USD".to_string(),
                multiplier: "5".to_string(),
                tick_size: Some("0.25".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create SYN-IDX");

        // Record one pre-existing fill on DEMO-B with ExecRef "EU-100" to prove
        // per-account duplicate isolation when DEMO-A imports "EU-100".
        ipc::handle_v1_record_fill(
            state,
            NewFillInput {
                fill_id: "EU-100".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T13:00:00Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "4195".to_string(),
                commission: Some("0.65".to_string()),
                fee: Some("0.28".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("seed DEMO-B fill");
        ipc::handle_v1_recalculate_trades(state, None, INITIAL_WORKSPACE_EPOCH)
            .expect("initial recalc");

        let info_before_import = ipc::handle_v1_get_journal_info(state)
            .expect("info before")
            .data;
        assert_eq!(info_before_import.fill_count, 1);
        assert_eq!(info_before_import.trade_count, 1);

        // 2. Inspect a custom semicolon-delimited synthetic CSV without an account column.
        let unconfirmed_csv_with_error = concat!(
            "ExecRef;TradeDate;TradeTime;Sym;Action;Lots;FillPx;BrokerComm;ExchFee\n",
            "EU-100;05.01.2026;14:30:00;SYN-IDX;BUY;2;4200,00;1,30;0,56\n",
            "EU-100;05.01.2026;14:30:00;SYN-IDX;BUY;2;4200,00;1,30;0,56\n",
            "EU-101;05.01.2026;14:35:00;SYN-IDX;SELL;2;4204,50;1,30;\n",
            "EU-BAD;05.01.2026;14:36:00;SYN-IDX;BUY;-1;4205,00;0,65;0,28\n",
        );

        let inspected = ipc::handle_v1_inspect_csv_source(
            state,
            CsvInspectRequest {
                source: CsvPreviewSource::InlineText {
                    label: "synthetic_eu_broker.csv".to_string(),
                    content: unconfirmed_csv_with_error.to_string(),
                },
                options: filljournal_import::CsvInspectOptions {
                    csv: filljournal_import::CsvFormatConfig {
                        delimiter: ";".to_string(),
                        ..Default::default()
                    },
                    max_sample_rows: Some(5),
                    max_file_bytes: None,
                },
            },
        )
        .expect("inspect custom semicolon csv");
        assert_eq!(
            inspected.data.headers,
            vec![
                "ExecRef",
                "TradeDate",
                "TradeTime",
                "Sym",
                "Action",
                "Lots",
                "FillPx",
                "BrokerComm",
                "ExchFee",
            ]
        );
        assert_eq!(inspected.data.sample_rows.len(), 4);

        // 3. Save a custom declarative JSON column mapping in SQLite.
        let custom_mapping_json = serde_json::json!({
            "schemaVersion": 1,
            "mappingId": "custom-synth-eu-exec",
            "name": "Custom Synthetic EU Executions",
            "description": "Semicolon CSV with separate date/time columns and comma decimals",
            "rowMode": "execution",
            "csv": {
                "delimiter": ";",
                "quoteChar": "\"",
                "hasHeader": true,
                "skipRows": 0,
                "trimFields": true,
                "ignoreEmptyRows": true,
                "commentPrefix": null
            },
            "numberFormat": {
                "decimalSeparator": ",",
                "thousandsSeparator": ".",
                "currencySymbols": [],
                "allowParenthesesNegative": false,
                "costSignConvention": "nonNegative"
            },
            "timestamp": {
                "formats": ["%d.%m.%Y %H:%M:%S"],
                "timezone": { "mode": "requireExplicit" }
            },
            "defaults": {
                "accountId": null,
                "contract": null
            },
            "sideValues": {
                "buy": ["BUY"],
                "sell": ["SELL"]
            },
            "columns": {
                "fillId": { "header": "ExecRef" },
                "orderId": null,
                "sequence": null,
                "timestamp": null,
                "date": { "header": "TradeDate" },
                "time": { "header": "TradeTime" },
                "timezone": null,
                "accountId": null,
                "contract": { "header": "Sym" },
                "side": { "header": "Action" },
                "quantity": { "header": "Lots" },
                "price": { "header": "FillPx" },
                "commission": { "header": "BrokerComm" },
                "fee": { "header": "ExchFee" }
            }
        })
        .to_string();

        let saved_mapping = ipc::handle_v1_save_import_mapping(
            state,
            SaveImportMappingInput {
                mapping_json: custom_mapping_json,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("save custom mapping");
        assert_eq!(saved_mapping.data.mapping_id, "custom-synth-eu-exec");
        assert!(!saved_mapping.data.is_built_in);

        // 4. Read-only preview with target account DEMO-A surfaces timezone question + invalid row.
        let preview_pass1 = ipc::handle_v1_preview_csv_import(
            state,
            CsvImportPreviewRequest {
                source: CsvPreviewSource::InlineText {
                    label: "synthetic_eu_broker.csv".to_string(),
                    content: unconfirmed_csv_with_error.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "custom-synth-eu-exec".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions {
                    default_account_id: Some("DEMO-A".to_string()),
                    ..Default::default()
                },
            },
        )
        .expect("preview pass 1");
        assert!(!preview_pass1.data.ready_to_import);
        assert_eq!(preview_pass1.data.summary.pending_question_count, 1);
        assert_eq!(preview_pass1.data.summary.invalid_rows, 1);

        // Resolve naive timezone as UTC and re-preview -> sees in-file duplicate on line 3,
        // missing fee on line 4, invalid row on line 5, and DEMO-A EU-100 is NOT a DB duplicate
        // despite DEMO-B already holding EU-100.
        let preview_pass2 = ipc::handle_v1_preview_csv_import(
            state,
            CsvImportPreviewRequest {
                source: CsvPreviewSource::InlineText {
                    label: "synthetic_eu_broker.csv".to_string(),
                    content: unconfirmed_csv_with_error.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "custom-synth-eu-exec".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions {
                    default_account_id: Some("DEMO-A".to_string()),
                    timezone_override: Some("UTC".to_string()),
                    ..Default::default()
                },
            },
        )
        .expect("preview pass 2");
        assert!(!preview_pass2.data.ready_to_import);
        assert_eq!(preview_pass2.data.summary.new_executions, 2);
        assert_eq!(preview_pass2.data.summary.duplicate_in_file_executions, 1);
        assert_eq!(
            preview_pass2.data.summary.duplicate_in_database_executions,
            0
        );
        assert_eq!(preview_pass2.data.summary.invalid_rows, 1);
        assert_eq!(preview_pass2.data.rows[3].line_number, 5);

        // Unconfirmed previews MUST NOT modify fills, trades, or batches.
        let info_after_unconfirmed = ipc::handle_v1_get_journal_info(state)
            .expect("info after unconfirmed preview")
            .data;
        assert_eq!(info_after_unconfirmed, info_before_import);
        assert!(ipc::handle_v1_list_import_batches(state, Some(true))
            .expect("batches after unconfirmed")
            .data
            .is_empty());

        // 5. Preview clean synthetic CSV (removing invalid line 5) and confirm atomically.
        let clean_csv = concat!(
            "ExecRef;TradeDate;TradeTime;Sym;Action;Lots;FillPx;BrokerComm;ExchFee\n",
            "EU-100;05.01.2026;14:30:00;SYN-IDX;BUY;2;4200,00;1,30;0,56\n",
            "EU-100;05.01.2026;14:30:00;SYN-IDX;BUY;2;4200,00;1,30;0,56\n",
            "EU-101;05.01.2026;14:35:00;SYN-IDX;SELL;2;4204,50;1,30;\n",
        );
        let ready_preview = ipc::handle_v1_preview_csv_import(
            state,
            CsvImportPreviewRequest {
                source: CsvPreviewSource::InlineText {
                    label: "synthetic_eu_broker_clean.csv".to_string(),
                    content: clean_csv.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "custom-synth-eu-exec".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions {
                    default_account_id: Some("DEMO-A".to_string()),
                    timezone_override: Some("UTC".to_string()),
                    ..Default::default()
                },
            },
        )
        .expect("ready preview");
        assert!(ready_preview.data.ready_to_import);
        assert_eq!(ready_preview.data.summary.new_executions, 2);
        assert_eq!(ready_preview.data.summary.duplicate_in_file_executions, 1);

        let expectation =
            filljournal_storage::ImportConfirmationExpectation::from_preview(&ready_preview.data)
                .expect("confirmation expectation");
        let committed = ipc::handle_v1_confirm_csv_import(
            state,
            CsvImportConfirmRequest {
                source: CsvPreviewSource::InlineText {
                    label: "synthetic_eu_broker_clean.csv".to_string(),
                    content: clean_csv.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "custom-synth-eu-exec".to_string(),
                },
                options: filljournal_import::ImportPreviewOptions {
                    default_account_id: Some("DEMO-A".to_string()),
                    timezone_override: Some("UTC".to_string()),
                    ..Default::default()
                },
                expectation,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("confirm clean import");
        assert_eq!(
            committed.data.status,
            filljournal_storage::ImportCommitStatus::Committed
        );
        assert_eq!(committed.data.imported_executions, 2);
        assert_eq!(committed.data.duplicate_in_file_executions, 1);
        let batch_id = committed
            .data
            .batch
            .as_ref()
            .expect("batch record")
            .batch_id
            .clone();

        // 6. Verify imported trade appears in Trade Log and Trade Detail with exact TEXT decimals
        // and missing-fee Unknown preservation, while DEMO-B remains untouched and separate.
        let trade_log = ipc::handle_v1_query_trades(state, None).expect("query trades");
        assert_eq!(trade_log.data.total_items, 2);
        assert_eq!(trade_log.data.account_ids, vec!["DEMO-A", "DEMO-B"]);
        let imported_entry = trade_log
            .data
            .items
            .iter()
            .find(|item| item.account_id == "DEMO-A")
            .expect("DEMO-A imported trade in log");
        assert_eq!(imported_entry.contract, "SYN-IDX");
        assert_eq!(
            imported_entry.realized_gross_pnl,
            filljournal_calc::Decimal::new(45, 0)
        );
        assert_eq!(imported_entry.realized_fee, MonetaryAmount::Unknown);
        assert_eq!(imported_entry.realized_net_pnl, MonetaryAmount::Unknown);

        let detail =
            ipc::handle_v1_get_trade_by_identity(state, imported_entry.trade_identity.clone())
                .expect("trade detail for imported trade");
        assert_eq!(detail.data.legs.len(), 2);
        assert_eq!(detail.data.legs[0].fill_id, "EU-100");
        assert_eq!(detail.data.legs[1].fill_id, "EU-101");
        assert_eq!(detail.data.legs[1].fee, None);

        // 7. Undo the import batch via Import History and verify DEMO-A trade disappears
        // while DEMO-B's pre-existing manual trade remains intact.
        let batches_before_undo =
            ipc::handle_v1_list_import_batches(state, Some(false)).expect("list batches");
        assert_eq!(batches_before_undo.data.len(), 1);
        assert_eq!(batches_before_undo.data[0].batch_id, batch_id);

        let undone =
            ipc::handle_v1_undo_import_batch(state, batch_id.clone(), INITIAL_WORKSPACE_EPOCH)
                .expect("undo imported batch");
        assert_eq!(undone.data.removed_executions, 2);
        assert_eq!(
            undone.data.batch.status,
            filljournal_storage::ImportBatchStatus::Undone
        );
        assert!(undone.data.batch.undone_at_utc.is_some());

        let log_after_undo =
            ipc::handle_v1_query_trades(state, None).expect("query trades after undo");
        assert_eq!(log_after_undo.data.total_items, 1);
        assert_eq!(log_after_undo.data.items[0].account_id, "DEMO-B");
        assert_eq!(log_after_undo.data.items[0].opening_fill_id, "EU-100");

        let info_after_undo = ipc::handle_v1_get_journal_info(state)
            .expect("info after undo")
            .data;
        assert_eq!(info_after_undo, info_before_import);
    }

    #[test]
    fn tauri_security_config_enforces_strict_csp() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("parse tauri.conf");
        let csp = conf["app"]["security"]["csp"]
            .as_str()
            .expect("app.security.csp must be a non-empty string");

        let mut directives: std::collections::BTreeMap<&str, Vec<&str>> =
            std::collections::BTreeMap::new();
        for raw_directive in csp.split(';') {
            let trimmed = raw_directive.trim();
            if trimmed.is_empty() {
                continue;
            }
            let mut parts = trimmed.split_whitespace();
            let name = parts.next().expect("directive name");
            let values: Vec<&str> = parts.collect();
            assert!(
                !values.is_empty(),
                "CSP directive '{name}' must specify at least one source"
            );
            assert!(
                directives.insert(name, values).is_none(),
                "CSP directive '{name}' must not be duplicated"
            );
        }

        assert_eq!(directives.get("default-src"), Some(&vec!["'none'"]));
        assert_eq!(directives.get("script-src"), Some(&vec!["'self'"]));
        assert_eq!(directives.get("style-src"), Some(&vec!["'self'"]));
        assert_eq!(directives.get("img-src"), Some(&vec!["'self'"]));
        assert_eq!(directives.get("font-src"), Some(&vec!["'self'"]));
        assert_eq!(directives.get("object-src"), Some(&vec!["'none'"]));
        assert_eq!(directives.get("base-uri"), Some(&vec!["'none'"]));
        assert_eq!(directives.get("form-action"), Some(&vec!["'none'"]));
        assert_eq!(directives.get("frame-src"), Some(&vec!["'none'"]));
        assert_eq!(directives.get("frame-ancestors"), Some(&vec!["'none'"]));
        assert_eq!(directives.get("child-src"), Some(&vec!["'none'"]));
        assert_eq!(directives.get("worker-src"), Some(&vec!["'none'"]));
        assert_eq!(directives.get("media-src"), Some(&vec!["'none'"]));
        assert_eq!(directives.get("manifest-src"), Some(&vec!["'self'"]));
        assert_eq!(
            directives.get("connect-src"),
            Some(&vec!["'self'", "ipc:", "http://ipc.localhost"])
        );

        let lowered = csp.to_ascii_lowercase();
        for forbidden in [
            "unsafe-inline",
            "unsafe-eval",
            "*",
            "data:",
            "blob:",
            "https:",
        ] {
            assert!(
                !lowered.contains(forbidden),
                "strict CSP must not contain '{forbidden}': {csp}"
            );
        }
    }

    #[test]
    fn v1_ipc_tags_and_notes_survive_recalculation_undo_and_instrument_change() {
        let temp = temp_state();
        let state = &temp.state;

        ipc::handle_v1_create_account(
            state,
            CreateAccountInput {
                account_id: "DEMO-A".to_string(),
                display_name: "Demo Primary".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: Some("Synthetic Broker".to_string()),
                notes: None,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create DEMO-A");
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
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create SYN-IDX");

        let csv_b1 = concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
            "B1-1,2026-01-05T14:00:00Z,DEMO-A,SYN-IDX,buy,1,4200,1.00,0.50\n",
            "B1-2,2026-01-05T14:05:00Z,DEMO-A,SYN-IDX,sell,1,4204,1.00,0.50\n",
        );
        let p1 = ipc::handle_v1_preview_csv_import(
            state,
            CsvImportPreviewRequest {
                source: CsvPreviewSource::InlineText {
                    label: "b1.csv".to_string(),
                    content: csv_b1.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "generic-executions-iso".to_string(),
                },
                options: Default::default(),
            },
        )
        .expect("preview b1")
        .data;
        let c1 = ipc::handle_v1_confirm_csv_import(
            state,
            CsvImportConfirmRequest {
                source: CsvPreviewSource::InlineText {
                    label: "b1.csv".to_string(),
                    content: csv_b1.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "generic-executions-iso".to_string(),
                },
                options: Default::default(),
                expectation: filljournal_storage::ImportConfirmationExpectation::from_preview(&p1)
                    .expect("exp b1"),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("confirm b1")
        .data;
        let batch1_id = c1.batch.expect("batch1").batch_id;

        let csv_b2 = concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
            "B2-1,2026-01-05T15:00:00Z,DEMO-A,SYN-IDX,buy,1,4210,1.00,0.50\n",
            "B2-2,2026-01-05T15:05:00Z,DEMO-A,SYN-IDX,sell,1,4216,1.00,0.50\n",
        );
        let p2 = ipc::handle_v1_preview_csv_import(
            state,
            CsvImportPreviewRequest {
                source: CsvPreviewSource::InlineText {
                    label: "b2.csv".to_string(),
                    content: csv_b2.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "generic-executions-iso".to_string(),
                },
                options: Default::default(),
            },
        )
        .expect("preview b2")
        .data;
        ipc::handle_v1_confirm_csv_import(
            state,
            CsvImportConfirmRequest {
                source: CsvPreviewSource::InlineText {
                    label: "b2.csv".to_string(),
                    content: csv_b2.to_string(),
                },
                mapping: CsvPreviewMapping::ById {
                    mapping_id: "generic-executions-iso".to_string(),
                },
                options: Default::default(),
                expectation: filljournal_storage::ImportConfirmationExpectation::from_preview(&p2)
                    .expect("exp b2"),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("confirm b2");

        let page_before = ipc::handle_v1_query_trades(state, None)
            .expect("query before")
            .data;
        assert_eq!(page_before.total_items, 2);
        let t2_entry = page_before
            .items
            .iter()
            .find(|item| item.opening_fill_id == "B2-1")
            .expect("B2-1 trade");
        assert_eq!(t2_entry.trade_id, "DEMO-A:SYN-IDX:2");
        let t2_id = t2_entry.trade_identity.clone();

        // Create, duplicate-check, attach, rename tag, and save note over v1 IPC.
        let tag = ipc::handle_v1_create_tag(
            state,
            CreateTagInput {
                name: "breakout".to_string(),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create tag");
        assert_eq!(tag.schema_version, CURRENT_SCHEMA_VERSION);
        let dup_err = ipc::handle_v1_create_tag(
            state,
            CreateTagInput {
                name: "BREAKOUT".to_string(),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect_err("duplicate tag rejected");
        assert_eq!(dup_err.code, "DUPLICATE_TAG");

        ipc::handle_v1_attach_trade_tag(
            state,
            TradeTagMutationInput {
                expected_identity: t2_id.clone(),
                tag_id: tag.data.tag_id,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("attach tag");

        let renamed = ipc::handle_v1_rename_tag(
            state,
            RenameTagInput {
                tag_id: tag.data.tag_id,
                name: "Momentum Breakout".to_string(),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("rename tag")
        .data;
        assert_eq!(renamed.name, "Momentum Breakout");
        assert_eq!(renamed.trade_count, 1);

        let note_body = "<script>alert('xss')</script> Safe synthetic review";
        let saved_note = ipc::handle_v1_set_trade_note(
            state,
            SetTradeNoteInput {
                expected_identity: t2_id.clone(),
                body: note_body.to_string(),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("set note")
        .data;
        assert_eq!(saved_note.body, note_body);

        // Filter trades by tag over v1 IPC.
        let filtered = ipc::handle_v1_query_trades(
            state,
            Some(TradeLogQuery {
                tag_ids: vec![tag.data.tag_id],
                ..Default::default()
            }),
        )
        .expect("query by tag")
        .data;
        assert_eq!(filtered.total_items, 1);
        assert_eq!(filtered.items[0].opening_fill_id, "B2-1");
        assert!(filtered.items[0].has_note);
        assert_eq!(filtered.items[0].tags[0].name, "Momentum Breakout");

        // Undo Batch 1 (renumbering B2-1 from #2 -> #1) and update instrument multiplier (5 -> 10).
        ipc::handle_v1_undo_import_batch(state, batch1_id, INITIAL_WORKSPACE_EPOCH)
            .expect("undo batch 1");
        ipc::handle_v1_update_instrument(
            state,
            UpdateInstrumentInput {
                symbol: "SYN-IDX".to_string(),
                root_symbol: "SYN-IDX".to_string(),
                name: "Synthetic Index".to_string(),
                asset_class: AssetClass::Future,
                currency: "USD".to_string(),
                multiplier: "10".to_string(),
                tick_size: Some("0.25".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("update multiplier");

        let annotations = ipc::handle_v1_get_trade_annotations(state, t2_id.clone())
            .expect("annotations survive undo + instrument change")
            .data;
        assert_eq!(annotations.tags.len(), 1);
        assert_eq!(annotations.tags[0].name, "Momentum Breakout");
        assert_eq!(annotations.note.expect("note survived").body, note_body);

        // Clean up note and tag via v1 IPC.
        assert!(
            ipc::handle_v1_delete_trade_note(state, t2_id.clone(), INITIAL_WORKSPACE_EPOCH)
                .expect("delete note")
                .data
                .deleted
        );
        assert!(
            ipc::handle_v1_delete_tag(state, tag.data.tag_id, INITIAL_WORKSPACE_EPOCH)
                .expect("delete tag")
                .data
                .deleted
        );
        assert!(ipc::handle_v1_list_tags(state)
            .expect("list empty tags")
            .data
            .is_empty());
    }

    #[test]
    fn tauri_window_config_disables_native_drag_drop_for_html5_csv_drop() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("parse tauri.conf");
        let windows = conf["app"]["windows"]
            .as_array()
            .expect("app.windows array in tauri.conf.json");
        assert!(
            !windows.is_empty(),
            "tauri.conf.json must configure at least one desktop window"
        );
        for window in windows {
            assert_eq!(
                window.get("dragDropEnabled").and_then(|v| v.as_bool()),
                Some(false),
                "window must set dragDropEnabled=false so WebView2 delivers HTML5 drag-and-drop File objects without backend file-path IPC"
            );
        }
    }

    #[test]
    fn v1_ipc_query_report_separates_simulation_and_currencies_and_matches_trade_log() {
        let temp = temp_state();
        let state = &temp.state;

        // Empty database returns clean empty report envelope.
        let empty = ipc::handle_v1_query_report(state, None).expect("empty report");
        assert_eq!(empty.api_version, IPC_API_VERSION);
        assert_eq!(empty.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(empty.data.is_empty);
        assert!(empty.data.separate_simulation_accounts);
        assert_eq!(empty.data.total_trade_count, 0);

        ipc::handle_v1_create_account(
            state,
            CreateAccountInput {
                account_id: "LIVE-A".to_string(),
                display_name: "Live Alpha".to_string(),
                account_kind: AccountKind::Live,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create LIVE-A");
        ipc::handle_v1_create_account(
            state,
            CreateAccountInput {
                account_id: "SIM-A".to_string(),
                display_name: "Sim Alpha".to_string(),
                account_kind: AccountKind::Sim,
                base_currency: "USD".to_string(),
                broker: None,
                notes: None,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create SIM-A");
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
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create SYN-IDX");

        ipc::handle_v1_record_fills(
            state,
            vec![
                NewFillInput {
                    fill_id: "L-1".to_string(),
                    order_id: None,
                    sequence: Some(1),
                    timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                    account_id: "LIVE-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Buy,
                    quantity: "2".to_string(),
                    price: "4200".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
                NewFillInput {
                    fill_id: "L-2".to_string(),
                    order_id: None,
                    sequence: Some(2),
                    timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                    account_id: "LIVE-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Sell,
                    quantity: "2".to_string(),
                    price: "4205".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
                NewFillInput {
                    fill_id: "S-1".to_string(),
                    order_id: None,
                    sequence: Some(1),
                    timestamp_utc: "2026-01-05T15:00:00Z".to_string(),
                    account_id: "SIM-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Buy,
                    quantity: "1".to_string(),
                    price: "4200".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: None,
                },
                NewFillInput {
                    fill_id: "S-2".to_string(),
                    order_id: None,
                    sequence: Some(2),
                    timestamp_utc: "2026-01-05T15:10:00Z".to_string(),
                    account_id: "SIM-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Sell,
                    quantity: "1".to_string(),
                    price: "4202".to_string(),
                    commission: Some("1.00".to_string()),
                    fee: Some("0.50".to_string()),
                },
            ],
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("record fills");
        ipc::handle_v1_recalculate_trades(state, None, INITIAL_WORKSPACE_EPOCH)
            .expect("recalculate");

        let report_res = ipc::handle_v1_query_report(state, None).expect("query report");
        let log_res = ipc::handle_v1_query_trades(state, None).expect("query trades");
        assert_eq!(report_res.data.total_trade_count, log_res.data.total_items);
        assert_eq!(report_res.data.live_trade_count, 1);
        assert_eq!(report_res.data.simulation_trade_count, 1);
        assert_eq!(report_res.data.missing_cost_trade_count, 1);
        assert_eq!(report_res.data.sections.len(), 2);

        // Verify JSON serialization encodes exact decimals as strings
        let json = serde_json::to_value(&report_res).expect("serialize report ipc response");
        assert_eq!(json["apiVersion"], IPC_API_VERSION);
        assert_eq!(json["schemaVersion"], CURRENT_SCHEMA_VERSION);
        assert_eq!(
            json["data"]["sections"][0]["currencies"][0]["summary"]["realizedGrossPnl"],
            "50"
        );
        assert_eq!(
            json["data"]["sections"][0]["currencies"][0]["summary"]["realizedNetPnl"]["value"],
            "47"
        );
        assert_eq!(
            json["data"]["sections"][1]["currencies"][0]["summary"]["realizedNetPnl"]["state"],
            "unknown"
        );

        // Rejects invalid date range with structured IPC error
        let err = ipc::handle_v1_query_report(
            state,
            Some(TradeReportQuery {
                date_from: Some("2026-01-10".to_string()),
                date_to: Some("2026-01-05".to_string()),
                ..Default::default()
            }),
        )
        .expect_err("invalid date range rejected");
        assert_eq!(err.code, "VALIDATION_ERROR");
    }

    #[test]
    fn v1_ipc_backup_restore_into_empty_profile_preserves_journal_tags_and_notes() {
        let source_temp = temp_state();
        let source = &source_temp.state;

        ipc::handle_v1_create_account(
            source,
            CreateAccountInput {
                account_id: "DEMO-A".to_string(),
                display_name: "Demo Alpha".to_string(),
                account_kind: AccountKind::Demo,
                base_currency: "USD".to_string(),
                broker: Some("Synthetic Broker".to_string()),
                notes: None,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create account");
        ipc::handle_v1_create_instrument(
            source,
            CreateInstrumentInput {
                symbol: "SYN-IDX".to_string(),
                root_symbol: Some("SYN-IDX".to_string()),
                name: "Synthetic Index".to_string(),
                asset_class: AssetClass::Future,
                currency: "USD".to_string(),
                multiplier: "5".to_string(),
                tick_size: Some("0.25".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create instrument");
        ipc::handle_v1_record_fills(
            source,
            vec![
                NewFillInput {
                    fill_id: "B-1".to_string(),
                    order_id: Some("ORD-1".to_string()),
                    sequence: Some(1),
                    timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                    account_id: "DEMO-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Buy,
                    quantity: "2".to_string(),
                    price: "4200.25".to_string(),
                    commission: Some("1.25".to_string()),
                    fee: Some("0.50".to_string()),
                },
                NewFillInput {
                    fill_id: "B-2".to_string(),
                    order_id: Some("ORD-2".to_string()),
                    sequence: Some(2),
                    timestamp_utc: "2026-01-05T14:40:00Z".to_string(),
                    account_id: "DEMO-A".to_string(),
                    contract: "SYN-IDX".to_string(),
                    side: Side::Sell,
                    quantity: "2".to_string(),
                    price: "4204.25".to_string(),
                    commission: Some("1.25".to_string()),
                    fee: Some("0.50".to_string()),
                },
            ],
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("record fills");
        let recalc = ipc::handle_v1_recalculate_trades(source, None, INITIAL_WORKSPACE_EPOCH)
            .expect("recalculate");
        let identity = TradeIdentity::from_trade(&recalc.data.trades[0]).expect("identity");
        ipc::handle_v1_set_trade_risk(
            source,
            TradeRiskInput {
                expected_identity: identity.clone(),
                initial_risk: Some("18.25".to_string()),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("set risk");
        let tag = ipc::handle_v1_create_tag(
            source,
            CreateTagInput {
                name: "=FormulaTag".to_string(),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create tag");
        ipc::handle_v1_attach_trade_tag(
            source,
            TradeTagMutationInput {
                expected_identity: identity.clone(),
                tag_id: tag.data.tag_id,
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("attach tag");
        ipc::handle_v1_set_trade_note(
            source,
            SetTradeNoteInput {
                expected_identity: identity.clone(),
                body: "+cmd|'/C calc'!A0\nClean synthetic entry.".to_string(),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("set note");

        let created = ipc::handle_v1_create_backup(
            source,
            Some(CreateBackupRequest {
                include_bytes: true,
            }),
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("create backup");
        assert_eq!(created.api_version, IPC_API_VERSION);
        assert_eq!(created.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(created.data.backup.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(created.data.backup.tag_count, 1);
        assert_eq!(created.data.backup.note_count, 1);
        let backup_b64 = created
            .data
            .bytes_base64
            .clone()
            .expect("include_bytes should return base64 backup");

        // Verify safe CSV export neutralizes spreadsheet formula payloads while preserving exact TEXT decimals.
        let csv_res = ipc::handle_v1_export_csv(
            source,
            Some(CsvExportQuery {
                dataset: filljournal_storage::CsvExportDataset::Trades,
                ..Default::default()
            }),
        )
        .expect("export safe csv");
        assert_eq!(csv_res.data.row_count, 1);
        assert!(
            csv_res.data.sanitized_cell_count >= 2,
            "formula tag and formula note must both be neutralized"
        );
        assert!(csv_res.data.csv_content.contains("'=FormulaTag"));
        assert!(csv_res.data.csv_content.contains("'+cmd|'/C calc'!A0"));
        assert!(csv_res.data.csv_content.contains("4200.25"));

        // Restore into a completely empty profile via IPC.
        let empty_temp = temp_state();
        let target = &empty_temp.state;
        assert_eq!(
            ipc::handle_v1_get_journal_info(target)
                .expect("empty info")
                .data
                .trade_count,
            0
        );

        let inspected = ipc::handle_v1_inspect_backup(
            target,
            InspectBackupRequest {
                source: BackupSource::InlineBytes {
                    label: created.data.backup.backup_id.clone(),
                    bytes_base64: backup_b64.clone(),
                },
                options: filljournal_storage::BackupRestoreOptions::default(),
            },
        )
        .expect("inspect backup");
        assert_eq!(inspected.data.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(inspected.data.trade_count, 1);
        assert_eq!(inspected.data.tag_count, 1);
        assert_eq!(inspected.data.note_count, 1);

        let restored = ipc::handle_v1_restore_backup(
            target,
            RestoreBackupRequest {
                source: BackupSource::InlineBytes {
                    label: created.data.backup.backup_id.clone(),
                    bytes_base64: backup_b64,
                },
                options: filljournal_storage::BackupRestoreOptions {
                    max_file_bytes: None,
                    expected_sha256: Some(inspected.data.sha256.clone()),
                },
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect("restore backup");
        assert_eq!(restored.data.active_schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(
            restored.data.database_state_fingerprint,
            created.data.backup.database_state_fingerprint
        );
        assert_eq!(restored.data.journal_info.trade_count, 1);
        assert_eq!(
            restored.data.pre_restore_backup.reason,
            filljournal_storage::BackupReason::PreRestore
        );

        // Verify restored journal has exact same trades, tags, and notes.
        assert_eq!(
            ipc::handle_v1_list_trades(target, None)
                .expect("target trades")
                .data,
            ipc::handle_v1_list_trades(source, None)
                .expect("source trades")
                .data
        );
        assert_eq!(
            ipc::handle_v1_get_trade_annotations(target, identity.clone())
                .expect("target annotations")
                .data,
            ipc::handle_v1_get_trade_annotations(source, identity)
                .expect("source annotations")
                .data
        );
        assert_eq!(
            ipc::handle_v1_list_backups(target)
                .expect("target backups")
                .data
                .len(),
            1,
            "automatic pre-restore backup must be listed in managed backups"
        );
    }

    #[test]
    fn v1_ipc_backup_commands_reject_arbitrary_paths_traversal_and_oversized_or_corrupt_files() {
        let temp = temp_state();
        let state = &temp.state;

        // 1. Renderer cannot supply arbitrary filePath variants in inspect or restore.
        let secret_dir = TempDir::new().expect("temp dir");
        let secret_file = secret_dir.path().join("synthetic-secret.sqlite3");
        std::fs::write(&secret_file, b"SECRET-SYNTHETIC-CONTENT").expect("write secret");

        let inspect_path_payload = serde_json::json!({
            "source": {
                "kind": "filePath",
                "path": secret_file.to_string_lossy(),
            }
        });
        let inspect_err = serde_json::from_value::<InspectBackupRequest>(inspect_path_payload)
            .expect_err("inspect IPC must reject arbitrary filePath source");
        assert!(!inspect_err.to_string().contains("SECRET-SYNTHETIC-CONTENT"));

        let restore_path_payload = serde_json::json!({
            "source": {
                "kind": "filePath",
                "path": secret_file.to_string_lossy(),
            }
        });
        let restore_err = serde_json::from_value::<RestoreBackupRequest>(restore_path_payload)
            .expect_err("restore IPC must reject arbitrary filePath source");
        assert!(!restore_err.to_string().contains("SECRET-SYNTHETIC-CONTENT"));

        // 2. Managed backup IDs reject path traversal and absolute paths.
        for bad_id in [
            "../filljournal.sqlite3",
            "..\\filljournal.sqlite3",
            "/etc/passwd.sqlite3",
            "sub/backup.sqlite3",
            ".hidden.sqlite3",
            "not-sqlite.txt",
        ] {
            let err = ipc::handle_v1_download_backup(state, bad_id.to_string())
                .expect_err("download must reject invalid backupId");
            assert_eq!(err.code, "INVALID_BACKUP_ID", "bad_id={bad_id}");

            let err = ipc::handle_v1_restore_backup(
                state,
                RestoreBackupRequest {
                    source: BackupSource::ManagedBackup {
                        backup_id: bad_id.to_string(),
                    },
                    options: filljournal_storage::BackupRestoreOptions::default(),
                },
                INITIAL_WORKSPACE_EPOCH,
            )
            .expect_err("restore must reject invalid managed backupId");
            assert_eq!(err.code, "INVALID_BACKUP_ID", "bad_id={bad_id}");
        }

        // 3. Oversized inlineBytes backup is rejected before decoding.
        let oversized_bytes = vec![0x41_u8; 256];
        let oversized_b64 = encode_test_base64(&oversized_bytes);
        let size_err = ipc::handle_v1_restore_backup(
            state,
            RestoreBackupRequest {
                source: BackupSource::InlineBytes {
                    label: "too-big.sqlite3".to_string(),
                    bytes_base64: oversized_b64,
                },
                options: filljournal_storage::BackupRestoreOptions {
                    max_file_bytes: Some(128),
                    expected_sha256: None,
                },
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect_err("oversized backup must be rejected");
        assert_eq!(size_err.code, "BACKUP_FILE_TOO_LARGE");

        // 4. Wrong file type (plain text) is rejected without altering live DB or creating pre-restore backup.
        let text_err = ipc::handle_v1_restore_backup(
            state,
            RestoreBackupRequest {
                source: BackupSource::InlineBytes {
                    label: "notes.txt".to_string(),
                    bytes_base64: encode_test_base64(b"plain text not a sqlite database"),
                },
                options: filljournal_storage::BackupRestoreOptions::default(),
            },
            INITIAL_WORKSPACE_EPOCH,
        )
        .expect_err("wrong file type must be rejected");
        assert_eq!(text_err.code, "INVALID_BACKUP_FILE");
        assert!(
            ipc::handle_v1_list_backups(state)
                .expect("list backups")
                .data
                .is_empty(),
            "rejected restore must not create spurious pre-restore backup"
        );
    }

    #[test]
    fn tauri_windows_packaging_config_is_complete_and_contains_no_user_data() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("parse tauri.conf");
        let pkg: serde_json::Value =
            serde_json::from_str(include_str!("../../package.json")).expect("parse package.json");
        let tauri_dir = Path::new(env!("CARGO_MANIFEST_DIR"));

        // Version consistency across Rust crate, Tauri config, and package.json.
        assert_eq!(conf["version"].as_str(), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(pkg["version"].as_str(), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(conf["productName"].as_str(), Some("FillJournal"));
        assert_eq!(conf["identifier"].as_str(), Some("app.filljournal.desktop"));

        // Self-contained Windows MSVC runtime linking.
        assert_eq!(
            conf["build"]["windows"]["staticVCRuntime"].as_bool(),
            Some(true)
        );

        let bundle = &conf["bundle"];
        assert_eq!(bundle["active"].as_bool(), Some(true));
        let targets: Vec<&str> = bundle["targets"]
            .as_array()
            .expect("bundle.targets array")
            .iter()
            .map(|v| v.as_str().expect("string target"))
            .collect();
        assert!(
            targets.contains(&"msi"),
            "MSI bundle target must be enabled"
        );
        assert!(
            targets.contains(&"nsis"),
            "NSIS bundle target must be enabled"
        );

        assert_eq!(bundle["publisher"].as_str(), Some("FillJournal"));
        assert_eq!(bundle["license"].as_str(), Some("Apache-2.0"));
        assert_eq!(bundle["licenseFile"].as_str(), Some("../LICENSE"));
        assert!(
            tauri_dir.join("../LICENSE").is_file(),
            "bundle.licenseFile must point to existing Apache-2.0 LICENSE"
        );

        // Bundled resources must include Apache-2.0 LICENSE and NOTICE only, never user data.
        let resources = bundle["resources"]
            .as_object()
            .expect("bundle.resources map");
        assert_eq!(
            resources.get("../LICENSE").and_then(|v| v.as_str()),
            Some("LICENSE")
        );
        assert_eq!(
            resources.get("../NOTICE").and_then(|v| v.as_str()),
            Some("NOTICE")
        );
        assert_eq!(
            resources.len(),
            2,
            "only LICENSE and NOTICE should be bundled as extra installer resources"
        );
        for (src, dest) in resources {
            let src_path = tauri_dir.join(src);
            assert!(src_path.is_file(), "bundled resource must exist: {src}");
            let lower = format!(
                "{} {}",
                src.to_ascii_lowercase(),
                dest.as_str().unwrap_or("").to_ascii_lowercase()
            );
            for forbidden in [".sqlite", ".db", ".csv", ".env", "demo", "backup"] {
                assert!(
                    !lower.contains(forbidden),
                    "bundled resource must not include user/database data ({forbidden}): {src}"
                );
            }
        }

        // Windows installer specifics (NSIS + WiX MSI).
        let windows = &bundle["windows"];
        assert_eq!(windows["allowDowngrades"].as_bool(), Some(false));
        assert_eq!(
            windows["webviewInstallMode"]["type"].as_str(),
            Some("downloadBootstrapper")
        );
        assert_eq!(
            windows["webviewInstallMode"]["silent"].as_bool(),
            Some(true)
        );
        assert_eq!(windows["nsis"]["installMode"].as_str(), Some("currentUser"));
        assert_eq!(windows["nsis"]["languages"], serde_json::json!(["English"]));
        assert_eq!(
            windows["nsis"]["displayLanguageSelector"].as_bool(),
            Some(false)
        );
        assert_eq!(windows["nsis"]["compression"].as_str(), Some("lzma"));
        assert_eq!(
            windows["nsis"]["installerIcon"].as_str(),
            Some("icons/icon.ico")
        );
        assert_eq!(
            windows["nsis"]["uninstallerIcon"].as_str(),
            Some("icons/icon.ico")
        );
        assert_eq!(windows["wix"]["language"].as_str(), Some("en-US"));
        assert_eq!(
            windows["wix"]["upgradeCode"].as_str(),
            Some("7e1a3316-7875-5274-a024-5f64ac9222b8")
        );
    }

    #[test]
    fn windows_release_workflow_builds_artifacts_only_and_docs_exist() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root");

        let workflow =
            std::fs::read_to_string(repo_root.join(".github/workflows/release-windows.yml"))
                .expect("read release-windows.yml");
        let workflow_active_lines: String = workflow
            .lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            workflow_active_lines.contains("contents: read"),
            "release-windows.yml must use read-only repository permissions"
        );
        for forbidden in [
            "contents: write",
            "gh release",
            "action-gh-release",
            "tauri-action",
            "git tag",
            "git push",
            "upload-release-asset",
            "tags:",
        ] {
            assert!(
                !workflow_active_lines.contains(forbidden),
                "release-windows.yml must not publish or tag releases (found '{forbidden}')"
            );
        }
        assert!(
            workflow_active_lines.contains("actions/upload-artifact@"),
            "release-windows.yml must upload packages as CI artifacts"
        );

        let verifier = repo_root.join("scripts/verify-windows-installers.ps1");
        assert!(
            verifier.is_file(),
            "Windows installer verifier script must exist"
        );
        let verifier_tests = repo_root.join("scripts/test-verify-windows-installers.ps1");
        assert!(
            verifier_tests.is_file(),
            "Behavioral PowerShell safety test suite for the Windows verifier must exist"
        );
        assert!(
            workflow_active_lines.contains("./scripts/test-verify-windows-installers.ps1"),
            "release-windows.yml must run the behavioral verifier safety tests on Windows CI"
        );
        let ci_workflow = std::fs::read_to_string(repo_root.join(".github/workflows/ci.yml"))
            .expect("read ci.yml");
        assert!(
            ci_workflow.contains("./scripts/test-verify-windows-installers.ps1"),
            "ci.yml must run the behavioral verifier safety tests on Windows CI"
        );

        let changelog =
            std::fs::read_to_string(repo_root.join("CHANGELOG.md")).expect("read CHANGELOG.md");
        assert!(changelog.contains("## [0.1.0]"));

        let release_notes = std::fs::read_to_string(repo_root.join("docs/release-notes-v0.1.0.md"))
            .expect("read docs/release-notes-v0.1.0.md");
        assert!(release_notes.contains("FillJournal v0.1.0"));
        assert!(release_notes.contains("SHA256SUMS.txt"));
    }
}
