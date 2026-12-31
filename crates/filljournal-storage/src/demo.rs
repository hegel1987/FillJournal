use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use filljournal_calc::{Decimal, LegRole};
use filljournal_demo::{
    generate_dataset, AccountKind as DemoAccountKind, AssetClass as DemoAssetClass,
    Side as DemoSide, DEFAULT_SEED,
};
use filljournal_import::{ImportInput, ImportPreviewOptions};
use same_file::is_same_file;
use serde::{Deserialize, Serialize};

use crate::backup::{resolve_backups_dir, validate_managed_backup_id};
use crate::error::StorageError;
use crate::migrations::{probe_existing_database_immutable, sidecar_path, BUILTIN_MIGRATIONS};
use crate::models::{
    AccountKind, AssetClass, CreateAccountInput, CreateInstrumentInput, CreateTagInput,
    ImportCommitStatus, ImportConfirmationExpectation, JournalInfo, SetTradeNoteInput,
    TradeIdentity, TradeRiskInput, TradeTagMutationInput,
};
use crate::store::JournalStore;

/// Subdirectory created alongside the user's journal database to hold the
/// isolated demo workspace.
pub const DEMO_WORKSPACE_DIR_NAME: &str = "demo";

/// Dedicated SQLite database filename strictly inside [`DEMO_WORKSPACE_DIR_NAME`].
pub const DEMO_DB_FILENAME: &str = "filljournal-demo.sqlite3";

/// Default deterministic seed used to populate the isolated demo workspace.
pub const DEFAULT_DEMO_SEED: u64 = DEFAULT_SEED;

const DEMO_SOURCE_LABEL_PREFIX: &str = "synthetic-demo-seed-";
const DEMO_SOURCE_LABEL_SUFFIX: &str = ".csv";
const MAX_SYMLINK_DEPTH: usize = 32;

/// Exact SQLite filenames that `filljournal-storage` creates inside transient
/// `.filljournal-staging-*` directories during backup inspection/creation/restore.
const KNOWN_STAGING_DB_FILES: [&str; 5] = [
    "candidate.sqlite3",
    "backup.sqlite3",
    "restore_staged.sqlite3",
    "rollback_original.sqlite3",
    "uploaded_backup.sqlite3",
];

/// Active workspace selected in the desktop application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkspaceMode {
    User,
    Demo,
}

/// Summary of the isolated demo workspace state.
///
/// Never exposes local host filesystem paths across IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DemoModeStatus {
    pub active_mode: WorkspaceMode,
    pub demo_exists: bool,
    pub demo_seed: u64,
    pub demo_account_count: u64,
    pub demo_instrument_count: u64,
    pub demo_fill_count: u64,
    pub demo_trade_count: u64,
    pub demo_tag_count: u64,
    pub demo_note_count: u64,
    pub demo_backup_count: u64,
    pub user_journal_protected: bool,
}

/// Result returned when entering, exiting, or resetting Demo Mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DemoModeTransitionResult {
    pub status: DemoModeStatus,
    pub journal_info: JournalInfo,
    pub seeded_fresh: bool,
}

/// Result returned after removing isolated demo data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveDemoDataResult {
    pub status: DemoModeStatus,
    pub journal_info: JournalInfo,
    pub removed_demo_database: bool,
    pub removed_demo_backups: u64,
    pub switched_to_user_journal: bool,
}

/// Resolves the isolated demo workspace directory located strictly alongside
/// `user_db_path` (inside the same OS app-data directory).
pub fn resolve_demo_dir(user_db_path: &Path) -> PathBuf {
    match user_db_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(DEMO_WORKSPACE_DIR_NAME),
        _ => PathBuf::from(DEMO_WORKSPACE_DIR_NAME),
    }
}

/// Resolves the isolated demo SQLite database path strictly inside
/// [`resolve_demo_dir`].
pub fn resolve_demo_db_path(user_db_path: &Path) -> PathBuf {
    resolve_demo_dir(user_db_path).join(DEMO_DB_FILENAME)
}

/// Normalizes lexical `.` and `..` path segments without touching the filesystem.
fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !matches!(
                    out.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_))
                ) {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolves `path` as far as possible through real filesystem canonicalization
/// AND symlink targets (even when the final target does not exist yet), so
/// symlinked personal directories/files pointing into `demo/` are detected even
/// before demo files are created.
fn resolve_path_following_symlinks(path: &Path) -> Result<PathBuf, StorageError> {
    let mut current = if path.is_absolute() {
        normalize_lexical(path)
    } else {
        normalize_lexical(&std::env::current_dir()?.join(path))
    };

    for _ in 0..MAX_SYMLINK_DEPTH {
        match fs::canonicalize(&current) {
            Ok(canonical) => return Ok(canonical),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(StorageError::Io(err)),
        }

        // Walk upward to find either a dangling symlink component or the deepest
        // existing canonical ancestor.
        let mut prefix = current.clone();
        let mut tail: Vec<std::ffi::OsString> = Vec::new();

        loop {
            match fs::symlink_metadata(&prefix) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() {
                        let link_target = fs::read_link(&prefix)?;
                        let base = if link_target.is_absolute() {
                            link_target
                        } else {
                            prefix
                                .parent()
                                .unwrap_or_else(|| Path::new("."))
                                .join(link_target)
                        };
                        let mut rebuilt = base;
                        for part in tail.iter().rev() {
                            rebuilt.push(part);
                        }
                        current = normalize_lexical(&rebuilt);
                        break;
                    }
                    let mut canonical = fs::canonicalize(&prefix)?;
                    for part in tail.iter().rev() {
                        canonical.push(part);
                    }
                    return Ok(normalize_lexical(&canonical));
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    let Some(file_name) = prefix.file_name().map(|n| n.to_os_string()) else {
                        return Ok(current);
                    };
                    tail.push(file_name);
                    if !prefix.pop() {
                        return Ok(current);
                    }
                }
                Err(err) => return Err(StorageError::Io(err)),
            }
        }
    }

    Err(StorageError::Validation {
        field: "demo_dir",
        detail: "symlink resolution exceeded maximum depth while verifying demo isolation"
            .to_string(),
    })
}

fn same_existing_file(a: &Path, b: &Path) -> Result<bool, StorageError> {
    if !a.exists() || !b.exists() {
        return Ok(false);
    }
    match is_same_file(a, b) {
        Ok(same) => Ok(same),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(StorageError::Io(err)),
    }
}

fn path_is_equal_or_inside(candidate: &Path, container: &Path) -> bool {
    candidate == container || candidate.starts_with(container)
}

fn collect_existing_personal_files(user_db_path: &Path) -> Result<Vec<PathBuf>, StorageError> {
    let mut protected = Vec::new();
    if user_db_path.exists() {
        protected.push(user_db_path.to_path_buf());
    }
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = sidecar_path(user_db_path, suffix);
        if sidecar.exists() {
            protected.push(sidecar);
        }
    }

    let user_backups_dir = resolve_backups_dir(user_db_path);
    if let Ok(entries) = fs::read_dir(&user_backups_dir) {
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if path.exists() {
                protected.push(path);
            }
        }
    }

    Ok(protected)
}

fn assert_file_not_personal(
    candidate: &Path,
    protected_personal_files: &[PathBuf],
    field: &'static str,
) -> Result<(), StorageError> {
    for personal in protected_personal_files {
        if same_existing_file(candidate, personal)? {
            return Err(StorageError::Validation {
                field,
                detail: "demo path resolves to the same file as a personal journal or backup file; refusing operation".to_string(),
            });
        }
    }
    Ok(())
}

/// Verifies strict filesystem isolation between the user's personal journal
/// workspace (`user_db_path`, its sidecars, and `backups/`) and the demo
/// workspace (`demo/`, `demo/filljournal-demo.sqlite3`, and `demo/backups/`).
///
/// Rejects symlinks, directory aliases, junctions, and hard links that cause
/// any personal path to overlap with or resolve inside the demo workspace (or
/// vice versa).
pub fn verify_demo_workspace_isolated(user_db_path: &Path) -> Result<(), StorageError> {
    let demo_dir = resolve_demo_dir(user_db_path);
    let demo_db_path = resolve_demo_db_path(user_db_path);
    let demo_backups_dir = resolve_backups_dir(&demo_db_path);
    let user_backups_dir = resolve_backups_dir(user_db_path);

    if demo_db_path == user_db_path {
        return Err(StorageError::Validation {
            field: "demo_database",
            detail: "demo database path cannot match user journal path".to_string(),
        });
    }
    if let Some(user_parent) = user_db_path.parent() {
        if demo_dir == user_parent {
            return Err(StorageError::Validation {
                field: "demo_dir",
                detail: "demo directory cannot match user journal directory".to_string(),
            });
        }
    }

    // Demo root, demo database, and demo backups directory must never be symlinks.
    for (path, field, expect_dir) in [
        (&demo_dir, "demo_dir", true),
        (&demo_db_path, "demo_database", false),
        (&demo_backups_dir, "demo_backups_dir", true),
    ] {
        match fs::symlink_metadata(path) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(StorageError::Validation {
                        field,
                        detail: format!("{field} must not be a symlink"),
                    });
                }
                if expect_dir && !meta.is_dir() {
                    return Err(StorageError::Validation {
                        field,
                        detail: format!("{field} is not a directory"),
                    });
                }
                if !expect_dir && !meta.is_file() {
                    return Err(StorageError::Validation {
                        field,
                        detail: format!("{field} is not a regular file"),
                    });
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(StorageError::Io(err)),
        }
    }

    // Resolve paths through any symlinks or directory aliases.
    let resolved_demo_dir = resolve_path_following_symlinks(&demo_dir)?;
    let resolved_demo_db = resolve_path_following_symlinks(&demo_db_path)?;
    let resolved_demo_backups = resolve_path_following_symlinks(&demo_backups_dir)?;
    let resolved_user_db = resolve_path_following_symlinks(user_db_path)?;
    let resolved_user_backups = resolve_path_following_symlinks(&user_backups_dir)?;

    if path_is_equal_or_inside(&resolved_user_db, &resolved_demo_dir)
        || resolved_user_db == resolved_demo_db
    {
        return Err(StorageError::Validation {
            field: "demo_database",
            detail:
                "personal journal database resolves inside the demo workspace; refusing operation"
                    .to_string(),
        });
    }

    for suffix in ["-wal", "-shm", "-journal"] {
        let user_sidecar = sidecar_path(user_db_path, suffix);
        let resolved_sidecar = resolve_path_following_symlinks(&user_sidecar)?;
        if path_is_equal_or_inside(&resolved_sidecar, &resolved_demo_dir) {
            return Err(StorageError::Validation {
                field: "demo_database",
                detail: "personal journal sidecar resolves inside the demo workspace; refusing operation"
                    .to_string(),
            });
        }
    }

    if path_is_equal_or_inside(&resolved_user_backups, &resolved_demo_dir)
        || path_is_equal_or_inside(&resolved_demo_dir, &resolved_user_backups)
        || path_is_equal_or_inside(&resolved_demo_backups, &resolved_user_backups)
        || resolved_user_backups == resolved_demo_backups
    {
        return Err(StorageError::Validation {
            field: "demo_backups_dir",
            detail:
                "personal backups directory overlaps with the demo workspace; refusing operation"
                    .to_string(),
        });
    }

    if path_is_equal_or_inside(&resolved_demo_db, &resolved_user_backups) {
        return Err(StorageError::Validation {
            field: "demo_database",
            detail:
                "demo database resolves inside the personal backups directory; refusing operation"
                    .to_string(),
        });
    }

    // Check OS file/directory identity (catches hard links, bind mounts, and junctions).
    if same_existing_file(user_db_path, &demo_db_path)? {
        return Err(StorageError::Validation {
            field: "demo_database",
            detail: "demo database refers to the same underlying file as the personal journal; refusing operation"
                .to_string(),
        });
    }
    if same_existing_file(&user_backups_dir, &demo_backups_dir)?
        || same_existing_file(&user_backups_dir, &demo_dir)?
    {
        return Err(StorageError::Validation {
            field: "demo_backups_dir",
            detail: "personal backups directory refers to the same underlying directory as the demo workspace; refusing operation"
                .to_string(),
        });
    }
    if let Some(user_parent) = user_db_path.parent() {
        if !user_parent.as_os_str().is_empty() && same_existing_file(user_parent, &demo_dir)? {
            return Err(StorageError::Validation {
                field: "demo_dir",
                detail: "demo directory refers to the same underlying directory as the personal journal directory; refusing operation"
                    .to_string(),
            });
        }
    }

    // Check if any entry inside user_backups_dir resolves into demo_dir.
    if let Ok(entries) = fs::read_dir(&user_backups_dir) {
        for entry in entries {
            let entry = entry?;
            let resolved_entry = resolve_path_following_symlinks(&entry.path())?;
            if path_is_equal_or_inside(&resolved_entry, &resolved_demo_dir) {
                return Err(StorageError::Validation {
                    field: "demo_backups_dir",
                    detail: "a personal backup entry resolves inside the demo workspace; refusing operation"
                        .to_string(),
                });
            }
        }
    }

    let protected_personal_files = collect_existing_personal_files(user_db_path)?;
    assert_file_not_personal(&demo_db_path, &protected_personal_files, "demo_database")?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let demo_sidecar = sidecar_path(&demo_db_path, suffix);
        assert_file_not_personal(&demo_sidecar, &protected_personal_files, "demo_database")?;
    }

    Ok(())
}

/// Formats the deterministic synthetic demo dataset for `seed` as an RFC 4180
/// UTF-8 CSV compatible with the built-in `generic-executions-iso` mapping
/// profile, using exact base-10 decimal strings and preserving missing fees as
/// empty cells.
pub fn build_demo_import_csv(seed: u64) -> String {
    let dataset = generate_dataset(seed);
    let mut out = String::from(
        "fill_id,order_id,sequence,timestamp,timezone,account_id,contract,side,quantity,price,commission,fee\n",
    );

    for (idx, fill) in dataset.fills.iter().enumerate() {
        let sequence = idx + 1;
        let side = match fill.side {
            DemoSide::Buy => "buy",
            DemoSide::Sell => "sell",
        };
        let quantity = Decimal::from(fill.fill_quantity).to_string();
        let price = Decimal::new(fill.price_cents, 2).to_string();
        let commission = Decimal::new(fill.commission_cents, 2).to_string();
        let fee = fill
            .fee_cents
            .map(|cents| Decimal::new(cents, 2).to_string())
            .unwrap_or_default();

        out.push_str(&format!(
            "{},{},{},{},,{},{},{},{},{},{},{}\n",
            fill.fill_id,
            fill.order_id,
            sequence,
            fill.timestamp_utc,
            fill.account_id,
            fill.instrument,
            side,
            quantity,
            price,
            commission,
            fee,
        ));
    }

    out
}

/// Deterministically seeds an empty FillJournal database with synthetic demo
/// accounts, fictional instruments, an audited CSV import batch, trades,
/// reusable tags, initial monetary risks, and synthetic trade notes.
///
/// Refuses to write if the target database is not empty so populated user data
/// can never be seeded over.
pub fn seed_demo_store(store: &mut JournalStore, seed: u64) -> Result<(), StorageError> {
    let info = store.journal_info()?;
    if info.account_count > 0 || info.instrument_count > 0 || info.fill_count > 0 {
        return Err(StorageError::Validation {
            field: "demo_store",
            detail: "refusing to seed a non-empty database".to_string(),
        });
    }

    let dataset = generate_dataset(seed);

    for account in &dataset.accounts {
        let account_kind = match account.kind {
            DemoAccountKind::Demo => AccountKind::Demo,
            DemoAccountKind::Paper => AccountKind::Paper,
        };
        store.create_account(&CreateAccountInput {
            account_id: account.account_id.clone(),
            display_name: account.label.clone(),
            account_kind,
            base_currency: account.currency.clone(),
            broker: Some("Synthetic Demo Broker".to_string()),
            notes: Some(format!(
                "Synthetic demo account generated from seed {seed}. Not real trading data."
            )),
        })?;
    }

    for inst in &dataset.instruments {
        let asset_class = match inst.asset_class {
            DemoAssetClass::SyntheticFuture => AssetClass::Future,
            DemoAssetClass::SyntheticCommodity => AssetClass::Commodity,
            DemoAssetClass::SyntheticEquity => AssetClass::Equity,
        };
        let multiplier = Decimal::new(inst.point_value_cents, 2)
            .normalize()
            .to_string();
        let tick_size = Decimal::new(inst.tick_size_cents, 2).to_string();

        store.create_instrument(&CreateInstrumentInput {
            symbol: inst.symbol.clone(),
            root_symbol: Some(inst.symbol.clone()),
            name: inst.name.clone(),
            asset_class,
            currency: inst.currency.clone(),
            multiplier,
            tick_size: Some(tick_size),
        })?;
    }

    let csv_content = build_demo_import_csv(seed);
    let source_label = format!("{DEMO_SOURCE_LABEL_PREFIX}{seed}{DEMO_SOURCE_LABEL_SUFFIX}");
    let preview_options = ImportPreviewOptions::default();

    let preview = store.preview_csv_import_by_mapping_id(
        ImportInput::Bytes {
            label: &source_label,
            bytes: csv_content.as_bytes(),
        },
        "generic-executions-iso",
        &preview_options,
    )?;

    if !preview.ready_to_import {
        return Err(StorageError::CorruptData {
            context: "demo_seed_import",
            detail: "deterministic synthetic demo CSV preview was not ready to import".to_string(),
        });
    }

    let expectation = ImportConfirmationExpectation::from_preview(&preview)?;
    let commit = store.confirm_csv_import_by_mapping_id(
        ImportInput::Bytes {
            label: &source_label,
            bytes: csv_content.as_bytes(),
        },
        "generic-executions-iso",
        &preview_options,
        &expectation,
    )?;
    if commit.status != ImportCommitStatus::Committed {
        return Err(StorageError::CorruptData {
            context: "demo_seed_import",
            detail: "deterministic synthetic demo CSV import did not commit executions".to_string(),
        });
    }

    let partial_fill_ids: BTreeSet<&str> = dataset
        .fills
        .iter()
        .filter(|fill| fill.is_partial_fill())
        .map(|fill| fill.fill_id.as_str())
        .collect();

    let breakout_tag = store.create_tag(&CreateTagInput {
        name: "Breakout Review".to_string(),
    })?;
    let partial_tag = store.create_tag(&CreateTagInput {
        name: "Partial Fill".to_string(),
    })?;
    let reversal_tag = store.create_tag(&CreateTagInput {
        name: "Position Reversal".to_string(),
    })?;
    let missing_fee_tag = store.create_tag(&CreateTagInput {
        name: "Missing Fee".to_string(),
    })?;

    let trades = store.list_trades(None)?;

    let mut breakout_attached = 0usize;
    let mut known_risks_set = 0usize;
    let mut missing_risk_set = false;
    let mut primary_note_identity: Option<TradeIdentity> = None;
    let mut missing_fee_note_identity: Option<TradeIdentity> = None;

    const KNOWN_RISK_AMOUNTS: [&str; 3] = ["25.00", "20.00", "25.00"];

    for trade in &trades {
        let identity = TradeIdentity::from_trade(trade)?;
        let has_partial = trade
            .legs
            .iter()
            .any(|leg| partial_fill_ids.contains(leg.fill_id.as_str()));
        let has_reversal = trade
            .legs
            .iter()
            .any(|leg| matches!(leg.role, LegRole::ReversalOpen | LegRole::ReversalClose));

        if has_partial {
            store.attach_trade_tag(&TradeTagMutationInput {
                expected_identity: identity.clone(),
                tag_id: partial_tag.tag_id,
            })?;
        }
        if has_reversal {
            store.attach_trade_tag(&TradeTagMutationInput {
                expected_identity: identity.clone(),
                tag_id: reversal_tag.tag_id,
            })?;
        }
        if trade.has_missing_fee {
            store.attach_trade_tag(&TradeTagMutationInput {
                expected_identity: identity.clone(),
                tag_id: missing_fee_tag.tag_id,
            })?;
            if !missing_risk_set {
                store.upsert_trade_risk(&TradeRiskInput {
                    expected_identity: identity.clone(),
                    initial_risk: Some("50.00".to_string()),
                })?;
                missing_risk_set = true;
            }
            if missing_fee_note_identity.is_none() {
                missing_fee_note_identity = Some(identity.clone());
            }
        } else {
            if breakout_attached < 2 {
                store.attach_trade_tag(&TradeTagMutationInput {
                    expected_identity: identity.clone(),
                    tag_id: breakout_tag.tag_id,
                })?;
                breakout_attached += 1;
            }
            if known_risks_set < KNOWN_RISK_AMOUNTS.len() {
                store.upsert_trade_risk(&TradeRiskInput {
                    expected_identity: identity.clone(),
                    initial_risk: Some(KNOWN_RISK_AMOUNTS[known_risks_set].to_string()),
                })?;
                known_risks_set += 1;
            }
            if primary_note_identity.is_none() && (has_reversal || has_partial) {
                primary_note_identity = Some(identity.clone());
            }
        }
    }

    if primary_note_identity.is_none() {
        if let Some(first_known) = trades.iter().find(|t| !t.has_missing_cost) {
            primary_note_identity = Some(TradeIdentity::from_trade(first_known)?);
        }
    }

    if let Some(identity) = primary_note_identity {
        store.set_trade_note(&SetTradeNoteInput {
            expected_identity: identity,
            body: format!(
                "# Synthetic Demo Trade Review\n\n\
                 - **Seed:** `{seed}` (fictional instrument and synthetic fills only)\n\
                 - **Calculation:** Weighted-average entry, proportional costs, and R-multiple computed in `filljournal-calc`\n\
                 - **Isolation:** Stored inside the separate demo database; removing demo data never touches your journal"
            ),
        })?;
    }

    if let Some(identity) = missing_fee_note_identity {
        store.set_trade_note(&SetTradeNoteInput {
            expected_identity: identity,
            body: "Synthetic demo note: One execution omitted its exchange fee, so realized cost, realized net P&L, and R-multiple remain explicitly Unknown rather than being coerced to zero.".to_string(),
        })?;
    }

    store.recalculate_all()?;
    Ok(())
}

/// Attempts to infer the seed used to create an existing demo store from its
/// synthetic import batch label, falling back to `fallback_seed`.
pub fn detect_demo_seed(store: &JournalStore, fallback_seed: u64) -> u64 {
    let Ok(batches) = store.list_import_batches(true) else {
        return fallback_seed;
    };
    for batch in batches {
        if let Some(rest) = batch.source_label.strip_prefix(DEMO_SOURCE_LABEL_PREFIX) {
            if let Some(seed_str) = rest.strip_suffix(DEMO_SOURCE_LABEL_SUFFIX) {
                if let Ok(parsed) = seed_str.parse::<u64>() {
                    return parsed;
                }
            }
        }
    }
    fallback_seed
}

/// Builds a [`DemoModeStatus`] directly from an open demo [`JournalStore`].
pub fn demo_status_from_open_demo_store(
    demo_store: &JournalStore,
    active_mode: WorkspaceMode,
    fallback_seed: u64,
) -> Result<DemoModeStatus, StorageError> {
    let info = demo_store.journal_info()?;
    let (tag_count, note_count) = demo_store.annotation_counts()?;
    let backup_count = match demo_store.list_managed_backups() {
        Ok(list) => u64::try_from(list.len()).unwrap_or(u64::MAX),
        Err(_) => 0,
    };
    let demo_seed = detect_demo_seed(demo_store, fallback_seed);

    Ok(DemoModeStatus {
        active_mode,
        demo_exists: true,
        demo_seed,
        demo_account_count: info.account_count,
        demo_instrument_count: info.instrument_count,
        demo_fill_count: info.fill_count,
        demo_trade_count: info.trade_count,
        demo_tag_count: tag_count,
        demo_note_count: note_count,
        demo_backup_count: backup_count,
        user_journal_protected: true,
    })
}

/// Inspects the isolated demo workspace read-only while the user's own journal
/// is active. Never creates files, switches journal modes, or modifies bytes.
pub fn inspect_inactive_demo_status(
    user_db_path: &Path,
    fallback_seed: u64,
) -> Result<DemoModeStatus, StorageError> {
    verify_demo_workspace_isolated(user_db_path)?;

    let demo_db_path = resolve_demo_db_path(user_db_path);
    let meta = match fs::symlink_metadata(&demo_db_path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(empty_demo_status(WorkspaceMode::User, fallback_seed));
        }
        Err(err) => return Err(StorageError::Io(err)),
    };

    if meta.file_type().is_symlink() {
        return Err(StorageError::Validation {
            field: "demo_database",
            detail: "demo database path must not be a symlink".to_string(),
        });
    }
    if !meta.is_file() || meta.len() == 0 {
        return Ok(empty_demo_status(WorkspaceMode::User, fallback_seed));
    }

    let readonly_demo = JournalStore::open_readonly(&demo_db_path)?;
    demo_status_from_open_demo_store(&readonly_demo, WorkspaceMode::User, fallback_seed)
}

/// Constructs an empty [`DemoModeStatus`] representing no demo database on disk.
pub fn empty_demo_status(active_mode: WorkspaceMode, demo_seed: u64) -> DemoModeStatus {
    DemoModeStatus {
        active_mode,
        demo_exists: false,
        demo_seed,
        demo_account_count: 0,
        demo_instrument_count: 0,
        demo_fill_count: 0,
        demo_trade_count: 0,
        demo_tag_count: 0,
        demo_note_count: 0,
        demo_backup_count: 0,
        user_journal_protected: true,
    }
}

fn is_known_staging_db_name(name: &str) -> bool {
    KNOWN_STAGING_DB_FILES.contains(&name)
}

fn is_known_staging_sidecar_name(name: &str) -> bool {
    for base in KNOWN_STAGING_DB_FILES {
        for suffix in ["-wal", "-shm", "-journal"] {
            if let Some(stem) = name.strip_suffix(suffix) {
                if stem == base {
                    return true;
                }
            }
        }
    }
    false
}

/// Plan of strictly verified demo files and directories ready to be removed.
///
/// Built in a read-only preflight pass before any file handle is closed or any
/// file is deleted.
#[derive(Debug, Default)]
pub struct VerifiedDemoCleanupPlan {
    pub demo_dir: PathBuf,
    pub demo_backups_dir: PathBuf,
    pub staging_files: Vec<PathBuf>,
    pub staging_dirs: Vec<PathBuf>,
    pub backup_files: Vec<PathBuf>,
    pub backup_sidecars: Vec<PathBuf>,
    pub demo_db_file: Option<PathBuf>,
    pub demo_db_sidecars: Vec<PathBuf>,
}

fn validate_staging_dirs_in(
    dir: &Path,
    protected_personal_files: &[PathBuf],
    plan: &mut VerifiedDemoCleanupPlan,
) -> Result<(), StorageError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(StorageError::Io(err)),
    };

    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.starts_with(".filljournal-staging-") {
            continue;
        }
        let staging_dir = entry.path();
        let meta = fs::symlink_metadata(&staging_dir)?;
        if meta.file_type().is_symlink() {
            return Err(StorageError::Validation {
                field: "demo_dir",
                detail: "refusing to follow symlink while inspecting demo staging directory"
                    .to_string(),
            });
        }
        if !meta.is_dir() {
            return Err(StorageError::Validation {
                field: "demo_dir",
                detail: "demo staging entry is not a directory".to_string(),
            });
        }

        // Verify every single entry inside the staging directory before allowing deletion.
        // Never use recursive `remove_dir_all` on unverified contents.
        for child in fs::read_dir(&staging_dir)? {
            let child = child?;
            let child_path = child.path();
            let child_meta = fs::symlink_metadata(&child_path)?;
            if child_meta.file_type().is_symlink() {
                return Err(StorageError::Validation {
                    field: "demo_dir",
                    detail: "refusing to delete symlink inside demo staging directory".to_string(),
                });
            }
            if !child_meta.is_file() {
                return Err(StorageError::Validation {
                    field: "demo_dir",
                    detail:
                        "refusing to delete unverified subdirectory inside demo staging directory"
                            .to_string(),
                });
            }
            let Some(child_name) = child.file_name().to_str().map(str::to_owned) else {
                return Err(StorageError::Validation {
                    field: "demo_dir",
                    detail: "refusing to delete non-UTF-8 file inside demo staging directory"
                        .to_string(),
                });
            };
            assert_file_not_personal(&child_path, protected_personal_files, "demo_dir")?;

            if is_known_staging_db_name(&child_name) {
                if child_meta.len() > 0 {
                    probe_existing_database_immutable(&child_path, BUILTIN_MIGRATIONS)?;
                }
                plan.staging_files.push(child_path);
            } else if is_known_staging_sidecar_name(&child_name) {
                plan.staging_files.push(child_path);
            } else {
                return Err(StorageError::Validation {
                    field: "demo_dir",
                    detail: format!(
                        "refusing to delete unverified file '{child_name}' inside demo staging directory"
                    ),
                });
            }
        }

        plan.staging_dirs.push(staging_dir);
    }

    Ok(())
}

/// Validates all demo workspace artifacts in strictly read-only mode before any
/// files are deleted or SQLite connections are closed.
///
/// Guarantees:
/// - Verifies strict isolation from personal journal files and personal backups.
/// - Rejects symlinks, hard links, and directory aliases.
/// - Verifies Phase 7 `PRAGMA application_id` on every non-empty demo SQLite
///   file (main demo DB, managed demo backups, and staging SQLite files).
/// - Rejects any `.filljournal-staging-*` directory containing unexpected files
///   or subdirectories rather than recursively deleting unverified contents.
pub fn preflight_remove_demo_workspace(
    user_db_path: &Path,
) -> Result<Option<VerifiedDemoCleanupPlan>, StorageError> {
    verify_demo_workspace_isolated(user_db_path)?;

    let demo_dir = resolve_demo_dir(user_db_path);
    let demo_db_path = resolve_demo_db_path(user_db_path);
    let demo_backups_dir = resolve_backups_dir(&demo_db_path);

    let demo_dir_meta = match fs::symlink_metadata(&demo_dir) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(StorageError::Io(err)),
    };
    if demo_dir_meta.file_type().is_symlink() {
        return Err(StorageError::Validation {
            field: "demo_dir",
            detail: "refusing to remove symlinked demo directory".to_string(),
        });
    }
    if !demo_dir_meta.is_dir() {
        return Err(StorageError::Validation {
            field: "demo_dir",
            detail: "demo workspace path is not a directory".to_string(),
        });
    }

    let protected_personal_files = collect_existing_personal_files(user_db_path)?;
    let mut plan = VerifiedDemoCleanupPlan {
        demo_dir: demo_dir.clone(),
        demo_backups_dir: demo_backups_dir.clone(),
        ..Default::default()
    };

    // 1. Validate demo main database and sidecars.
    match fs::symlink_metadata(&demo_db_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(StorageError::Validation {
                    field: "demo_database",
                    detail: "refusing to delete symlinked demo database".to_string(),
                });
            }
            if !meta.is_file() {
                return Err(StorageError::Validation {
                    field: "demo_database",
                    detail: "demo database path is not a regular file".to_string(),
                });
            }
            assert_file_not_personal(&demo_db_path, &protected_personal_files, "demo_database")?;
            if meta.len() > 0 {
                probe_existing_database_immutable(&demo_db_path, BUILTIN_MIGRATIONS)?;
            }
            plan.demo_db_file = Some(demo_db_path.clone());
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(StorageError::Io(err)),
    }

    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = sidecar_path(&demo_db_path, suffix);
        match fs::symlink_metadata(&sidecar) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(StorageError::Validation {
                        field: "demo_database",
                        detail: "refusing to delete symlink inside demo workspace".to_string(),
                    });
                }
                if !meta.is_file() {
                    return Err(StorageError::Validation {
                        field: "demo_database",
                        detail: "expected regular file for demo database sidecar".to_string(),
                    });
                }
                assert_file_not_personal(&sidecar, &protected_personal_files, "demo_database")?;
                plan.demo_db_sidecars.push(sidecar);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(StorageError::Io(err)),
        }
    }

    // 2. Validate demo/backups directory, its staging dirs, and managed demo backups.
    match fs::symlink_metadata(&demo_backups_dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(StorageError::Validation {
                    field: "demo_backups_dir",
                    detail: "refusing to follow symlinked demo backups directory".to_string(),
                });
            }
            if !meta.is_dir() {
                return Err(StorageError::Validation {
                    field: "demo_backups_dir",
                    detail: "demo backups path is not a directory".to_string(),
                });
            }

            validate_staging_dirs_in(&demo_backups_dir, &protected_personal_files, &mut plan)?;

            for entry in fs::read_dir(&demo_backups_dir)? {
                let entry = entry?;
                let path = entry.path();
                let entry_meta = fs::symlink_metadata(&path)?;
                if entry_meta.file_type().is_symlink() {
                    return Err(StorageError::Validation {
                        field: "demo_backups_dir",
                        detail: "refusing to delete symlink inside demo backups directory"
                            .to_string(),
                    });
                }
                if !entry_meta.is_file() {
                    continue;
                }
                let Some(file_name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if validate_managed_backup_id(&file_name).is_ok() {
                    assert_file_not_personal(&path, &protected_personal_files, "demo_backups_dir")?;
                    if entry_meta.len() > 0 {
                        probe_existing_database_immutable(&path, BUILTIN_MIGRATIONS)?;
                    }
                    plan.backup_files.push(path.clone());
                    for suffix in ["-wal", "-shm", "-journal"] {
                        let sidecar = sidecar_path(&path, suffix);
                        match fs::symlink_metadata(&sidecar) {
                            Ok(sidecar_meta) => {
                                if sidecar_meta.file_type().is_symlink() {
                                    return Err(StorageError::Validation {
                                        field: "demo_backups_dir",
                                        detail: "refusing to delete symlink inside demo backups directory"
                                            .to_string(),
                                    });
                                }
                                if !sidecar_meta.is_file() {
                                    return Err(StorageError::Validation {
                                        field: "demo_backups_dir",
                                        detail: "expected regular file for demo backup sidecar"
                                            .to_string(),
                                    });
                                }
                                assert_file_not_personal(
                                    &sidecar,
                                    &protected_personal_files,
                                    "demo_backups_dir",
                                )?;
                                plan.backup_sidecars.push(sidecar);
                            }
                            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                            Err(err) => return Err(StorageError::Io(err)),
                        }
                    }
                }
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(StorageError::Io(err)),
    }

    // 3. Validate any .filljournal-staging-* dirs directly inside demo/.
    validate_staging_dirs_in(&demo_dir, &protected_personal_files, &mut plan)?;

    Ok(Some(plan))
}

fn remove_file_if_still_present(path: &Path) -> Result<bool, StorageError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(StorageError::Io(err)),
    }
}

/// Removes verified demo staging directories and verified demo backups from a
/// preflighted plan while leaving the main demo database file untouched.
pub fn execute_demo_auxiliary_cleanup(plan: &VerifiedDemoCleanupPlan) -> Result<u64, StorageError> {
    for file in &plan.staging_files {
        remove_file_if_still_present(file)?;
    }
    for dir in &plan.staging_dirs {
        match fs::remove_dir(dir) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(StorageError::Io(err)),
        }
    }

    let mut removed_backups: u64 = 0;
    for backup in &plan.backup_files {
        if remove_file_if_still_present(backup)? {
            removed_backups = removed_backups.saturating_add(1);
        }
    }
    for sidecar in &plan.backup_sidecars {
        remove_file_if_still_present(sidecar)?;
    }

    // Remove demo/backups only if empty so any unexpected non-demo file is preserved.
    let _ = fs::remove_dir(&plan.demo_backups_dir);
    Ok(removed_backups)
}

/// Removes the verified main demo database file, its sidecars, and `demo/` if
/// empty. Must be called only after any open SQLite handle to the demo database
/// has been dropped.
pub fn execute_demo_database_cleanup(plan: &VerifiedDemoCleanupPlan) -> Result<bool, StorageError> {
    let mut removed_db = false;
    if let Some(db_path) = &plan.demo_db_file {
        if remove_file_if_still_present(db_path)? {
            removed_db = true;
        }
    }
    for sidecar in &plan.demo_db_sidecars {
        remove_file_if_still_present(sidecar)?;
    }
    // Remove demo/ only if empty so any unexpected non-demo file is preserved.
    let _ = fs::remove_dir(&plan.demo_dir);
    Ok(removed_db)
}

/// Safely removes ONLY the isolated demo database (`demo/filljournal-demo.sqlite3`),
/// its SQLite sidecars, verified FillJournal staging files, and verified
/// FillJournal backups inside `demo/backups/`.
///
/// Safety guarantees:
/// - Runs full read-only preflight validation before deleting any file.
/// - Never touches `user_db_path`, its sidecars, or the user's `backups/` directory,
///   even if personal paths are symlinked, aliased, or hard-linked into `demo/`.
/// - Refuses to follow symlinks anywhere inside the demo directory.
/// - Refuses to delete unverified contents inside `.filljournal-staging-*` directories.
/// - Verifies Phase 7 `PRAGMA application_id` identification before deleting any
///   non-empty SQLite file so unrelated databases are never deleted.
/// - Removes `demo/backups/` and `demo/` only when empty so unexpected user files
///   are never deleted.
pub fn remove_demo_workspace(user_db_path: &Path) -> Result<(bool, u64), StorageError> {
    let Some(plan) = preflight_remove_demo_workspace(user_db_path)? else {
        return Ok((false, 0));
    };
    let removed_backups = execute_demo_auxiliary_cleanup(&plan)?;
    let removed_db = execute_demo_database_cleanup(&plan)?;
    Ok((removed_db, removed_backups))
}
