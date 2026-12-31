use std::fmt;
use std::str::FromStr;

use filljournal_calc::{
    parse_contract_multiplier, parse_exact_input_decimal, parse_fill_cost, parse_fill_price,
    parse_fill_quantity, parse_initial_risk, CalculationOutput, ContractSpec, Decimal,
    DecimalParseError, Fill, LegRole, MonetaryAmount, PositionSide, RMultiple, ReportAccountKind,
    Side, Trade, TradeRisk, TradeStatus, UtcTimestamp, MAX_FILL_PRICE,
};
use filljournal_import::{ImportPreviewResult, RowMode};
use serde::{Deserialize, Serialize};

use crate::error::StorageError;

/// Maximum execution sequence number supported across SQLite and JSON/JavaScript
/// IPC (`2^53 - 1`, IEEE-754 `Number.MAX_SAFE_INTEGER`).
///
/// Sequences larger than this value would lose precision in JavaScript `number`
/// payloads, so storage rejects them explicitly rather than rounding.
pub const MAX_SAFE_SEQUENCE: u64 = (1_u64 << 53) - 1;

/// Maximum length in Unicode scalar values for a trade tag name.
pub const MAX_TAG_NAME_CHARS: usize = 100;

/// Maximum byte length for a single trade note body (64 KiB).
pub const MAX_TRADE_NOTE_BYTES: usize = 64 * 1024;

/// Classification of a local trading account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountKind {
    Live,
    Sim,
    Demo,
    Paper,
    Other,
}

impl AccountKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Sim => "sim",
            Self::Demo => "demo",
            Self::Paper => "paper",
            Self::Other => "other",
        }
    }

    /// Returns `true` for simulation/practice account kinds (`sim`, `demo`, `paper`).
    pub const fn is_simulation(self) -> bool {
        matches!(self, Self::Sim | Self::Demo | Self::Paper)
    }

    /// Converts this storage account classification into the pure report engine's
    /// [`ReportAccountKind`].
    pub const fn to_report_account_kind(self) -> ReportAccountKind {
        match self {
            Self::Live => ReportAccountKind::Live,
            Self::Sim => ReportAccountKind::Sim,
            Self::Demo => ReportAccountKind::Demo,
            Self::Paper => ReportAccountKind::Paper,
            Self::Other => ReportAccountKind::Other,
        }
    }
}

impl fmt::Display for AccountKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AccountKind {
    type Err = StorageError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "live" => Ok(Self::Live),
            "sim" => Ok(Self::Sim),
            "demo" => Ok(Self::Demo),
            "paper" => Ok(Self::Paper),
            "other" => Ok(Self::Other),
            other => Err(StorageError::Validation {
                field: "account_kind",
                detail: format!(
                    "unsupported account_kind '{other}' (expected live, sim, demo, paper, or other)"
                ),
            }),
        }
    }
}

/// Broad classification of a stored instrument or contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetClass {
    Future,
    Equity,
    Commodity,
    Fx,
    Option,
    Crypto,
    Other,
}

impl AssetClass {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Future => "future",
            Self::Equity => "equity",
            Self::Commodity => "commodity",
            Self::Fx => "fx",
            Self::Option => "option",
            Self::Crypto => "crypto",
            Self::Other => "other",
        }
    }
}

impl fmt::Display for AssetClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AssetClass {
    type Err = StorageError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "future" => Ok(Self::Future),
            "equity" => Ok(Self::Equity),
            "commodity" => Ok(Self::Commodity),
            "fx" => Ok(Self::Fx),
            "option" => Ok(Self::Option),
            "crypto" => Ok(Self::Crypto),
            "other" => Ok(Self::Other),
            other => Err(StorageError::Validation {
                field: "asset_class",
                detail: format!(
                    "unsupported asset_class '{other}' (expected future, equity, commodity, fx, option, crypto, or other)"
                ),
            }),
        }
    }
}

/// Persisted trading account record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountRecord {
    pub account_id: String,
    pub display_name: String,
    pub account_kind: AccountKind,
    pub base_currency: String,
    pub broker: Option<String>,
    pub is_archived: bool,
    pub notes: Option<String>,
    pub created_at_utc: String,
    pub updated_at_utc: String,
}

/// Input payload for creating a trading account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAccountInput {
    pub account_id: String,
    pub display_name: String,
    pub account_kind: AccountKind,
    pub base_currency: String,
    #[serde(default)]
    pub broker: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

/// Input payload for updating an existing trading account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAccountInput {
    pub account_id: String,
    pub display_name: String,
    pub account_kind: AccountKind,
    pub base_currency: String,
    #[serde(default)]
    pub broker: Option<String>,
    pub is_archived: bool,
    #[serde(default)]
    pub notes: Option<String>,
}

/// Persisted instrument / tradable contract specification.
///
/// Decimal fields (`multiplier`, `tick_size`) are stored in SQLite as exact
/// base-10 `TEXT` strings, never `REAL`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstrumentRecord {
    pub symbol: String,
    pub root_symbol: String,
    pub name: String,
    pub asset_class: AssetClass,
    pub currency: String,
    pub multiplier: String,
    pub tick_size: Option<String>,
    pub created_at_utc: String,
    pub updated_at_utc: String,
}

impl InstrumentRecord {
    /// Converts this stored instrument record into a [`ContractSpec`] for
    /// `filljournal-calc`.
    pub fn to_contract_spec(&self) -> Result<ContractSpec, StorageError> {
        let multiplier = parse_contract_multiplier(&self.multiplier).map_err(|err| {
            StorageError::CorruptData {
                context: "instruments.multiplier",
                detail: format!("instrument '{}': {err}", self.symbol),
            }
        })?;
        Ok(ContractSpec {
            contract: self.symbol.clone(),
            instrument: self.root_symbol.clone(),
            currency: self.currency.clone(),
            multiplier,
        })
    }
}

/// Input payload for creating an instrument / contract specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInstrumentInput {
    pub symbol: String,
    #[serde(default)]
    pub root_symbol: Option<String>,
    pub name: String,
    pub asset_class: AssetClass,
    pub currency: String,
    pub multiplier: String,
    #[serde(default)]
    pub tick_size: Option<String>,
}

/// Input payload for updating an existing instrument / contract specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInstrumentInput {
    pub symbol: String,
    pub root_symbol: String,
    pub name: String,
    pub asset_class: AssetClass,
    pub currency: String,
    pub multiplier: String,
    #[serde(default)]
    pub tick_size: Option<String>,
}

/// Input payload for storing a single execution fill.
///
/// Numeric fields are passed as exact base-10 decimal strings and validated
/// using `filljournal-calc` parsers before storage. Omitted `commission` or
/// `fee` values remain `None` (`NULL` in SQLite) and are never coerced to zero.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewFillInput {
    pub fill_id: String,
    #[serde(default)]
    pub order_id: Option<String>,
    #[serde(default)]
    pub sequence: Option<u64>,
    pub timestamp_utc: String,
    pub account_id: String,
    pub contract: String,
    pub side: Side,
    pub quantity: String,
    pub price: String,
    #[serde(default)]
    pub commission: Option<String>,
    #[serde(default)]
    pub fee: Option<String>,
}

/// Persisted execution fill record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredFill {
    pub id: i64,
    pub fill_id: String,
    pub order_id: Option<String>,
    pub sequence: Option<u64>,
    pub timestamp_utc: String,
    pub account_id: String,
    pub contract: String,
    pub side: Side,
    pub quantity: String,
    pub price: String,
    pub commission: Option<String>,
    pub fee: Option<String>,
    #[serde(default)]
    pub import_batch_id: Option<String>,
    pub created_at_utc: String,
}

impl StoredFill {
    /// Converts this stored fill into a [`Fill`] input for `filljournal-calc`.
    pub fn to_calc_fill(&self) -> Result<Fill, StorageError> {
        let timestamp_utc =
            UtcTimestamp::parse_rfc3339_utc(&self.timestamp_utc).map_err(|err| {
                StorageError::CorruptData {
                    context: "fills.timestamp_utc",
                    detail: format!("fill row {}: {err}", self.id),
                }
            })?;
        let quantity =
            parse_fill_quantity(&self.quantity).map_err(|err| StorageError::CorruptData {
                context: "fills.quantity",
                detail: format!("fill row {}: {err}", self.id),
            })?;
        let price = parse_fill_price(&self.price).map_err(|err| StorageError::CorruptData {
            context: "fills.price",
            detail: format!("fill row {}: {err}", self.id),
        })?;
        let commission = match &self.commission {
            None => None,
            Some(text) => Some(
                parse_fill_cost(text).map_err(|err| StorageError::CorruptData {
                    context: "fills.commission",
                    detail: format!("fill row {}: {err}", self.id),
                })?,
            ),
        };
        let fee = match &self.fee {
            None => None,
            Some(text) => Some(
                parse_fill_cost(text).map_err(|err| StorageError::CorruptData {
                    context: "fills.fee",
                    detail: format!("fill row {}: {err}", self.id),
                })?,
            ),
        };

        Ok(Fill {
            fill_id: self.fill_id.clone(),
            order_id: self.order_id.clone(),
            sequence: self.sequence,
            timestamp_utc,
            account_id: self.account_id.clone(),
            contract: self.contract.clone(),
            side: self.side,
            quantity,
            price,
            commission,
            fee,
        })
    }
}

/// Stable opening-fill anchor identifying a trade slot by account, contract,
/// and opening fill ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeRiskAnchor {
    pub account_id: String,
    pub contract: String,
    pub opening_fill_id: String,
}

/// Canonical opening identity of a trade.
///
/// Uniquely identifies both *which* execution fill opened the trade and *how*
/// that fill opened it (position side, opening leg role, allocated opening
/// quantity, and contract currency).
///
/// Used identically across:
/// - Stored `trade_risks` matching during recalculation
/// - Transaction-level validation when saving or clearing trade risk
/// - Trade Detail selection and unsaved risk draft binding in the UI
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TradeIdentity {
    pub account_id: String,
    pub contract: String,
    pub opening_fill_id: String,
    pub opening_side: PositionSide,
    pub opening_role: LegRole,
    pub opening_quantity: String,
    pub currency: String,
}

impl TradeIdentity {
    /// Extracts the canonical opening identity from a calculated [`Trade`].
    pub fn from_trade(trade: &Trade) -> Result<Self, StorageError> {
        let opening_leg = trade
            .legs
            .first()
            .ok_or_else(|| StorageError::CorruptData {
                context: "Trade.legs",
                detail: format!("trade '{}' has no opening leg", trade.trade_id),
            })?;
        Ok(Self {
            account_id: trade.account_id.clone(),
            contract: trade.contract.clone(),
            opening_fill_id: opening_leg.fill_id.clone(),
            opening_side: trade.side,
            opening_role: opening_leg.role,
            opening_quantity: canonical_decimal_string(opening_leg.quantity),
            currency: trade.currency.clone(),
        })
    }

    /// Returns the `(account_id, contract, opening_fill_id)` anchor portion of
    /// this trade identity.
    pub fn anchor(&self) -> TradeRiskAnchor {
        TradeRiskAnchor {
            account_id: self.account_id.clone(),
            contract: self.contract.clone(),
            opening_fill_id: self.opening_fill_id.clone(),
        }
    }

    /// Validates every field of this trade identity and parses its exact
    /// base-10 `opening_quantity`.
    pub(crate) fn validate_and_parse_quantity(&self) -> Result<Decimal, StorageError> {
        validate_identifier("account_id", &self.account_id)?;
        validate_identifier("contract", &self.contract)?;
        validate_identifier("opening_fill_id", &self.opening_fill_id)?;
        validate_currency("currency", &self.currency)?;
        if !matches!(self.opening_role, LegRole::Open | LegRole::ReversalOpen) {
            return Err(StorageError::Validation {
                field: "opening_role",
                detail: format!(
                    "opening_role must be 'open' or 'reversalOpen', got '{}'",
                    opening_role_label(self.opening_role)
                ),
            });
        }
        parse_fill_quantity(&self.opening_quantity).map_err(|source| StorageError::DecimalParse {
            field: "opening_quantity",
            source,
        })
    }

    /// Returns `true` if and only if both identities refer to the same opening
    /// fill with identical opening side, opening role, exact base-10 opening
    /// quantity, and currency.
    pub fn matches(&self, other: &Self) -> Result<bool, StorageError> {
        let lhs_qty = self.validate_and_parse_quantity()?;
        let rhs_qty = other.validate_and_parse_quantity()?;
        Ok(self.account_id == other.account_id
            && self.contract == other.contract
            && self.opening_fill_id == other.opening_fill_id
            && self.opening_side == other.opening_side
            && self.opening_role == other.opening_role
            && lhs_qty == rhs_qty
            && self.currency == other.currency)
    }
}

fn opening_side_label(side: PositionSide) -> &'static str {
    match side {
        PositionSide::Long => "long",
        PositionSide::Short => "short",
    }
}

fn opening_role_label(role: LegRole) -> &'static str {
    match role {
        LegRole::Open => "open",
        LegRole::Add => "add",
        LegRole::PartialClose => "partialClose",
        LegRole::Close => "close",
        LegRole::ReversalClose => "reversalClose",
        LegRole::ReversalOpen => "reversalOpen",
    }
}

impl fmt::Display for TradeIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}:{} ({} {} qty {} {})",
            self.account_id,
            self.contract,
            self.opening_fill_id,
            opening_side_label(self.opening_side),
            opening_role_label(self.opening_role),
            self.opening_quantity,
            self.currency
        )
    }
}

/// Input payload for setting or updating user-provided initial monetary risk on
/// a trade verified by its full [`TradeIdentity`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TradeRiskInput {
    pub expected_identity: TradeIdentity,
    #[serde(default)]
    pub initial_risk: Option<String>,
}

/// Persisted trade initial-risk record anchored to the trade's canonical
/// [`TradeIdentity`].
///
/// `trade_id` reflects the current recalculated positional trade ID when the
/// stored [`TradeIdentity`] matches an active trade, or `None` when historical
/// fill edits invalidated the association so risk is never silently transferred
/// to another or materially changed trade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredTradeRisk {
    pub trade_id: Option<String>,
    pub account_id: String,
    pub contract: String,
    pub opening_fill_id: String,
    pub trade_identity: TradeIdentity,
    pub currency: String,
    pub initial_risk: Option<String>,
    pub updated_at_utc: String,
}

impl StoredTradeRisk {
    /// Converts this stored trade risk into a [`TradeRisk`] input for
    /// `filljournal-calc` targeting the resolved `trade_id`.
    pub fn to_calc_trade_risk_for(&self, trade_id: String) -> Result<TradeRisk, StorageError> {
        let initial_risk = match &self.initial_risk {
            None => None,
            Some(text) => {
                Some(
                    parse_initial_risk(text).map_err(|err| StorageError::CorruptData {
                        context: "trade_risks.initial_risk",
                        detail: format!(
                            "anchor ({}, {}, {}): {err}",
                            self.account_id, self.contract, self.opening_fill_id
                        ),
                    })?,
                )
            }
        };
        Ok(TradeRisk {
            trade_id,
            currency: self.currency.clone(),
            initial_risk,
        })
    }
}

/// High-level summary of the local SQLite journal database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalInfo {
    pub schema_version: u32,
    pub journal_mode: String,
    pub foreign_keys_enabled: bool,
    pub account_count: u64,
    pub instrument_count: u64,
    pub fill_count: u64,
    pub trade_count: u64,
    pub open_position_count: u64,
}

/// Stored or built-in declarative JSON column mapping record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredImportMapping {
    pub mapping_id: String,
    pub name: String,
    pub description: Option<String>,
    pub source_format: String,
    pub row_mode: RowMode,
    pub mapping_schema_version: u32,
    pub mapping_json: String,
    pub is_built_in: bool,
    pub created_at_utc: Option<String>,
    pub updated_at_utc: Option<String>,
}

/// Input payload for saving (creating or updating) a user-defined declarative
/// JSON column mapping in SQLite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveImportMappingInput {
    pub mapping_json: String,
}

/// Lifecycle state of a persisted import batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportBatchStatus {
    Committed,
    Undone,
}

impl ImportBatchStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Committed => "committed",
            Self::Undone => "undone",
        }
    }
}

impl fmt::Display for ImportBatchStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ImportBatchStatus {
    type Err = StorageError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "committed" => Ok(Self::Committed),
            "undone" => Ok(Self::Undone),
            other => Err(StorageError::CorruptData {
                context: "import_batches.status",
                detail: format!("invalid import batch status '{other}'"),
            }),
        }
    }
}

/// Per-account execution count recorded for an import batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportBatchAccountSummary {
    pub account_id: String,
    pub imported_executions: u64,
}

/// Persisted import batch audit record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportBatchRecord {
    pub batch_id: String,
    pub importer_id: String,
    pub mapping_id: String,
    pub mapping_name: String,
    pub row_mode: RowMode,
    pub source_label: String,
    pub source_sha256: String,
    pub file_size_bytes: u64,
    pub total_data_rows: u64,
    pub imported_executions: u64,
    pub duplicate_in_database_executions: u64,
    pub duplicate_in_file_executions: u64,
    pub status: ImportBatchStatus,
    pub imported_at_utc: String,
    pub undone_at_utc: Option<String>,
    pub accounts: Vec<ImportBatchAccountSummary>,
}

/// Precondition binding an import confirmation to the preceding Phase 8
/// read-only preview snapshot.
///
/// All three fingerprints (`expectedDatabaseStateFingerprint`,
/// `expectedSourceSha256`, and `expectedDecisionFingerprint`) are mandatory so
/// confirmation cannot accept a different CSV input, mapping, or decision than
/// the preview the user approved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportConfirmationExpectation {
    /// Required `database_state_fingerprint` observed during the preceding
    /// read-only preview. Confirmation rejects any write if the database state
    /// has changed since preview.
    pub expected_database_state_fingerprint: String,
    /// Required `source_sha256` observed during preview. Confirmation rejects
    /// any write if the CSV input bytes changed since preview.
    pub expected_source_sha256: String,
    /// Required `decision_fingerprint` observed during preview. Confirmation
    /// verifies that re-running Phase 8 preview decision logic inside the
    /// write transaction yields the exact same import decision.
    pub expected_decision_fingerprint: String,
}

impl ImportConfirmationExpectation {
    /// Builds a strict confirmation expectation directly from a Phase 8
    /// [`ImportPreviewResult`] produced against a [`crate::JournalStore`].
    pub fn from_preview(preview: &ImportPreviewResult) -> Result<Self, StorageError> {
        let expected_database_state_fingerprint =
            preview.database_state_fingerprint.clone().ok_or_else(|| {
                StorageError::Validation {
                    field: "expected_database_state_fingerprint",
                    detail:
                        "preview result does not contain a database state fingerprint; run preview against a JournalStore"
                            .to_string(),
                }
            })?;
        Ok(Self {
            expected_database_state_fingerprint,
            expected_source_sha256: preview.source_sha256.clone(),
            expected_decision_fingerprint: preview.decision_fingerprint.clone(),
        })
    }
}

/// Outcome classification of a confirmed CSV import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportCommitStatus {
    /// The import batch, new executions, and recalculated derived tables were
    /// committed atomically in one transaction.
    Committed,
    /// Re-running preview decision logic found zero new executions (for
    /// example, all rows were already present in the database). No database
    /// rows were added or modified.
    NoNewExecutions,
}

/// Complete deterministic result returned after confirming a CSV import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportCommitResult {
    pub status: ImportCommitStatus,
    pub batch: Option<ImportBatchRecord>,
    pub imported_executions: u64,
    pub duplicate_in_database_executions: u64,
    pub duplicate_in_file_executions: u64,
    pub affected_accounts: Vec<String>,
    pub calculation: Option<CalculationOutput>,
    pub database_state_fingerprint: String,
}

/// Complete deterministic result returned after atomically undoing a committed
/// import batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoImportBatchResult {
    pub batch: ImportBatchRecord,
    pub removed_executions: u64,
    pub affected_accounts: Vec<String>,
    pub calculation: CalculationOutput,
    pub database_state_fingerprint: String,
}

/// Default page size for paginated trade log queries.
pub const DEFAULT_TRADE_LOG_PAGE_SIZE: u32 = 25;

/// Maximum page size accepted by paginated trade log queries.
pub const MAX_TRADE_LOG_PAGE_SIZE: u32 = 200;

fn default_trade_log_page() -> u32 {
    1
}

fn default_trade_log_page_size() -> u32 {
    DEFAULT_TRADE_LOG_PAGE_SIZE
}

/// Sortable columns supported by [`crate::JournalStore::query_trades`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TradeSortField {
    #[default]
    OpenedAt,
    ClosedAt,
    AccountId,
    Contract,
    Side,
    Status,
    EntryQuantity,
    RealizedGrossPnl,
    RealizedCost,
    RealizedNetPnl,
    RMultiple,
}

/// Sort direction for [`TradeLogQuery`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortDirection {
    Asc,
    #[default]
    Desc,
}

/// Lightweight tag descriptor attached to trades.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagSummary {
    pub tag_id: i64,
    pub name: String,
}

/// Persisted reusable tag record together with the count of active trades
/// currently carrying this tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagRecord {
    pub tag_id: i64,
    pub name: String,
    pub trade_count: u64,
    pub created_at_utc: String,
    pub updated_at_utc: String,
}

/// Input payload for creating a reusable trade tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateTagInput {
    pub name: String,
}

/// Input payload for renaming an existing trade tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameTagInput {
    pub tag_id: i64,
    pub name: String,
}

/// Input payload for attaching or detaching a tag on a trade verified by its
/// full canonical [`TradeIdentity`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TradeTagMutationInput {
    pub expected_identity: TradeIdentity,
    pub tag_id: i64,
}

/// Persisted trade note anchored to a trade's stable opening-fill identity
/// `(account_id, contract, opening_fill_id)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeNoteRecord {
    pub account_id: String,
    pub contract: String,
    pub opening_fill_id: String,
    pub body: String,
    pub created_at_utc: String,
    pub updated_at_utc: String,
}

/// Input payload for creating or updating a note on a trade verified by its
/// full canonical [`TradeIdentity`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTradeNoteInput {
    pub expected_identity: TradeIdentity,
    pub body: String,
}

/// Complete tags and note annotations bound to a live trade verified by its
/// canonical [`TradeIdentity`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeAnnotations {
    pub trade_identity: TradeIdentity,
    pub tags: Vec<TagSummary>,
    pub note: Option<TradeNoteRecord>,
}

/// Multi-tag filter matching semantics for [`TradeLogQuery`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TagFilterMode {
    #[default]
    All,
    Any,
}

/// Paginated, sorted, and filtered query parameters for stored trades.
///
/// Date bounds accept either a UTC calendar date (`YYYY-MM-DD`, inclusive of
/// the full UTC day) or a strict RFC 3339 UTC timestamp (`...Z` or `+00:00`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TradeLogQuery {
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub instrument: Option<String>,
    #[serde(default)]
    pub status: Option<TradeStatus>,
    #[serde(default)]
    pub date_from: Option<String>,
    #[serde(default)]
    pub date_to: Option<String>,
    #[serde(default)]
    pub tag_ids: Vec<i64>,
    #[serde(default)]
    pub tag_match_mode: TagFilterMode,
    #[serde(default)]
    pub sort_by: TradeSortField,
    #[serde(default)]
    pub sort_direction: SortDirection,
    #[serde(default = "default_trade_log_page")]
    pub page: u32,
    #[serde(default = "default_trade_log_page_size")]
    pub page_size: u32,
}

impl Default for TradeLogQuery {
    fn default() -> Self {
        Self {
            account_id: None,
            instrument: None,
            status: None,
            date_from: None,
            date_to: None,
            tag_ids: Vec::new(),
            tag_match_mode: TagFilterMode::default(),
            sort_by: TradeSortField::default(),
            sort_direction: SortDirection::default(),
            page: default_trade_log_page(),
            page_size: default_trade_log_page_size(),
        }
    }
}

fn default_separate_simulation_accounts() -> bool {
    true
}

/// Filtered query parameters for [`crate::JournalStore::query_report`].
///
/// Shares the exact same filter fields (`account_id`, `instrument`, `status`,
/// `date_from`, `date_to`, `tag_ids`, `tag_match_mode`) as [`TradeLogQuery`] so
/// report totals match trade log totals for the same filter. Simulation
/// accounts are separated by default (`separate_simulation_accounts = true`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TradeReportQuery {
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub instrument: Option<String>,
    #[serde(default)]
    pub status: Option<TradeStatus>,
    #[serde(default)]
    pub date_from: Option<String>,
    #[serde(default)]
    pub date_to: Option<String>,
    #[serde(default)]
    pub tag_ids: Vec<i64>,
    #[serde(default)]
    pub tag_match_mode: TagFilterMode,
    #[serde(default = "default_separate_simulation_accounts")]
    pub separate_simulation_accounts: bool,
}

impl Default for TradeReportQuery {
    fn default() -> Self {
        Self {
            account_id: None,
            instrument: None,
            status: None,
            date_from: None,
            date_to: None,
            tag_ids: Vec::new(),
            tag_match_mode: TagFilterMode::default(),
            separate_simulation_accounts: default_separate_simulation_accounts(),
        }
    }
}

/// Single stored trade row returned in a [`TradeLogPage`].
///
/// All monetary, quantity, price, cost, P&L, and R values are exact outputs
/// produced by `filljournal-calc` and stored in SQLite `TEXT` columns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeLogEntry {
    pub trade_id: String,
    pub account_id: String,
    pub contract: String,
    pub instrument: String,
    pub currency: String,
    pub contract_multiplier: Decimal,
    pub side: PositionSide,
    pub status: TradeStatus,
    pub opened_at: UtcTimestamp,
    pub closed_at: Option<UtcTimestamp>,
    pub opening_fill_id: String,
    pub trade_identity: TradeIdentity,
    pub entry_quantity: Decimal,
    pub exit_quantity: Decimal,
    pub open_quantity: Decimal,
    pub max_quantity: Decimal,
    pub average_entry_price: Decimal,
    pub open_average_entry_price: Option<Decimal>,
    pub average_exit_price: Option<Decimal>,
    pub entry_notional: Decimal,
    pub exit_notional: Decimal,
    pub realized_gross_pnl: Decimal,
    pub realized_commission: MonetaryAmount,
    pub realized_fee: MonetaryAmount,
    pub realized_cost: MonetaryAmount,
    pub realized_net_pnl: MonetaryAmount,
    pub open_commission: MonetaryAmount,
    pub open_fee: MonetaryAmount,
    pub open_cost: MonetaryAmount,
    pub initial_risk: Option<Decimal>,
    pub r_multiple: RMultiple,
    pub has_missing_fee: bool,
    pub has_missing_cost: bool,
    pub execution_count: u64,
    #[serde(default)]
    pub tags: Vec<TagSummary>,
    #[serde(default)]
    pub has_note: bool,
}

/// Paginated response returned by [`crate::JournalStore::query_trades`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeLogPage {
    pub items: Vec<TradeLogEntry>,
    pub page: u32,
    pub page_size: u32,
    pub total_items: u64,
    pub total_pages: u32,
    pub has_previous_page: bool,
    pub has_next_page: bool,
    pub account_ids: Vec<String>,
    pub instruments: Vec<String>,
}

/// Parses an inclusive UTC date/timestamp filter bound (`YYYY-MM-DD` or strict
/// RFC 3339 UTC timestamp).
pub(crate) fn parse_utc_date_bound(
    field: &'static str,
    raw: &str,
    end_of_day: bool,
) -> Result<UtcTimestamp, StorageError> {
    if raw.trim().is_empty() {
        return Err(StorageError::Validation {
            field,
            detail: "date filter must not be empty".to_string(),
        });
    }
    if raw != raw.trim() {
        return Err(StorageError::Validation {
            field,
            detail: "date filter must not contain leading or trailing whitespace".to_string(),
        });
    }

    let bytes = raw.as_bytes();
    if bytes.len() == 10
        && raw.is_ascii()
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[0..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        let year = raw[0..4]
            .parse::<i32>()
            .map_err(|_| StorageError::Validation {
                field,
                detail: format!("invalid UTC date '{raw}'"),
            })?;
        let month = raw[5..7]
            .parse::<u8>()
            .map_err(|_| StorageError::Validation {
                field,
                detail: format!("invalid UTC date '{raw}'"),
            })?;
        let day = raw[8..10]
            .parse::<u8>()
            .map_err(|_| StorageError::Validation {
                field,
                detail: format!("invalid UTC date '{raw}'"),
            })?;
        let (hour, minute, second, nanos) = if end_of_day {
            (23, 59, 59, 999_999_999)
        } else {
            (0, 0, 0, 0)
        };
        return UtcTimestamp::from_ymd_hms_nanos(year, month, day, hour, minute, second, nanos)
            .map_err(|source| StorageError::TimestampParse { field, source });
    }

    UtcTimestamp::parse_rfc3339_utc(raw)
        .map_err(|source| StorageError::TimestampParse { field, source })
}

pub(crate) fn validate_identifier(field: &'static str, value: &str) -> Result<(), StorageError> {
    if value.trim().is_empty() {
        return Err(StorageError::Validation {
            field,
            detail: "must not be empty".to_string(),
        });
    }
    if value != value.trim() {
        return Err(StorageError::Validation {
            field,
            detail: "must not contain leading or trailing whitespace".to_string(),
        });
    }
    if value.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(StorageError::Validation {
            field,
            detail: "must not contain ASCII control characters".to_string(),
        });
    }
    Ok(())
}

pub(crate) fn validate_non_empty_text(
    field: &'static str,
    value: &str,
) -> Result<String, StorageError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(StorageError::Validation {
            field,
            detail: "must not be empty".to_string(),
        });
    }
    Ok(trimmed.to_string())
}

/// Validates a tag ID as a positive safe integer across SQLite and JS IPC.
pub(crate) fn validate_tag_id(field: &'static str, tag_id: i64) -> Result<i64, StorageError> {
    if tag_id <= 0 {
        return Err(StorageError::Validation {
            field,
            detail: "tag_id must be a positive integer".to_string(),
        });
    }
    if (tag_id as u64) > MAX_SAFE_SEQUENCE {
        return Err(StorageError::Validation {
            field,
            detail: format!("tag_id {tag_id} exceeds maximum safe IPC integer {MAX_SAFE_SEQUENCE}"),
        });
    }
    Ok(tag_id)
}

/// Validates and trims a trade tag name, returning `(display_name, normalized_name)`.
pub(crate) fn validate_tag_name(
    field: &'static str,
    raw: &str,
) -> Result<(String, String), StorageError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(StorageError::Validation {
            field,
            detail: "tag name must not be empty".to_string(),
        });
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(StorageError::Validation {
            field,
            detail: "tag name must not contain ASCII control characters".to_string(),
        });
    }
    if trimmed.chars().count() > MAX_TAG_NAME_CHARS {
        return Err(StorageError::Validation {
            field,
            detail: format!("tag name must be at most {MAX_TAG_NAME_CHARS} characters"),
        });
    }
    let normalized = trimmed.to_lowercase();
    Ok((trimmed.to_string(), normalized))
}

/// Validates a trade note body without altering formatting or escaping content.
pub(crate) fn validate_trade_note_body(field: &'static str, raw: &str) -> Result<(), StorageError> {
    if raw.trim().is_empty() {
        return Err(StorageError::Validation {
            field,
            detail: "trade note must not be empty; use delete_trade_note to clear it".to_string(),
        });
    }
    if raw.as_bytes().contains(&0) {
        return Err(StorageError::Validation {
            field,
            detail: "trade note must not contain NUL bytes".to_string(),
        });
    }
    if raw.len() > MAX_TRADE_NOTE_BYTES {
        return Err(StorageError::Validation {
            field,
            detail: format!("trade note exceeds maximum length of {MAX_TRADE_NOTE_BYTES} bytes"),
        });
    }
    Ok(())
}

pub(crate) fn normalize_optional_text(value: Option<&str>) -> Option<String> {
    value.and_then(|raw| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

/// Validates a canonical uppercase ASCII currency code using the same rule as
/// `filljournal-calc`.
pub(crate) fn validate_currency(field: &'static str, value: &str) -> Result<(), StorageError> {
    if value.trim().is_empty() {
        return Err(StorageError::Validation {
            field,
            detail: "currency must not be empty".to_string(),
        });
    }
    if !value
        .bytes()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        || !value.bytes().any(|b| b.is_ascii_uppercase())
    {
        return Err(StorageError::Validation {
            field,
            detail: format!(
                "currency '{value}' must be a non-empty uppercase ASCII code with no whitespace"
            ),
        });
    }
    Ok(())
}

/// Formats a validated `Decimal` as a canonical base-10 string without `-0`.
pub(crate) fn canonical_decimal_string(mut value: Decimal) -> String {
    if value.is_zero() {
        value.set_sign_positive(true);
    }
    value.to_string()
}

pub(crate) fn parse_tick_size(input: &str) -> Result<Decimal, DecimalParseError> {
    let value = parse_exact_input_decimal(input)?;
    if value <= Decimal::ZERO || value > MAX_FILL_PRICE {
        return Err(DecimalParseError::OutOfBounds {
            field: "tick_size",
            value,
            min: Decimal::ZERO,
            max: MAX_FILL_PRICE,
            min_inclusive: false,
        });
    }
    Ok(value)
}

pub(crate) fn validate_sequence(sequence: Option<u64>) -> Result<Option<i64>, StorageError> {
    match sequence {
        None => Ok(None),
        Some(value) if value > MAX_SAFE_SEQUENCE => Err(StorageError::Validation {
            field: "sequence",
            detail: format!(
                "sequence {value} exceeds maximum safe IPC integer {MAX_SAFE_SEQUENCE}"
            ),
        }),
        Some(value) => i64::try_from(value)
            .map(Some)
            .map_err(|_| StorageError::Validation {
                field: "sequence",
                detail: format!("sequence {value} exceeds SQLite signed 64-bit integer range"),
            }),
    }
}

/// Decodes a single percent-encoded segment produced by `filljournal-calc`'s
/// `format_trade_id` (`%3A` -> `:`, `%25` -> `%`) in a single left-to-right pass.
pub(crate) fn decode_trade_id_segment(segment: &str) -> Option<String> {
    let bytes = segment.as_bytes();
    let mut out = String::with_capacity(segment.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            match &bytes[i + 1..i + 3] {
                b"25" => out.push('%'),
                b"3A" | b"3a" => out.push(':'),
                _ => return None,
            }
            i += 3;
        } else {
            let ch = segment[i..].chars().next()?;
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    Some(out)
}

/// Parses the `(account_id, contract, trade_seq)` tuple encoded in a
/// `filljournal-calc` trade ID (`<encoded_account>:<encoded_contract>:<seq>`).
pub(crate) fn parse_trade_id_parts(trade_id: &str) -> Option<(String, String, u64)> {
    let mut parts = trade_id.split(':');
    let enc_account = parts.next()?;
    let enc_contract = parts.next()?;
    let seq_str = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let account_id = decode_trade_id_segment(enc_account)?;
    let contract = decode_trade_id_segment(enc_contract)?;
    let seq = seq_str.parse::<u64>().ok()?;
    if seq == 0 {
        return None;
    }
    Some((account_id, contract, seq))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_escaped_trade_id_segments_in_single_pass() {
        assert_eq!(
            parse_trade_id_parts("DEMO-A:SYN-IDX:1"),
            Some(("DEMO-A".to_string(), "SYN-IDX".to_string(), 1))
        );
        assert_eq!(
            parse_trade_id_parts("ACC%3A1:CON%253A2:42"),
            Some(("ACC:1".to_string(), "CON%3A2".to_string(), 42))
        );
        assert_eq!(parse_trade_id_parts("INVALID"), None);
        assert_eq!(parse_trade_id_parts("A:B:0"), None);
    }
}
