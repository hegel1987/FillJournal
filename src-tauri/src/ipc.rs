use std::path::Path;
use std::sync::Mutex;

use filljournal_calc::{CalculationOutput, Position, Trade};
use filljournal_storage::{
    AccountRecord, CreateAccountInput, CreateInstrumentInput, InstrumentRecord, JournalInfo,
    JournalStore, NewFillInput, StorageError, StoredFill, StoredTradeRisk, TradeRiskAnchor,
    TradeRiskInput, UpdateAccountInput, UpdateInstrumentInput,
};
use serde::{Deserialize, Serialize};

/// Active version of FillJournal's Tauri IPC command interface.
pub const IPC_API_VERSION: u32 = 1;

/// Versioned success envelope returned by all `v1_*` Tauri commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcResponse<T> {
    pub api_version: u32,
    pub schema_version: u32,
    pub data: T,
}

/// Versioned structured error payload returned by all `v1_*` Tauri commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcError {
    pub api_version: u32,
    pub code: String,
    pub message: String,
}

impl From<StorageError> for IpcError {
    fn from(err: StorageError) -> Self {
        Self {
            api_version: IPC_API_VERSION,
            code: err.code().to_string(),
            message: err.to_string(),
        }
    }
}

/// Confirmation payload returned by delete commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteResult {
    pub deleted: bool,
}

/// Thread-safe Tauri-managed state holding the local SQLite [`JournalStore`].
pub struct JournalState {
    store: Mutex<JournalStore>,
}

impl JournalState {
    /// Opens or initializes a local SQLite journal at `path`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let store = JournalStore::open(path)?;
        Ok(Self {
            store: Mutex::new(store),
        })
    }

    /// Executes an operation against the underlying [`JournalStore`] and wraps
    /// the result in a versioned [`IpcResponse`].
    pub fn with_store<T, F>(&self, op: F) -> Result<IpcResponse<T>, IpcError>
    where
        F: FnOnce(&mut JournalStore) -> Result<T, StorageError>,
    {
        let mut guard = self.store.lock().map_err(|_| IpcError {
            api_version: IPC_API_VERSION,
            code: "STORAGE_LOCK_POISONED".to_string(),
            message: "internal storage lock was poisoned".to_string(),
        })?;
        let schema_version = guard.schema_version();
        let data = op(&mut guard).map_err(IpcError::from)?;
        Ok(IpcResponse {
            api_version: IPC_API_VERSION,
            schema_version,
            data,
        })
    }
}

pub fn handle_v1_get_journal_info(
    state: &JournalState,
) -> Result<IpcResponse<JournalInfo>, IpcError> {
    state.with_store(|store| store.journal_info())
}

pub fn handle_v1_list_accounts(
    state: &JournalState,
    include_archived: Option<bool>,
) -> Result<IpcResponse<Vec<AccountRecord>>, IpcError> {
    state.with_store(|store| store.list_accounts(include_archived.unwrap_or(false)))
}

pub fn handle_v1_create_account(
    state: &JournalState,
    input: CreateAccountInput,
) -> Result<IpcResponse<AccountRecord>, IpcError> {
    state.with_store(|store| store.create_account(&input))
}

pub fn handle_v1_update_account(
    state: &JournalState,
    input: UpdateAccountInput,
) -> Result<IpcResponse<AccountRecord>, IpcError> {
    state.with_store(|store| store.update_account(&input))
}

pub fn handle_v1_set_account_archived(
    state: &JournalState,
    account_id: String,
    archived: bool,
) -> Result<IpcResponse<AccountRecord>, IpcError> {
    state.with_store(|store| store.set_account_archived(&account_id, archived))
}

pub fn handle_v1_delete_account(
    state: &JournalState,
    account_id: String,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store(|store| {
        let deleted = store.delete_account(&account_id)?;
        Ok(DeleteResult { deleted })
    })
}

pub fn handle_v1_list_instruments(
    state: &JournalState,
) -> Result<IpcResponse<Vec<InstrumentRecord>>, IpcError> {
    state.with_store(|store| store.list_instruments())
}

pub fn handle_v1_create_instrument(
    state: &JournalState,
    input: CreateInstrumentInput,
) -> Result<IpcResponse<InstrumentRecord>, IpcError> {
    state.with_store(|store| store.create_instrument(&input))
}

pub fn handle_v1_update_instrument(
    state: &JournalState,
    input: UpdateInstrumentInput,
) -> Result<IpcResponse<InstrumentRecord>, IpcError> {
    state.with_store(|store| store.update_instrument(&input))
}

pub fn handle_v1_delete_instrument(
    state: &JournalState,
    symbol: String,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store(|store| {
        let deleted = store.delete_instrument(&symbol)?;
        Ok(DeleteResult { deleted })
    })
}

pub fn handle_v1_list_fills(
    state: &JournalState,
    account_id: Option<String>,
    contract: Option<String>,
) -> Result<IpcResponse<Vec<StoredFill>>, IpcError> {
    state.with_store(|store| store.list_fills(account_id.as_deref(), contract.as_deref()))
}

pub fn handle_v1_record_fill(
    state: &JournalState,
    input: NewFillInput,
) -> Result<IpcResponse<StoredFill>, IpcError> {
    state.with_store(|store| store.insert_fill(&input))
}

pub fn handle_v1_record_fills(
    state: &JournalState,
    inputs: Vec<NewFillInput>,
) -> Result<IpcResponse<Vec<StoredFill>>, IpcError> {
    state.with_store(|store| store.insert_fills(&inputs))
}

pub fn handle_v1_delete_fill(
    state: &JournalState,
    fill_row_id: i64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store(|store| {
        let deleted = store.delete_fill(fill_row_id)?;
        Ok(DeleteResult { deleted })
    })
}

pub fn handle_v1_list_trade_risks(
    state: &JournalState,
    account_id: Option<String>,
) -> Result<IpcResponse<Vec<StoredTradeRisk>>, IpcError> {
    state.with_store(|store| store.list_trade_risks(account_id.as_deref()))
}

pub fn handle_v1_set_trade_risk(
    state: &JournalState,
    input: TradeRiskInput,
) -> Result<IpcResponse<StoredTradeRisk>, IpcError> {
    state.with_store(|store| store.upsert_trade_risk(&input))
}

pub fn handle_v1_delete_trade_risk(
    state: &JournalState,
    anchor: TradeRiskAnchor,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store(|store| {
        let deleted = store.delete_trade_risk(&anchor)?;
        Ok(DeleteResult { deleted })
    })
}

pub fn handle_v1_recalculate_trades(
    state: &JournalState,
    account_id: Option<String>,
) -> Result<IpcResponse<CalculationOutput>, IpcError> {
    state.with_store(|store| match account_id.as_deref() {
        Some(id) => store.recalculate_account(id),
        None => store.recalculate_all(),
    })
}

pub fn handle_v1_list_trades(
    state: &JournalState,
    account_id: Option<String>,
) -> Result<IpcResponse<Vec<Trade>>, IpcError> {
    state.with_store(|store| store.list_trades(account_id.as_deref()))
}

pub fn handle_v1_list_positions(
    state: &JournalState,
    account_id: Option<String>,
) -> Result<IpcResponse<Vec<Position>>, IpcError> {
    state.with_store(|store| store.list_positions(account_id.as_deref()))
}
