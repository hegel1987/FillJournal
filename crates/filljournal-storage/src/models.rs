use std::fmt;
use std::str::FromStr;

use filljournal_calc::{
    parse_contract_multiplier, parse_exact_input_decimal, parse_fill_cost, parse_fill_price,
    parse_fill_quantity, parse_initial_risk, ContractSpec, Decimal, DecimalParseError, Fill, Side,
    TradeRisk, UtcTimestamp, MAX_FILL_PRICE,
};
use filljournal_import::RowMode;
use serde::{Deserialize, Serialize};

use crate::error::StorageError;

/// Maximum execution sequence number supported across SQLite and JSON/JavaScript
/// IPC (`2^53 - 1`, IEEE-754 `Number.MAX_SAFE_INTEGER`).
///
/// Sequences larger than this value would lose precision in JavaScript `number`
/// payloads, so storage rejects them explicitly rather than rounding.
pub const MAX_SAFE_SEQUENCE: u64 = (1_u64 << 53) - 1;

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

/// Stable opening-fill identity anchoring a stored trade risk to a specific
/// account, contract, and opening fill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeRiskAnchor {
    pub account_id: String,
    pub contract: String,
    pub opening_fill_id: String,
}

/// Input payload for setting or updating user-provided initial monetary risk on
/// a trade identified by its stable opening-fill anchor
/// `(account_id, contract, opening_fill_id)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeRiskInput {
    pub account_id: String,
    pub contract: String,
    pub opening_fill_id: String,
    pub currency: String,
    #[serde(default)]
    pub initial_risk: Option<String>,
}

/// Persisted trade initial-risk record anchored to the trade's stable opening
/// fill `(account_id, contract, opening_fill_id)` and opening leg fingerprint.
///
/// `trade_id` reflects the current recalculated positional trade ID when the
/// opening anchor matches an active trade, or `None` when historical fill edits
/// invalidated the association so risk is never silently transferred to another
/// trade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredTradeRisk {
    pub trade_id: Option<String>,
    pub account_id: String,
    pub contract: String,
    pub opening_fill_id: String,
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
