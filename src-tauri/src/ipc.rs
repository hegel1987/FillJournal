use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use filljournal_calc::{CalculationOutput, Position, Trade, TradeReport};
use filljournal_import::{
    inspect_csv_source, CsvInspectOptions, CsvInspectResult, CsvMappingProfile, ImportError,
    ImportInput, ImportPreviewOptions, ImportPreviewResult, DEFAULT_MAX_CSV_BYTES,
    MAX_CONFIGURABLE_CSV_BYTES,
};
use filljournal_storage::{
    demo_status_from_open_demo_store, empty_demo_status, execute_demo_auxiliary_cleanup,
    execute_demo_database_cleanup, inspect_inactive_demo_status, preflight_remove_demo_workspace,
    remove_demo_workspace, resolve_demo_db_path, seed_demo_store, verify_demo_workspace_isolated,
    AccountRecord, BackupInspection, BackupRecord, BackupRestoreOptions, CreateAccountInput,
    CreateInstrumentInput, CreateTagInput, CsvExportQuery, CsvExportResult, DemoModeStatus,
    DemoModeTransitionResult, ImportBatchRecord, ImportCommitResult, ImportConfirmationExpectation,
    InstrumentRecord, JournalInfo, JournalStore, NewFillInput, RemoveDemoDataResult,
    RenameTagInput, RestoreBackupResult, SaveImportMappingInput, SetTradeNoteInput, StorageError,
    StoredFill, StoredImportMapping, StoredTradeRisk, TagRecord, TradeAnnotations, TradeIdentity,
    TradeLogPage, TradeLogQuery, TradeNoteRecord, TradeReportQuery, TradeRiskAnchor,
    TradeRiskInput, TradeTagMutationInput, UndoImportBatchResult, UpdateAccountInput,
    UpdateInstrumentInput, WorkspaceMode, CURRENT_SCHEMA_VERSION, DEFAULT_DEMO_SEED,
    DEFAULT_MAX_BACKUP_BYTES, MAX_CONFIGURABLE_BACKUP_BYTES,
};
use serde::{Deserialize, Serialize};

/// Active version of FillJournal's Tauri IPC command interface.
pub const IPC_API_VERSION: u32 = 1;

/// Starting workspace epoch assigned when [`JournalState`] opens the initial
/// personal journal. Increases strictly on every journal switch.
pub const INITIAL_WORKSPACE_EPOCH: u64 = 1;

/// Stable non-path identifier for the user's personal journal workspace.
pub const USER_WORKSPACE_ID: &str = "user";

/// Stable non-path identifier for the isolated Demo Mode workspace.
pub const DEMO_WORKSPACE_ID: &str = "demo";

fn workspace_id_for_mode(mode: WorkspaceMode) -> &'static str {
    match mode {
        WorkspaceMode::User => USER_WORKSPACE_ID,
        WorkspaceMode::Demo => DEMO_WORKSPACE_ID,
    }
}

/// Versioned success envelope returned by all `v1_*` Tauri commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcResponse<T> {
    pub api_version: u32,
    pub schema_version: u32,
    pub workspace_id: String,
    pub workspace_epoch: u64,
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

/// Optional parameters for `v1_enter_demo_mode` and `v1_reset_demo_mode`.
///
/// The renderer cannot pass filesystem paths; the backend derives the isolated
/// demo database strictly inside the application's data directory.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnterDemoModeRequest {
    #[serde(default)]
    pub seed: Option<u64>,
}

struct JournalStateInner {
    user_db_path: PathBuf,
    demo_db_path: PathBuf,
    active_mode: WorkspaceMode,
    workspace_id: String,
    workspace_epoch: u64,
    demo_seed: u64,
    store: Option<JournalStore>,
}

impl JournalStateInner {
    fn active_store(&self) -> Result<&JournalStore, IpcError> {
        self.store.as_ref().ok_or_else(|| IpcError {
            api_version: IPC_API_VERSION,
            code: "STORAGE_UNAVAILABLE".to_string(),
            message: "active journal store handle is unavailable".to_string(),
        })
    }

    fn active_store_mut(&mut self) -> Result<&mut JournalStore, IpcError> {
        self.store.as_mut().ok_or_else(|| IpcError {
            api_version: IPC_API_VERSION,
            code: "STORAGE_UNAVAILABLE".to_string(),
            message: "active journal store handle is unavailable".to_string(),
        })
    }

    /// Rejects any writing IPC request whose expected epoch does not match the
    /// currently active journal's epoch. Must be called under the same mutex
    /// lock as the mutation so no workspace switch can interleave.
    fn verify_workspace_epoch(&self, expected_epoch: u64) -> Result<(), IpcError> {
        if expected_epoch != self.workspace_epoch {
            return Err(IpcError {
                api_version: IPC_API_VERSION,
                code: "WORKSPACE_EPOCH_MISMATCH".to_string(),
                message: format!(
                    "active journal workspace changed (expected epoch {expected_epoch}, active epoch {}, active workspace '{}'); write rejected",
                    self.workspace_epoch, self.workspace_id
                ),
            });
        }
        Ok(())
    }

    /// Atomically publishes a newly validated workspace store and advances the
    /// workspace epoch under the active mutex lock.
    fn publish_workspace(&mut self, mode: WorkspaceMode, demo_seed: u64, store: JournalStore) {
        self.demo_seed = demo_seed;
        self.active_mode = mode;
        self.workspace_id = workspace_id_for_mode(mode).to_string();
        self.workspace_epoch = self.workspace_epoch.saturating_add(1);
        self.store = Some(store);
    }

    fn wrap_response<T>(&self, schema_version: u32, data: T) -> IpcResponse<T> {
        IpcResponse {
            api_version: IPC_API_VERSION,
            schema_version,
            workspace_id: self.workspace_id.clone(),
            workspace_epoch: self.workspace_epoch,
            data,
        }
    }

    /// Best-effort reopen of the demo store after a failed demo mutation while
    /// staying strictly on [`WorkspaceMode::Demo`]. Never falls back to the
    /// user's personal journal so a failed demo transition can never redirect
    /// demo writes into personal data.
    fn try_reopen_demo_store_if_isolated(&mut self) {
        if self.active_mode == WorkspaceMode::Demo
            && self.store.is_none()
            && self.demo_db_path.exists()
            && verify_demo_workspace_isolated(&self.user_db_path).is_ok()
        {
            if let Ok(reopened) = JournalStore::open(&self.demo_db_path) {
                if reopened.journal_info().is_ok() {
                    self.store = Some(reopened);
                }
            }
        }
    }
}

/// Thread-safe Tauri-managed state holding the active local SQLite
/// [`JournalStore`] and isolated demo workspace coordination.
pub struct JournalState {
    inner: Mutex<JournalStateInner>,
}

impl JournalState {
    /// Opens or initializes a local SQLite journal at `path`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let user_db_path = path.as_ref().to_path_buf();
        let demo_db_path = resolve_demo_db_path(&user_db_path);
        let store = JournalStore::open(&user_db_path)?;
        Ok(Self {
            inner: Mutex::new(JournalStateInner {
                user_db_path,
                demo_db_path,
                active_mode: WorkspaceMode::User,
                workspace_id: USER_WORKSPACE_ID.to_string(),
                workspace_epoch: INITIAL_WORKSPACE_EPOCH,
                demo_seed: DEFAULT_DEMO_SEED,
                store: Some(store),
            }),
        })
    }

    /// Returns the identifier of the currently active workspace (`"user"` or `"demo"`).
    pub fn active_workspace_id(&self) -> Result<String, IpcError> {
        let guard = self.lock_inner()?;
        Ok(guard.workspace_id.clone())
    }

    /// Returns the monotonically increasing epoch of the currently active workspace.
    pub fn active_workspace_epoch(&self) -> Result<u64, IpcError> {
        let guard = self.lock_inner()?;
        Ok(guard.workspace_epoch)
    }

    fn lock_inner(&self) -> Result<std::sync::MutexGuard<'_, JournalStateInner>, IpcError> {
        self.inner.lock().map_err(|_| IpcError {
            api_version: IPC_API_VERSION,
            code: "STORAGE_LOCK_POISONED".to_string(),
            message: "internal storage lock was poisoned".to_string(),
        })
    }

    /// Verifies `expected_workspace_epoch` and executes a mutating operation
    /// against the underlying [`JournalStore`] under the exact same mutex lock,
    /// wrapping the result in a versioned [`IpcResponse`].
    pub fn with_store_for_epoch<T, F>(
        &self,
        expected_workspace_epoch: u64,
        op: F,
    ) -> Result<IpcResponse<T>, IpcError>
    where
        F: FnOnce(&mut JournalStore) -> Result<T, StorageError>,
    {
        let mut guard = self.lock_inner()?;
        guard.verify_workspace_epoch(expected_workspace_epoch)?;
        let store = guard.active_store_mut()?;
        let data = op(store).map_err(IpcError::from)?;
        let schema_version = store.schema_version();
        Ok(guard.wrap_response(schema_version, data))
    }

    /// Executes a read-only operation against an immutable [`JournalStore`]
    /// reference and wraps the result in a versioned [`IpcResponse`] tagged
    /// with the active workspace identifier and epoch under the same lock.
    pub fn with_store_readonly<T, F>(&self, op: F) -> Result<IpcResponse<T>, IpcError>
    where
        F: FnOnce(&JournalStore) -> Result<T, StorageError>,
    {
        let guard = self.lock_inner()?;
        let store = guard.active_store()?;
        let schema_version = store.schema_version();
        let data = op(store).map_err(IpcError::from)?;
        Ok(guard.wrap_response(schema_version, data))
    }
}

pub fn handle_v1_get_demo_status(
    state: &JournalState,
) -> Result<IpcResponse<DemoModeStatus>, IpcError> {
    let guard = state.lock_inner()?;
    match guard.active_mode {
        WorkspaceMode::Demo => {
            if let Some(active_store) = guard.store.as_ref() {
                let schema_version = active_store.schema_version();
                let status = demo_status_from_open_demo_store(
                    active_store,
                    WorkspaceMode::Demo,
                    guard.demo_seed,
                )
                .map_err(IpcError::from)?;
                Ok(guard.wrap_response(schema_version, status))
            } else {
                Ok(guard.wrap_response(
                    CURRENT_SCHEMA_VERSION,
                    empty_demo_status(WorkspaceMode::Demo, guard.demo_seed),
                ))
            }
        }
        WorkspaceMode::User => {
            let active_store = guard.active_store()?;
            let schema_version = active_store.schema_version();
            let status = inspect_inactive_demo_status(&guard.user_db_path, guard.demo_seed)
                .map_err(IpcError::from)?;
            Ok(guard.wrap_response(schema_version, status))
        }
    }
}

pub fn handle_v1_enter_demo_mode(
    state: &JournalState,
    request: Option<EnterDemoModeRequest>,
) -> Result<IpcResponse<DemoModeTransitionResult>, IpcError> {
    let mut guard = state.lock_inner()?;
    let requested_seed = request.and_then(|req| req.seed).unwrap_or(guard.demo_seed);

    // Always verify strict filesystem isolation before opening or inspecting the
    // demo database (rejects symlinks, directory aliases, junctions, and hard links
    // pointing to the personal journal or personal backups).
    verify_demo_workspace_isolated(&guard.user_db_path).map_err(IpcError::from)?;

    if guard.active_mode == WorkspaceMode::Demo {
        if let Some(active_store) = guard.store.as_ref() {
            let schema_version = active_store.schema_version();
            let status = demo_status_from_open_demo_store(
                active_store,
                WorkspaceMode::Demo,
                guard.demo_seed,
            )
            .map_err(IpcError::from)?;
            let journal_info = active_store.journal_info().map_err(IpcError::from)?;
            return Ok(guard.wrap_response(
                schema_version,
                DemoModeTransitionResult {
                    status,
                    journal_info,
                    seeded_fresh: false,
                },
            ));
        }
    }

    let existed_non_empty = match fs::symlink_metadata(&guard.demo_db_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(IpcError::from(StorageError::Validation {
                    field: "demo_database",
                    detail: "demo database path must not be a symlink".to_string(),
                }));
            }
            meta.is_file() && meta.len() > 0
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(err) => return Err(IpcError::from(StorageError::Io(err))),
    };

    let mut demo_store = JournalStore::open(&guard.demo_db_path).map_err(IpcError::from)?;
    // Re-verify isolation after opening/creating the demo database file so no
    // alias or hard link can ever point to the personal journal.
    if let Err(err) = verify_demo_workspace_isolated(&guard.user_db_path) {
        drop(demo_store);
        return Err(IpcError::from(err));
    }

    let initial_info = demo_store.journal_info().map_err(IpcError::from)?;
    let mut seeded_fresh = false;

    if !existed_non_empty
        && initial_info.account_count == 0
        && initial_info.instrument_count == 0
        && initial_info.fill_count == 0
    {
        if let Err(err) = seed_demo_store(&mut demo_store, requested_seed) {
            drop(demo_store);
            let _ = remove_demo_workspace(&guard.user_db_path);
            return Err(IpcError::from(err));
        }
        seeded_fresh = true;
    }

    let schema_version = demo_store.schema_version();
    let status = demo_status_from_open_demo_store(&demo_store, WorkspaceMode::Demo, requested_seed)
        .map_err(IpcError::from)?;
    let journal_info = demo_store.journal_info().map_err(IpcError::from)?;

    guard.publish_workspace(WorkspaceMode::Demo, status.demo_seed, demo_store);

    Ok(guard.wrap_response(
        schema_version,
        DemoModeTransitionResult {
            status,
            journal_info,
            seeded_fresh,
        },
    ))
}

pub fn handle_v1_exit_demo_mode(
    state: &JournalState,
) -> Result<IpcResponse<DemoModeTransitionResult>, IpcError> {
    let mut guard = state.lock_inner()?;

    if guard.active_mode == WorkspaceMode::User {
        let active_store = guard.active_store()?;
        let schema_version = active_store.schema_version();
        let journal_info = active_store.journal_info().map_err(IpcError::from)?;
        let status = inspect_inactive_demo_status(&guard.user_db_path, guard.demo_seed)
            .map_err(IpcError::from)?;
        return Ok(guard.wrap_response(
            schema_version,
            DemoModeTransitionResult {
                status,
                journal_info,
                seeded_fresh: false,
            },
        ));
    }

    let demo_status = if let Some(active_demo) = guard.store.as_ref() {
        demo_status_from_open_demo_store(active_demo, WorkspaceMode::User, guard.demo_seed)
            .map_err(IpcError::from)?
    } else {
        inspect_inactive_demo_status(&guard.user_db_path, guard.demo_seed)
            .unwrap_or_else(|_| empty_demo_status(WorkspaceMode::User, guard.demo_seed))
    };
    let user_store = JournalStore::open(&guard.user_db_path).map_err(IpcError::from)?;
    let schema_version = user_store.schema_version();
    let journal_info = user_store.journal_info().map_err(IpcError::from)?;

    // Publish the workspace switch only after every fallible step (including
    // opening and querying the personal store) has succeeded.
    guard.publish_workspace(WorkspaceMode::User, demo_status.demo_seed, user_store);

    Ok(guard.wrap_response(
        schema_version,
        DemoModeTransitionResult {
            status: demo_status,
            journal_info,
            seeded_fresh: false,
        },
    ))
}

pub fn handle_v1_reset_demo_mode(
    state: &JournalState,
    request: Option<EnterDemoModeRequest>,
) -> Result<IpcResponse<DemoModeTransitionResult>, IpcError> {
    let mut guard = state.lock_inner()?;
    let seed = request
        .and_then(|req| req.seed)
        .unwrap_or(DEFAULT_DEMO_SEED);

    // Phase 1: Validate full isolation, symlinks, staging contents, and
    // application_id BEFORE dropping any handle or deleting any file.
    let cleanup_plan =
        preflight_remove_demo_workspace(&guard.user_db_path).map_err(IpcError::from)?;

    // Phase 2: Remove verified staging dirs and demo backups while the active
    // store handle and main demo DB are still intact.
    if let Some(plan) = &cleanup_plan {
        execute_demo_auxiliary_cleanup(plan).map_err(IpcError::from)?;
    }

    // Phase 3: Release any open demo SQLite handle before unlinking the main
    // demo database (required on Windows), then re-create and seed fresh demo data.
    // On failure, never silently switch from Demo to the user's personal journal.
    let was_demo = guard.active_mode == WorkspaceMode::Demo;
    if was_demo {
        guard.store = None;
    }

    if let Some(plan) = &cleanup_plan {
        if let Err(err) = execute_demo_database_cleanup(plan) {
            if was_demo {
                guard.try_reopen_demo_store_if_isolated();
            }
            return Err(IpcError::from(err));
        }
    }

    if let Err(err) = verify_demo_workspace_isolated(&guard.user_db_path) {
        if was_demo {
            guard.try_reopen_demo_store_if_isolated();
        }
        return Err(IpcError::from(err));
    }

    let mut demo_store = match JournalStore::open(&guard.demo_db_path) {
        Ok(store) => store,
        Err(err) => {
            if was_demo {
                guard.try_reopen_demo_store_if_isolated();
            }
            return Err(IpcError::from(err));
        }
    };

    if let Err(err) = verify_demo_workspace_isolated(&guard.user_db_path) {
        drop(demo_store);
        return Err(IpcError::from(err));
    }

    if let Err(err) = seed_demo_store(&mut demo_store, seed) {
        drop(demo_store);
        let _ = remove_demo_workspace(&guard.user_db_path);
        return Err(IpcError::from(err));
    }

    let schema_version = demo_store.schema_version();
    let status = match demo_status_from_open_demo_store(&demo_store, WorkspaceMode::Demo, seed) {
        Ok(status) => status,
        Err(err) => {
            drop(demo_store);
            return Err(IpcError::from(err));
        }
    };
    let journal_info = match demo_store.journal_info() {
        Ok(info) => info,
        Err(err) => {
            drop(demo_store);
            return Err(IpcError::from(err));
        }
    };

    guard.publish_workspace(WorkspaceMode::Demo, status.demo_seed, demo_store);

    Ok(guard.wrap_response(
        schema_version,
        DemoModeTransitionResult {
            status,
            journal_info,
            seeded_fresh: true,
        },
    ))
}

pub fn handle_v1_remove_demo_data(
    state: &JournalState,
) -> Result<IpcResponse<RemoveDemoDataResult>, IpcError> {
    let mut guard = state.lock_inner()?;

    // Phase 1: Validate full isolation, symlinks, staging contents, and
    // application_id BEFORE dropping the demo handle, switching workspaces,
    // or deleting any file.
    let cleanup_plan =
        preflight_remove_demo_workspace(&guard.user_db_path).map_err(IpcError::from)?;

    let was_demo = guard.active_mode == WorkspaceMode::Demo;

    // Phase 1b: Open and validate the target personal store (including reading
    // journal_info) BEFORE deleting any demo files or mutating workspace state.
    // If the personal store cannot be opened or queried (for example, missing
    // schema tables), abort immediately so the backend stays cleanly on the
    // previous workspace and no demo data is lost.
    let prepared_user_store = if was_demo {
        let user_store = JournalStore::open(&guard.user_db_path).map_err(IpcError::from)?;
        let _ = user_store.journal_info().map_err(IpcError::from)?;
        Some(user_store)
    } else {
        let active_store = guard.active_store()?;
        let _ = active_store.journal_info().map_err(IpcError::from)?;
        None
    };

    // Phase 2: Remove verified staging dirs and demo backups while the active
    // store handle and main demo DB are still intact.
    let removed_demo_backups = if let Some(plan) = &cleanup_plan {
        execute_demo_auxiliary_cleanup(plan).map_err(IpcError::from)?
    } else {
        0
    };

    // Phase 3: Drop demo handle only after preflight, target validation, and
    // auxiliary cleanup succeeded, then unlink the demo database.
    if was_demo {
        guard.store = None;
    }

    let removed_demo_database = if let Some(plan) = &cleanup_plan {
        match execute_demo_database_cleanup(plan) {
            Ok(removed) => removed,
            Err(err) => {
                drop(prepared_user_store);
                if was_demo {
                    guard.try_reopen_demo_store_if_isolated();
                }
                return Err(IpcError::from(err));
            }
        }
    } else {
        false
    };

    // Phase 4: Complete every remaining fallible step (reading the final
    // journal_info snapshot) BEFORE publishing the new active workspace. If
    // this fails while leaving Demo Mode, guard.store stays None and
    // guard.active_mode stays Demo (fail closed: STORAGE_UNAVAILABLE) so
    // subsequent writes can never silently reach the personal journal.
    let (schema_version, journal_info) = if let Some(user_store) = prepared_user_store.as_ref() {
        let schema_version = user_store.schema_version();
        let journal_info = user_store.journal_info().map_err(IpcError::from)?;
        (schema_version, journal_info)
    } else {
        let active_store = guard.active_store()?;
        let schema_version = active_store.schema_version();
        let journal_info = active_store.journal_info().map_err(IpcError::from)?;
        (schema_version, journal_info)
    };

    // Phase 5: Infallible workspace publication. Zero fallible calls may occur
    // after mutating guard.store, guard.active_mode, or guard.demo_seed.
    if let Some(user_store) = prepared_user_store {
        guard.publish_workspace(WorkspaceMode::User, DEFAULT_DEMO_SEED, user_store);
    } else {
        guard.demo_seed = DEFAULT_DEMO_SEED;
    }
    let status = empty_demo_status(WorkspaceMode::User, DEFAULT_DEMO_SEED);

    Ok(guard.wrap_response(
        schema_version,
        RemoveDemoDataResult {
            status,
            journal_info,
            removed_demo_database,
            removed_demo_backups,
            switched_to_user_journal: was_demo,
        },
    ))
}

pub fn handle_v1_get_journal_info(
    state: &JournalState,
) -> Result<IpcResponse<JournalInfo>, IpcError> {
    state.with_store_readonly(|store| store.journal_info())
}

pub fn handle_v1_list_accounts(
    state: &JournalState,
    include_archived: Option<bool>,
) -> Result<IpcResponse<Vec<AccountRecord>>, IpcError> {
    state.with_store_readonly(|store| store.list_accounts(include_archived.unwrap_or(false)))
}

pub fn handle_v1_create_account(
    state: &JournalState,
    input: CreateAccountInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<AccountRecord>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        store.create_account(&input)
    })
}

pub fn handle_v1_update_account(
    state: &JournalState,
    input: UpdateAccountInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<AccountRecord>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        store.update_account(&input)
    })
}

pub fn handle_v1_set_account_archived(
    state: &JournalState,
    account_id: String,
    archived: bool,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<AccountRecord>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        store.set_account_archived(&account_id, archived)
    })
}

pub fn handle_v1_delete_account(
    state: &JournalState,
    account_id: String,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        let deleted = store.delete_account(&account_id)?;
        Ok(DeleteResult { deleted })
    })
}

pub fn handle_v1_list_instruments(
    state: &JournalState,
) -> Result<IpcResponse<Vec<InstrumentRecord>>, IpcError> {
    state.with_store_readonly(|store| store.list_instruments())
}

pub fn handle_v1_create_instrument(
    state: &JournalState,
    input: CreateInstrumentInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<InstrumentRecord>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        store.create_instrument(&input)
    })
}

pub fn handle_v1_update_instrument(
    state: &JournalState,
    input: UpdateInstrumentInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<InstrumentRecord>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        store.update_instrument(&input)
    })
}

pub fn handle_v1_delete_instrument(
    state: &JournalState,
    symbol: String,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        let deleted = store.delete_instrument(&symbol)?;
        Ok(DeleteResult { deleted })
    })
}

pub fn handle_v1_list_fills(
    state: &JournalState,
    account_id: Option<String>,
    contract: Option<String>,
) -> Result<IpcResponse<Vec<StoredFill>>, IpcError> {
    state.with_store_readonly(|store| store.list_fills(account_id.as_deref(), contract.as_deref()))
}

pub fn handle_v1_record_fill(
    state: &JournalState,
    input: NewFillInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<StoredFill>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| store.insert_fill(&input))
}

pub fn handle_v1_record_fills(
    state: &JournalState,
    inputs: Vec<NewFillInput>,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<Vec<StoredFill>>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        store.insert_fills(&inputs)
    })
}

pub fn handle_v1_delete_fill(
    state: &JournalState,
    fill_row_id: i64,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        let deleted = store.delete_fill(fill_row_id)?;
        Ok(DeleteResult { deleted })
    })
}

pub fn handle_v1_list_trade_risks(
    state: &JournalState,
    account_id: Option<String>,
) -> Result<IpcResponse<Vec<StoredTradeRisk>>, IpcError> {
    state.with_store_readonly(|store| store.list_trade_risks(account_id.as_deref()))
}

pub fn handle_v1_set_trade_risk(
    state: &JournalState,
    input: TradeRiskInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<StoredTradeRisk>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        store.upsert_trade_risk(&input)
    })
}

pub fn handle_v1_delete_trade_risk(
    state: &JournalState,
    expected_identity: TradeIdentity,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        let deleted = store.delete_trade_risk(&expected_identity)?;
        Ok(DeleteResult { deleted })
    })
}

pub fn handle_v1_delete_invalidated_trade_risk(
    state: &JournalState,
    expected_identity: TradeIdentity,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        let deleted = store.delete_invalidated_trade_risk(&expected_identity)?;
        Ok(DeleteResult { deleted })
    })
}

pub fn handle_v1_recalculate_trades(
    state: &JournalState,
    account_id: Option<String>,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<CalculationOutput>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        match account_id.as_deref() {
            Some(id) => store.recalculate_account(id),
            None => store.recalculate_all(),
        }
    })
}

pub fn handle_v1_list_trades(
    state: &JournalState,
    account_id: Option<String>,
) -> Result<IpcResponse<Vec<Trade>>, IpcError> {
    state.with_store_readonly(|store| store.list_trades(account_id.as_deref()))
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
    state.with_store_readonly(|store| store.list_positions(account_id.as_deref()))
}

pub fn handle_v1_list_import_mappings(
    state: &JournalState,
) -> Result<IpcResponse<Vec<StoredImportMapping>>, IpcError> {
    state.with_store_readonly(|store| store.list_import_mappings())
}

pub fn handle_v1_save_import_mapping(
    state: &JournalState,
    input: SaveImportMappingInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<StoredImportMapping>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        store.save_import_mapping(&input)
    })
}

pub fn handle_v1_delete_import_mapping(
    state: &JournalState,
    mapping_id: String,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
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
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<ImportCommitResult>, IpcError> {
    let owned_bytes = decode_source_bytes(&request.source, request.options.max_file_bytes)?;

    state.with_store_for_epoch(expected_workspace_epoch, |store| {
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
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<UndoImportBatchResult>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        store.undo_import_batch(&batch_id)
    })
}

pub fn handle_v1_list_tags(state: &JournalState) -> Result<IpcResponse<Vec<TagRecord>>, IpcError> {
    state.with_store_readonly(|store| store.list_tags())
}

pub fn handle_v1_create_tag(
    state: &JournalState,
    input: CreateTagInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<TagRecord>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| store.create_tag(&input))
}

pub fn handle_v1_rename_tag(
    state: &JournalState,
    input: RenameTagInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<TagRecord>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| store.rename_tag(&input))
}

pub fn handle_v1_delete_tag(
    state: &JournalState,
    tag_id: i64,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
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
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<TradeAnnotations>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        store.attach_trade_tag(&input)
    })
}

pub fn handle_v1_detach_trade_tag(
    state: &JournalState,
    input: TradeTagMutationInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<TradeAnnotations>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        store.detach_trade_tag(&input)
    })
}

pub fn handle_v1_set_trade_note(
    state: &JournalState,
    input: SetTradeNoteInput,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<TradeNoteRecord>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
        store.set_trade_note(&input)
    })
}

pub fn handle_v1_delete_trade_note(
    state: &JournalState,
    expected_identity: TradeIdentity,
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<DeleteResult>, IpcError> {
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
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
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<BackupDownloadPayload>, IpcError> {
    let include_bytes = request.map(|req| req.include_bytes).unwrap_or(false);
    state.with_store_for_epoch(expected_workspace_epoch, |store| {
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
    expected_workspace_epoch: u64,
) -> Result<IpcResponse<RestoreBackupResult>, IpcError> {
    let owned_bytes = decode_backup_source_bytes(&request.source, request.options.max_file_bytes)?;
    state.with_store_for_epoch(expected_workspace_epoch, |store| match &request.source {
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
