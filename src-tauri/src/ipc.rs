use std::path::Path;
use std::sync::Mutex;

use filljournal_calc::{CalculationOutput, Position, Trade, TradeReport};
use filljournal_import::{
    inspect_csv_source, CsvInspectOptions, CsvInspectResult, CsvMappingProfile, ImportError,
    ImportInput, ImportPreviewOptions, ImportPreviewResult, DEFAULT_MAX_CSV_BYTES,
    MAX_CONFIGURABLE_CSV_BYTES,
};
use filljournal_storage::{
    AccountRecord, BackupInspection, BackupRecord, BackupRestoreOptions, CreateAccountInput,
    CreateInstrumentInput, CreateTagInput, CsvExportQuery, CsvExportResult, ImportBatchRecord,
    ImportCommitResult, ImportConfirmationExpectation, InstrumentRecord, JournalInfo, JournalStore,
    NewFillInput, RenameTagInput, RestoreBackupResult, SaveImportMappingInput, SetTradeNoteInput,
    StorageError, StoredFill, StoredImportMapping, StoredTradeRisk, TagRecord, TradeAnnotations,
    TradeIdentity, TradeLogPage, TradeLogQuery, TradeNoteRecord, TradeReportQuery, TradeRiskAnchor,
    TradeRiskInput, TradeTagMutationInput, UndoImportBatchResult, UpdateAccountInput,
    UpdateInstrumentInput, DEFAULT_MAX_BACKUP_BYTES, MAX_CONFIGURABLE_BACKUP_BYTES,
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

/// CSV input source provided to `v1_preview_csv_import`.
///
/// The renderer must supply CSV content directly (for example from pasted text
/// or a user-selected file in the UI) and is never permitted to pass arbitrary
/// local filesystem paths to the backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum CsvPreviewSource {
    #[serde(rename_all = "camelCase")]
    InlineText { label: String, content: String },
    #[serde(rename_all = "camelCase")]
    InlineBytes { label: String, bytes_base64: String },
}

/// Declarative JSON column mapping reference provided to `v1_preview_csv_import`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CsvPreviewMapping {
    #[serde(rename_all = "camelCase")]
    ById { mapping_id: String },
    #[serde(rename_all = "camelCase")]
    InlineJson { mapping_json: String },
}

/// Request payload for `v1_inspect_csv_source`.
///
/// Uses the same renderer-supplied [`CsvPreviewSource`] (rejecting arbitrary
/// local filesystem paths) to inspect CSV headers and sample rows strictly in
/// memory before mapping or previewing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CsvInspectRequest {
    pub source: CsvPreviewSource,
    #[serde(default)]
    pub options: CsvInspectOptions,
}

/// Request payload for `v1_preview_csv_import`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CsvImportPreviewRequest {
    pub source: CsvPreviewSource,
    pub mapping: CsvPreviewMapping,
    #[serde(default)]
    pub options: ImportPreviewOptions,
}

/// Request payload for `v1_confirm_csv_import`.
///
/// Uses the same renderer-supplied [`CsvPreviewSource`] (rejecting arbitrary
/// local filesystem paths), mapping, and preview options as Phase 8 preview,
/// together with the preview's [`ImportConfirmationExpectation`] fingerprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CsvImportConfirmRequest {
    pub source: CsvPreviewSource,
    pub mapping: CsvPreviewMapping,
    #[serde(default)]
    pub options: ImportPreviewOptions,
    pub expectation: ImportConfirmationExpectation,
}

/// Backup source provided to `v1_inspect_backup` and `v1_restore_backup`.
///
/// The renderer may either supply bounded inline bytes read from a user-chosen
/// file in the UI, or reference an existing backend-managed backup by its safe
/// plain filename (`backupId`). Arbitrary host filesystem paths are strictly
/// rejected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum BackupSource {
    #[serde(rename_all = "camelCase")]
    InlineBytes { label: String, bytes_base64: String },
    #[serde(rename_all = "camelCase")]
    ManagedBackup { backup_id: String },
}

/// Optional parameters for `v1_create_backup`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateBackupRequest {
    #[serde(default)]
    pub include_bytes: bool,
}

/// Backup creation or download payload returned over versioned IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupDownloadPayload {
    pub backup: BackupRecord,
    pub bytes_base64: Option<String>,
}

/// Request payload for `v1_inspect_backup`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InspectBackupRequest {
    pub source: BackupSource,
    #[serde(default)]
    pub options: BackupRestoreOptions,
}

/// Request payload for `v1_restore_backup`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RestoreBackupRequest {
    pub source: BackupSource,
    #[serde(default)]
    pub options: BackupRestoreOptions,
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
        let data = op(&mut guard).map_err(IpcError::from)?;
        let schema_version = guard.schema_version();
        Ok(IpcResponse {
            api_version: IPC_API_VERSION,
            schema_version,
            data,
        })
    }

    /// Executes a read-only operation against an immutable [`JournalStore`]
    /// reference and wraps the result in a versioned [`IpcResponse`].
    pub fn with_store_readonly<T, F>(&self, op: F) -> Result<IpcResponse<T>, IpcError>
    where
        F: FnOnce(&JournalStore) -> Result<T, StorageError>,
    {
        let guard = self.store.lock().map_err(|_| IpcError {
            api_version: IPC_API_VERSION,
            code: "STORAGE_LOCK_POISONED".to_string(),
            message: "internal storage lock was poisoned".to_string(),
        })?;
        let schema_version = guard.schema_version();
        let data = op(&guard).map_err(IpcError::from)?;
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
    expected_identity: TradeIdentity,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store(|store| {
        let deleted = store.delete_trade_risk(&expected_identity)?;
        Ok(DeleteResult { deleted })
    })
}

pub fn handle_v1_delete_invalidated_trade_risk(
    state: &JournalState,
    expected_identity: TradeIdentity,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store(|store| {
        let deleted = store.delete_invalidated_trade_risk(&expected_identity)?;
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

pub fn handle_v1_query_trades(
    state: &JournalState,
    query: Option<TradeLogQuery>,
) -> Result<IpcResponse<TradeLogPage>, IpcError> {
    let effective = query.unwrap_or_default();
    state.with_store_readonly(|store| store.query_trades(&effective))
}

pub fn handle_v1_query_report(
    state: &JournalState,
    query: Option<TradeReportQuery>,
) -> Result<IpcResponse<TradeReport>, IpcError> {
    let effective = query.unwrap_or_default();
    state.with_store_readonly(|store| store.query_report(&effective))
}

pub fn handle_v1_get_trade(
    state: &JournalState,
    trade_id: String,
) -> Result<IpcResponse<Trade>, IpcError> {
    state.with_store_readonly(|store| {
        store
            .get_trade(&trade_id)?
            .ok_or_else(|| StorageError::TradeNotFound {
                trade_id,
                account_id: String::new(),
            })
    })
}

pub fn handle_v1_get_trade_by_anchor(
    state: &JournalState,
    anchor: TradeRiskAnchor,
) -> Result<IpcResponse<Trade>, IpcError> {
    state.with_store_readonly(|store| {
        store
            .get_trade_by_anchor(&anchor)?
            .ok_or_else(|| StorageError::TradeNotFound {
                trade_id: format!(
                    "{}:{}:{}",
                    anchor.account_id, anchor.contract, anchor.opening_fill_id
                ),
                account_id: anchor.account_id,
            })
    })
}

pub fn handle_v1_get_trade_by_identity(
    state: &JournalState,
    expected_identity: TradeIdentity,
) -> Result<IpcResponse<Trade>, IpcError> {
    state.with_store_readonly(|store| {
        store
            .get_trade_by_identity(&expected_identity)?
            .ok_or_else(|| StorageError::TradeNotFound {
                trade_id: format!(
                    "{}:{}:{}",
                    expected_identity.account_id,
                    expected_identity.contract,
                    expected_identity.opening_fill_id
                ),
                account_id: expected_identity.account_id,
            })
    })
}

pub fn handle_v1_list_positions(
    state: &JournalState,
    account_id: Option<String>,
) -> Result<IpcResponse<Vec<Position>>, IpcError> {
    state.with_store(|store| store.list_positions(account_id.as_deref()))
}

pub fn handle_v1_list_import_mappings(
    state: &JournalState,
) -> Result<IpcResponse<Vec<StoredImportMapping>>, IpcError> {
    state.with_store_readonly(|store| store.list_import_mappings())
}

pub fn handle_v1_save_import_mapping(
    state: &JournalState,
    input: SaveImportMappingInput,
) -> Result<IpcResponse<StoredImportMapping>, IpcError> {
    state.with_store(|store| store.save_import_mapping(&input))
}

pub fn handle_v1_delete_import_mapping(
    state: &JournalState,
    mapping_id: String,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store(|store| {
        let deleted = store.delete_import_mapping(&mapping_id)?;
        Ok(DeleteResult { deleted })
    })
}

fn decode_source_bytes(
    source: &CsvPreviewSource,
    max_file_bytes: Option<u64>,
) -> Result<Option<Vec<u8>>, IpcError> {
    let max_bytes = max_file_bytes.unwrap_or(DEFAULT_MAX_CSV_BYTES);
    if max_bytes == 0 || max_bytes > MAX_CONFIGURABLE_CSV_BYTES {
        return Err(IpcError::from(StorageError::Import(
            ImportError::InvalidSizeLimit {
                detail: format!(
                    "maxFileBytes ({max_bytes}) must be between 1 and {MAX_CONFIGURABLE_CSV_BYTES} bytes"
                ),
            },
        )));
    }
    match source {
        CsvPreviewSource::InlineText { .. } => Ok(None),
        CsvPreviewSource::InlineBytes { bytes_base64, .. } => {
            Ok(Some(decode_base64_bounded(bytes_base64, max_bytes)?))
        }
    }
}

pub fn handle_v1_inspect_csv_source(
    state: &JournalState,
    request: CsvInspectRequest,
) -> Result<IpcResponse<CsvInspectResult>, IpcError> {
    let owned_bytes = decode_source_bytes(&request.source, request.options.max_file_bytes)?;

    state.with_store_readonly(|_store| {
        let input = match &request.source {
            CsvPreviewSource::InlineText { label, content } => ImportInput::Bytes {
                label: label.as_str(),
                bytes: content.as_bytes(),
            },
            CsvPreviewSource::InlineBytes { label, .. } => ImportInput::Bytes {
                label: label.as_str(),
                bytes: owned_bytes.as_deref().unwrap_or(&[]),
            },
        };

        inspect_csv_source(input, &request.options).map_err(StorageError::from)
    })
}

pub fn handle_v1_preview_csv_import(
    state: &JournalState,
    request: CsvImportPreviewRequest,
) -> Result<IpcResponse<ImportPreviewResult>, IpcError> {
    let owned_bytes = decode_source_bytes(&request.source, request.options.max_file_bytes)?;

    state.with_store_readonly(|store| {
        let input = match &request.source {
            CsvPreviewSource::InlineText { label, content } => ImportInput::Bytes {
                label: label.as_str(),
                bytes: content.as_bytes(),
            },
            CsvPreviewSource::InlineBytes { label, .. } => ImportInput::Bytes {
                label: label.as_str(),
                bytes: owned_bytes.as_deref().unwrap_or(&[]),
            },
        };

        match &request.mapping {
            CsvPreviewMapping::ById { mapping_id } => {
                store.preview_csv_import_by_mapping_id(input, mapping_id, &request.options)
            }
            CsvPreviewMapping::InlineJson { mapping_json } => {
                let profile = CsvMappingProfile::from_json_str(mapping_json)?;
                store.preview_csv_import(input, &profile, &request.options)
            }
        }
    })
}

pub fn handle_v1_confirm_csv_import(
    state: &JournalState,
    request: CsvImportConfirmRequest,
) -> Result<IpcResponse<ImportCommitResult>, IpcError> {
    let owned_bytes = decode_source_bytes(&request.source, request.options.max_file_bytes)?;

    state.with_store(|store| {
        let input = match &request.source {
            CsvPreviewSource::InlineText { label, content } => ImportInput::Bytes {
                label: label.as_str(),
                bytes: content.as_bytes(),
            },
            CsvPreviewSource::InlineBytes { label, .. } => ImportInput::Bytes {
                label: label.as_str(),
                bytes: owned_bytes.as_deref().unwrap_or(&[]),
            },
        };

        match &request.mapping {
            CsvPreviewMapping::ById { mapping_id } => store.confirm_csv_import_by_mapping_id(
                input,
                mapping_id,
                &request.options,
                &request.expectation,
            ),
            CsvPreviewMapping::InlineJson { mapping_json } => {
                let profile = CsvMappingProfile::from_json_str(mapping_json)?;
                store.confirm_csv_import(input, &profile, &request.options, &request.expectation)
            }
        }
    })
}

pub fn handle_v1_list_import_batches(
    state: &JournalState,
    include_undone: Option<bool>,
) -> Result<IpcResponse<Vec<ImportBatchRecord>>, IpcError> {
    state.with_store_readonly(|store| store.list_import_batches(include_undone.unwrap_or(false)))
}

pub fn handle_v1_undo_import_batch(
    state: &JournalState,
    batch_id: String,
) -> Result<IpcResponse<UndoImportBatchResult>, IpcError> {
    state.with_store(|store| store.undo_import_batch(&batch_id))
}

pub fn handle_v1_list_tags(state: &JournalState) -> Result<IpcResponse<Vec<TagRecord>>, IpcError> {
    state.with_store_readonly(|store| store.list_tags())
}

pub fn handle_v1_create_tag(
    state: &JournalState,
    input: CreateTagInput,
) -> Result<IpcResponse<TagRecord>, IpcError> {
    state.with_store(|store| store.create_tag(&input))
}

pub fn handle_v1_rename_tag(
    state: &JournalState,
    input: RenameTagInput,
) -> Result<IpcResponse<TagRecord>, IpcError> {
    state.with_store(|store| store.rename_tag(&input))
}

pub fn handle_v1_delete_tag(
    state: &JournalState,
    tag_id: i64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store(|store| {
        let deleted = store.delete_tag(tag_id)?;
        Ok(DeleteResult { deleted })
    })
}

pub fn handle_v1_get_trade_annotations(
    state: &JournalState,
    expected_identity: TradeIdentity,
) -> Result<IpcResponse<TradeAnnotations>, IpcError> {
    state.with_store_readonly(|store| {
        store
            .get_trade_annotations(&expected_identity)?
            .ok_or_else(|| StorageError::TradeNotFound {
                trade_id: format!(
                    "{}:{}:{}",
                    expected_identity.account_id,
                    expected_identity.contract,
                    expected_identity.opening_fill_id
                ),
                account_id: expected_identity.account_id,
            })
    })
}

pub fn handle_v1_attach_trade_tag(
    state: &JournalState,
    input: TradeTagMutationInput,
) -> Result<IpcResponse<TradeAnnotations>, IpcError> {
    state.with_store(|store| store.attach_trade_tag(&input))
}

pub fn handle_v1_detach_trade_tag(
    state: &JournalState,
    input: TradeTagMutationInput,
) -> Result<IpcResponse<TradeAnnotations>, IpcError> {
    state.with_store(|store| store.detach_trade_tag(&input))
}

pub fn handle_v1_set_trade_note(
    state: &JournalState,
    input: SetTradeNoteInput,
) -> Result<IpcResponse<TradeNoteRecord>, IpcError> {
    state.with_store(|store| store.set_trade_note(&input))
}

pub fn handle_v1_delete_trade_note(
    state: &JournalState,
    expected_identity: TradeIdentity,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store(|store| {
        let deleted = store.delete_trade_note(&expected_identity)?;
        Ok(DeleteResult { deleted })
    })
}

pub fn handle_v1_list_backups(
    state: &JournalState,
) -> Result<IpcResponse<Vec<BackupRecord>>, IpcError> {
    state.with_store_readonly(|store| store.list_managed_backups())
}

pub fn handle_v1_create_backup(
    state: &JournalState,
    request: Option<CreateBackupRequest>,
) -> Result<IpcResponse<BackupDownloadPayload>, IpcError> {
    let include_bytes = request.map(|req| req.include_bytes).unwrap_or(false);
    state.with_store_readonly(|store| {
        if include_bytes {
            let artifact = store.create_managed_backup_with_bytes(None)?;
            Ok(BackupDownloadPayload {
                backup: artifact.backup,
                bytes_base64: Some(encode_base64(&artifact.bytes)),
            })
        } else {
            let backup = store.create_managed_backup()?;
            Ok(BackupDownloadPayload {
                backup,
                bytes_base64: None,
            })
        }
    })
}

pub fn handle_v1_download_backup(
    state: &JournalState,
    backup_id: String,
) -> Result<IpcResponse<BackupDownloadPayload>, IpcError> {
    state.with_store_readonly(|store| {
        let artifact = store.read_managed_backup_bytes(&backup_id, None)?;
        Ok(BackupDownloadPayload {
            backup: artifact.backup,
            bytes_base64: Some(encode_base64(&artifact.bytes)),
        })
    })
}

fn decode_backup_source_bytes(
    source: &BackupSource,
    max_file_bytes: Option<u64>,
) -> Result<Option<Vec<u8>>, IpcError> {
    match source {
        BackupSource::ManagedBackup { .. } => {
            if let Some(limit) = max_file_bytes {
                if limit == 0 || limit > MAX_CONFIGURABLE_BACKUP_BYTES {
                    return Err(IpcError::from(StorageError::InvalidBackupSizeLimit {
                        detail: format!(
                            "maxFileBytes ({limit}) must be between 1 and {MAX_CONFIGURABLE_BACKUP_BYTES} bytes"
                        ),
                    }));
                }
            }
            Ok(None)
        }
        BackupSource::InlineBytes { bytes_base64, .. } => {
            let max_bytes = max_file_bytes.unwrap_or(DEFAULT_MAX_BACKUP_BYTES);
            Ok(Some(decode_backup_base64_bounded(bytes_base64, max_bytes)?))
        }
    }
}

pub fn handle_v1_inspect_backup(
    state: &JournalState,
    request: InspectBackupRequest,
) -> Result<IpcResponse<BackupInspection>, IpcError> {
    let owned_bytes = decode_backup_source_bytes(&request.source, request.options.max_file_bytes)?;
    state.with_store_readonly(|store| match &request.source {
        BackupSource::InlineBytes { label, .. } => store.inspect_backup_bytes(
            label,
            owned_bytes.as_deref().unwrap_or(&[]),
            &request.options,
        ),
        BackupSource::ManagedBackup { backup_id } => {
            store.inspect_managed_backup(backup_id, &request.options)
        }
    })
}

pub fn handle_v1_restore_backup(
    state: &JournalState,
    request: RestoreBackupRequest,
) -> Result<IpcResponse<RestoreBackupResult>, IpcError> {
    let owned_bytes = decode_backup_source_bytes(&request.source, request.options.max_file_bytes)?;
    state.with_store(|store| match &request.source {
        BackupSource::InlineBytes { label, .. } => store.restore_from_bytes(
            label,
            owned_bytes.as_deref().unwrap_or(&[]),
            &request.options,
        ),
        BackupSource::ManagedBackup { backup_id } => {
            store.restore_managed_backup(backup_id, &request.options)
        }
    })
}

pub fn handle_v1_export_csv(
    state: &JournalState,
    query: Option<CsvExportQuery>,
) -> Result<IpcResponse<CsvExportResult>, IpcError> {
    let effective = query.unwrap_or_default();
    state.with_store_readonly(|store| store.export_csv(&effective))
}

fn decode_backup_base64_bounded(input: &str, max_bytes: u64) -> Result<Vec<u8>, IpcError> {
    if max_bytes == 0 || max_bytes > MAX_CONFIGURABLE_BACKUP_BYTES {
        return Err(IpcError::from(StorageError::InvalidBackupSizeLimit {
            detail: format!(
                "maxFileBytes ({max_bytes}) must be between 1 and {MAX_CONFIGURABLE_BACKUP_BYTES} bytes"
            ),
        }));
    }
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let bytes = input.as_bytes();
    let max_b64_len = max_bytes.div_ceil(3).saturating_mul(4);
    if (bytes.len() as u64) > max_b64_len {
        let est_decoded = ((bytes.len() as u64) / 4).saturating_mul(3);
        return Err(IpcError::from(StorageError::BackupFileTooLarge {
            actual_bytes: est_decoded.max(max_bytes.saturating_add(1)),
            max_bytes,
        }));
    }
    if bytes.len() % 4 != 0 {
        return Err(IpcError {
            api_version: IPC_API_VERSION,
            code: "INVALID_BASE64".to_string(),
            message: "inlineBytes payload has invalid base64 length".to_string(),
        });
    }
    let pad = if bytes.ends_with(b"==") {
        2
    } else if bytes.ends_with(b"=") {
        1
    } else {
        0
    };
    let decoded_len = (bytes.len() / 4) * 3 - pad;
    if (decoded_len as u64) > max_bytes {
        return Err(IpcError::from(StorageError::BackupFileTooLarge {
            actual_bytes: decoded_len as u64,
            max_bytes,
        }));
    }
    decode_base64_chunks(bytes, decoded_len)
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };

        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if i + 1 < input.len() {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < input.len() {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

fn decode_base64_chunks(bytes: &[u8], decoded_len: usize) -> Result<Vec<u8>, IpcError> {
    let mut out = Vec::with_capacity(decoded_len);
    let mut i = 0;
    while i < bytes.len() {
        let is_last = i + 4 == bytes.len();
        let a = decode_b64_char(bytes[i])?;
        let b = decode_b64_char(bytes[i + 1])?;
        let c_byte = bytes[i + 2];
        let d_byte = bytes[i + 3];
        if c_byte == b'=' {
            if !is_last || d_byte != b'=' || (b & 0x0f) != 0 {
                return Err(invalid_base64_error());
            }
            out.push((a << 2) | (b >> 4));
        } else if d_byte == b'=' {
            if !is_last {
                return Err(invalid_base64_error());
            }
            let c = decode_b64_char(c_byte)?;
            if (c & 0x03) != 0 {
                return Err(invalid_base64_error());
            }
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        } else {
            let c = decode_b64_char(c_byte)?;
            let d = decode_b64_char(d_byte)?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
            out.push((c << 6) | d);
        }
        i += 4;
    }
    Ok(out)
}

fn decode_base64_bounded(input: &str, max_bytes: u64) -> Result<Vec<u8>, IpcError> {
    if max_bytes == 0 {
        return Err(IpcError::from(StorageError::Import(
            ImportError::InvalidOption {
                field: "maxFileBytes",
                detail: "maxFileBytes must be greater than zero".to_string(),
            },
        )));
    }
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let bytes = input.as_bytes();
    if bytes.len() % 4 != 0 {
        return Err(IpcError {
            api_version: IPC_API_VERSION,
            code: "INVALID_BASE64".to_string(),
            message: "inlineBytes payload has invalid base64 length".to_string(),
        });
    }
    let pad = if bytes.ends_with(b"==") {
        2
    } else if bytes.ends_with(b"=") {
        1
    } else {
        0
    };
    let decoded_len = (bytes.len() / 4) * 3 - pad;
    if (decoded_len as u64) > max_bytes {
        return Err(IpcError::from(StorageError::Import(
            ImportError::FileTooLarge {
                actual_bytes: decoded_len as u64,
                max_bytes,
            },
        )));
    }

    decode_base64_chunks(bytes, decoded_len)
}

fn decode_b64_char(b: u8) -> Result<u8, IpcError> {
    match b {
        b'A'..=b'Z' => Ok(b - b'A'),
        b'a'..=b'z' => Ok(b - b'a' + 26),
        b'0'..=b'9' => Ok(b - b'0' + 52),
        b'+' => Ok(62),
        b'/' => Ok(63),
        _ => Err(invalid_base64_error()),
    }
}

fn invalid_base64_error() -> IpcError {
    IpcError {
        api_version: IPC_API_VERSION,
        code: "INVALID_BASE64".to_string(),
        message: "inlineBytes payload is not valid base64".to_string(),
    }
}
