use std::cmp::Ordering;
use std::fmt;

use rust_decimal::Decimal;
use serde::{de, Deserialize, Deserializer, Serialize};

use crate::timestamp::UtcTimestamp;

/// Maximum fractional decimal scale accepted on intake (`10` decimal places).
///
/// Quantities, prices, contract multipliers, commissions, and fees with more
/// than 10 fractional digits are rejected before any rounding can occur.
pub const MAX_INPUT_SCALE: u32 = 10;

/// Maximum accepted fill quantity on intake (`1_000_000_000`, i.e. `1e9`).
///
/// Quantities must satisfy `0 < quantity <= MAX_FILL_QUANTITY` with scale `<= 10`.
pub const MAX_FILL_QUANTITY: Decimal = Decimal::from_parts(1_000_000_000, 0, 0, false, 0);

/// Maximum accepted fill price on intake (`1_000_000_000`, i.e. `1e9`).
///
/// Prices must satisfy `0 < price <= MAX_FILL_PRICE` with scale `<= 10`.
pub const MAX_FILL_PRICE: Decimal = Decimal::from_parts(1_000_000_000, 0, 0, false, 0);

/// Maximum accepted commission or fee on intake (`1_000_000_000_000`, i.e. `1e12`).
///
/// Commissions and fees, when present, must satisfy `0 <= value <= MAX_FILL_COST`
/// with scale `<= 10`.
pub const MAX_FILL_COST: Decimal = Decimal::from_parts(0xD4A5_1000, 0x0000_00E8, 0, false, 0);

/// Maximum accepted user-provided initial monetary risk on intake
/// (`1_000_000_000_000`, i.e. `1e12`).
///
/// Initial monetary risk, when present, must satisfy `0 <= risk <= MAX_INITIAL_RISK`
/// with scale `<= 10`. A missing (`None`) or zero (`Some(0)`) risk is valid and
/// yields [`RMultiple::NotCalculable`], never zero and never an error.
pub const MAX_INITIAL_RISK: Decimal = MAX_FILL_COST;

/// Minimum accepted contract multiplier on intake (`0.000001`, i.e. `1e-6`).
///
/// Contract multipliers must satisfy
/// `MIN_CONTRACT_MULTIPLIER <= multiplier <= MAX_CONTRACT_MULTIPLIER` with scale `<= 10`.
pub const MIN_CONTRACT_MULTIPLIER: Decimal = Decimal::from_parts(1, 0, 0, false, 6);

/// Maximum accepted contract multiplier on intake (`100_000`, i.e. `1e5`).
///
/// Combined with [`MAX_FILL_QUANTITY`] (`1e9`) and [`MAX_FILL_PRICE`] (`1e9`),
/// a single fill's notional is at most `1e9 * 1e9 * 1e5 = 1e23`. Since
/// `Decimal::MAX = 79_228_162_514_264_337_593_543_950_335` (`~7.9228e28`),
/// up to `792_281` consecutive maximum-notional fills fit before `Decimal::MAX`
/// is reached (`floor(Decimal::MAX / 1e23) = 792_281`).
pub const MAX_CONTRACT_MULTIPLIER: Decimal = Decimal::from_parts(100_000, 0, 0, false, 0);

/// Maximum number of consecutive worst-case fills (`qty = 1e9`, `price = 1e9`,
/// `multiplier = 1e5`, notional `1e23` each) whose accumulated notional fits
/// within `Decimal::MAX` (`floor(Decimal::MAX / 1e23)`).
pub const MAX_WORST_CASE_FILLS_BEFORE_NOTIONAL_OVERFLOW: u64 = 792_281;

/// Errors returned by exact decimal string parsing helpers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecimalParseError {
    InvalidFormat {
        input: String,
    },
    ScaleExceedsMax {
        input: String,
        scale: usize,
        max_scale: u32,
    },
    PrecisionOrRangeOverflow {
        input: String,
    },
    OutOfBounds {
        field: &'static str,
        value: Decimal,
        min: Decimal,
        max: Decimal,
        min_inclusive: bool,
    },
}

impl fmt::Display for DecimalParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFormat { input } => {
                write!(f, "invalid base-10 decimal string '{input}'")
            }
            Self::ScaleExceedsMax {
                input,
                scale,
                max_scale,
            } => {
                write!(
                    f,
                    "decimal '{input}' has {scale} fractional digits, exceeding maximum allowed scale {max_scale}"
                )
            }
            Self::PrecisionOrRangeOverflow { input } => {
                write!(
                    f,
                    "decimal '{input}' cannot be parsed losslessly without rounding or overflow"
                )
            }
            Self::OutOfBounds {
                field,
                value,
                min,
                max,
                min_inclusive,
            } => {
                let open = if *min_inclusive { '[' } else { '(' };
                write!(
                    f,
                    "{field} value {value} is outside allowed bounds {open}{min}, {max}]"
                )
            }
        }
    }
}

impl std::error::Error for DecimalParseError {}

/// Parses a base-10 fixed-point decimal string losslessly without rounding,
/// rejecting any input with more than [`MAX_INPUT_SCALE`] (`10`) fractional digits.
///
/// Rejects non-ASCII input, surrounding whitespace, scientific notation, and any
/// value that `Decimal::from_str_exact` cannot represent without rounding (such as
/// `"1000000000000.00000000000000001"`).
pub fn parse_exact_input_decimal(input: &str) -> Result<Decimal, DecimalParseError> {
    if input.is_empty() || !input.is_ascii() {
        return Err(DecimalParseError::InvalidFormat {
            input: input.to_string(),
        });
    }

    let body = input
        .strip_prefix('+')
        .or_else(|| input.strip_prefix('-'))
        .unwrap_or(input);
    if body.is_empty() {
        return Err(DecimalParseError::InvalidFormat {
            input: input.to_string(),
        });
    }

    let mut parts = body.split('.');
    let int_part = parts.next().unwrap_or("");
    let frac_part = parts.next();
    if parts.next().is_some()
        || int_part.is_empty()
        || !int_part.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(DecimalParseError::InvalidFormat {
            input: input.to_string(),
        });
    }

    if let Some(frac) = frac_part {
        if frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
            return Err(DecimalParseError::InvalidFormat {
                input: input.to_string(),
            });
        }
        if frac.len() > MAX_INPUT_SCALE as usize {
            return Err(DecimalParseError::ScaleExceedsMax {
                input: input.to_string(),
                scale: frac.len(),
                max_scale: MAX_INPUT_SCALE,
            });
        }
    }

    let parsed = Decimal::from_str_exact(input).map_err(|_| {
        DecimalParseError::PrecisionOrRangeOverflow {
            input: input.to_string(),
        }
    })?;

    if parsed.scale() > MAX_INPUT_SCALE {
        return Err(DecimalParseError::ScaleExceedsMax {
            input: input.to_string(),
            scale: parsed.scale() as usize,
            max_scale: MAX_INPUT_SCALE,
        });
    }

    Ok(parsed)
}

/// Parses a fill quantity string losslessly and validates `0 < quantity <= 1e9`
/// with scale `<= 10`.
pub fn parse_fill_quantity(input: &str) -> Result<Decimal, DecimalParseError> {
    let value = parse_exact_input_decimal(input)?;
    if value <= Decimal::ZERO || value > MAX_FILL_QUANTITY {
        return Err(DecimalParseError::OutOfBounds {
            field: "quantity",
            value,
            min: Decimal::ZERO,
            max: MAX_FILL_QUANTITY,
            min_inclusive: false,
        });
    }
    Ok(value)
}

/// Parses a fill price string losslessly and validates `0 < price <= 1e9`
/// with scale `<= 10`.
pub fn parse_fill_price(input: &str) -> Result<Decimal, DecimalParseError> {
    let value = parse_exact_input_decimal(input)?;
    if value <= Decimal::ZERO || value > MAX_FILL_PRICE {
        return Err(DecimalParseError::OutOfBounds {
            field: "price",
            value,
            min: Decimal::ZERO,
            max: MAX_FILL_PRICE,
            min_inclusive: false,
        });
    }
    Ok(value)
}

/// Parses a fill commission or fee string losslessly and validates
/// `0 <= cost <= 1e12` with scale `<= 10`.
pub fn parse_fill_cost(input: &str) -> Result<Decimal, DecimalParseError> {
    let value = parse_exact_input_decimal(input)?;
    if value < Decimal::ZERO || value > MAX_FILL_COST {
        return Err(DecimalParseError::OutOfBounds {
            field: "cost",
            value,
            min: Decimal::ZERO,
            max: MAX_FILL_COST,
            min_inclusive: true,
        });
    }
    Ok(value)
}

/// Parses an initial monetary risk string losslessly and validates
/// `0 <= initial_risk <= 1e12` with scale `<= 10`.
pub fn parse_initial_risk(input: &str) -> Result<Decimal, DecimalParseError> {
    let value = parse_exact_input_decimal(input)?;
    if value < Decimal::ZERO || value > MAX_INITIAL_RISK {
        return Err(DecimalParseError::OutOfBounds {
            field: "initial_risk",
            value,
            min: Decimal::ZERO,
            max: MAX_INITIAL_RISK,
            min_inclusive: true,
        });
    }
    Ok(value)
}

/// Parses a contract multiplier string losslessly and validates
/// `1e-6 <= multiplier <= 1e5` with scale `<= 10`.
pub fn parse_contract_multiplier(input: &str) -> Result<Decimal, DecimalParseError> {
    let value = parse_exact_input_decimal(input)?;
    if value < MIN_CONTRACT_MULTIPLIER || value > MAX_CONTRACT_MULTIPLIER {
        return Err(DecimalParseError::OutOfBounds {
            field: "multiplier",
            value,
            min: MIN_CONTRACT_MULTIPLIER,
            max: MAX_CONTRACT_MULTIPLIER,
            min_inclusive: true,
        });
    }
    Ok(value)
}

fn deserialize_exact_quantity<'de, D>(deserializer: D) -> Result<Decimal, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = String::deserialize(deserializer)?;
    parse_fill_quantity(&raw).map_err(de::Error::custom)
}

fn deserialize_exact_price<'de, D>(deserializer: D) -> Result<Decimal, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = String::deserialize(deserializer)?;
    parse_fill_price(&raw).map_err(de::Error::custom)
}

fn deserialize_exact_multiplier<'de, D>(deserializer: D) -> Result<Decimal, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = String::deserialize(deserializer)?;
    parse_contract_multiplier(&raw).map_err(de::Error::custom)
}

fn deserialize_opt_exact_cost<'de, D>(deserializer: D) -> Result<Option<Decimal>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<String>::deserialize(deserializer)?;
    match raw {
        None => Ok(None),
        Some(text) => parse_fill_cost(&text).map(Some).map_err(de::Error::custom),
    }
}

fn deserialize_opt_exact_initial_risk<'de, D>(deserializer: D) -> Result<Option<Decimal>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<String>::deserialize(deserializer)?;
    match raw {
        None => Ok(None),
        Some(text) => parse_initial_risk(&text)
            .map(Some)
            .map_err(de::Error::custom),
    }
}

/// A monetary calculation result that may be unknown when any contributing
/// execution cost component (`commission` or `fee`) was omitted on an input fill.
///
/// A missing cost is never coerced to zero. Instead, both the missing cost and
/// any net result depending on it are explicitly represented as
/// [`MonetaryAmount::Unknown`] (serialized as `{"state": "unknown"}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "camelCase")]
pub enum MonetaryAmount {
    Known(Decimal),
    Unknown,
}

impl MonetaryAmount {
    /// Creates a known monetary amount.
    pub const fn known(value: Decimal) -> Self {
        Self::Known(value)
    }

    /// Returns true if the exact amount is known.
    pub const fn is_known(self) -> bool {
        matches!(self, Self::Known(_))
    }

    /// Returns true if any contributing cost was missing.
    pub const fn is_unknown(self) -> bool {
        matches!(self, Self::Unknown)
    }

    /// Returns `Some(value)` when known, or `None` when unknown.
    pub const fn value(self) -> Option<Decimal> {
        match self {
            Self::Known(value) => Some(value),
            Self::Unknown => None,
        }
    }
}

impl fmt::Display for MonetaryAmount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Known(value) => write!(f, "{value}"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}

/// Realized R-multiple (`realized_net_pnl / initial_risk`).
///
/// - [`RMultiple::Calculated`] when a strictly positive initial monetary risk
///   was provided, the trade has realized exit quantity, and its realized net
///   result is known.
/// - [`RMultiple::NotCalculable`] when initial monetary risk is missing or
///   zero, or when no quantity has been realized yet. This is an empty
///   "not calculable" state—never zero and never an error.
/// - [`RMultiple::Unknown`] when a positive initial monetary risk was provided
///   for a trade with realized exit quantity, but realized net P&L is unknown
///   because a contributing execution cost was missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "camelCase")]
pub enum RMultiple {
    Calculated(Decimal),
    NotCalculable,
    Unknown,
}

impl RMultiple {
    /// Creates a calculated R-multiple.
    pub const fn calculated(value: Decimal) -> Self {
        Self::Calculated(value)
    }

    /// Returns true if R was calculated to an exact decimal value.
    pub const fn is_calculated(self) -> bool {
        matches!(self, Self::Calculated(_))
    }

    /// Returns true if R is not calculable (missing or zero initial risk, or no
    /// realized exit quantity).
    pub const fn is_not_calculable(self) -> bool {
        matches!(self, Self::NotCalculable)
    }

    /// Returns true if positive risk was provided but realized net result is
    /// unknown due to a missing cost.
    pub const fn is_unknown(self) -> bool {
        matches!(self, Self::Unknown)
    }

    /// Returns `Some(value)` when calculated, or `None` when not calculable or unknown.
    pub const fn value(self) -> Option<Decimal> {
        match self {
            Self::Calculated(value) => Some(value),
            Self::NotCalculable | Self::Unknown => None,
        }
    }
}

impl fmt::Display for RMultiple {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Calculated(value) => write!(f, "{value}"),
            Self::NotCalculable => f.write_str("not calculable"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}

/// Execution direction of a single fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Buy,
    Sell,
}

impl Side {
    /// Returns the position direction opened when starting from flat with this fill side.
    pub const fn opens_position_side(self) -> PositionSide {
        match self {
            Self::Buy => PositionSide::Long,
            Self::Sell => PositionSide::Short,
        }
    }
}

/// Direction of a position or trade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PositionSide {
    Long,
    Short,
}

impl PositionSide {
    /// Returns true if a fill of `fill_side` increases this position direction.
    pub const fn increases_with(self, fill_side: Side) -> bool {
        matches!(
            (self, fill_side),
            (Self::Long, Side::Buy) | (Self::Short, Side::Sell)
        )
    }

    /// Returns the opposite position direction.
    pub const fn opposite(self) -> Self {
        match self {
            Self::Long => Self::Short,
            Self::Short => Self::Long,
        }
    }
}

/// Lifecycle state of a [`Trade`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TradeStatus {
    Open,
    Closed,
}

/// Role of an execution leg within a [`Trade`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LegRole {
    /// Opens a new position from flat.
    Open,
    /// Adds quantity in the same direction as the currently open position.
    Add,
    /// Reduces the open position without flattening it.
    PartialClose,
    /// Closes the remaining open position back to flat.
    Close,
    /// Closing half of a single fill that flips a position across flat.
    ReversalClose,
    /// Opening half of a single fill that flips a position across flat.
    ReversalOpen,
}

impl LegRole {
    /// Returns true if this leg opens or increases position size.
    pub const fn is_entry(self) -> bool {
        matches!(self, Self::Open | Self::Add | Self::ReversalOpen)
    }

    /// Returns true if this leg reduces or closes position size.
    pub const fn is_exit(self) -> bool {
        matches!(self, Self::PartialClose | Self::Close | Self::ReversalClose)
    }
}

/// Grouping key for positions and trades: `(account_id, contract)`.
///
/// Two different accounts trading the same instrument or contract always form
/// separate keys; there is never any cross-account merge.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionKey {
    pub account_id: String,
    pub contract: String,
}

impl PositionKey {
    pub fn new(account_id: impl Into<String>, contract: impl Into<String>) -> Self {
        Self {
            account_id: account_id.into(),
            contract: contract.into(),
        }
    }
}

/// Contract metadata required to map a contract to its root instrument,
/// settlement currency, and contract multiplier.
///
/// When deserialized via Serde, `multiplier` must be an exact base-10 decimal
/// string with scale `<=` [`MAX_INPUT_SCALE`] (`10`) within
/// `[MIN_CONTRACT_MULTIPLIER, MAX_CONTRACT_MULTIPLIER]` (`[1e-6, 1e5]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContractSpec {
    /// Specific tradable contract identifier matching [`Fill::contract`].
    pub contract: String,
    /// Root instrument symbol (may equal `contract` for non-expiring instruments).
    pub instrument: String,
    /// Canonical uppercase ASCII settlement/quote currency code (for example `"USD"`, `"EUR"`).
    /// All realized P&L, cost, and summary outputs are kept strictly separate by currency.
    pub currency: String,
    /// Monetary multiplier per 1.0 price point per 1.0 quantity unit (`[1e-6, 1e5]`, scale `<= 10`).
    #[serde(deserialize_with = "deserialize_exact_multiplier")]
    pub multiplier: Decimal,
}

/// User-provided initial monetary risk for a single trade, used to calculate
/// its R-multiple (`realized_net_pnl / initial_risk`) inside the calculation core.
///
/// When `initial_risk` is `None` or `Some(0)`, R is reported as
/// [`RMultiple::NotCalculable`]—never zero and never an error. When deserialized
/// via Serde, `initial_risk` (when non-null) must be an exact base-10 decimal
/// string with scale `<=` [`MAX_INPUT_SCALE`] (`10`) within
/// `[0, MAX_INITIAL_RISK]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeRisk {
    /// Deterministic trade identifier matching [`Trade::trade_id`].
    pub trade_id: String,
    /// Canonical uppercase ASCII currency code; must match the trade's contract currency.
    pub currency: String,
    /// Initial monetary risk in the trade's currency (`None` or `Some(0)` -> not calculable).
    #[serde(default, deserialize_with = "deserialize_opt_exact_initial_risk")]
    pub initial_risk: Option<Decimal>,
}

/// Deterministic total ordering key for fills within an `(account_id, contract)` group.
///
/// Fills are ordered by:
/// 1. `timestamp_utc` ascending (earlier UTC instant first).
/// 2. `sequence` ascending, with `Some(seq)` ordered before `None`, allowing
///    explicit broker or exchange sequence numbers to order same-timestamp fills.
/// 3. `fill_id` ascending (UTF-8 lexicographical byte order) when both
///    `timestamp_utc` and `sequence` are equal.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FillSortKey {
    pub timestamp_utc: UtcTimestamp,
    pub sequence: Option<u64>,
    pub fill_id: String,
}

impl Ord for FillSortKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.timestamp_utc
            .cmp(&other.timestamp_utc)
            .then_with(|| match (self.sequence, other.sequence) {
                (Some(lhs), Some(rhs)) => lhs.cmp(&rhs),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            })
            .then_with(|| self.fill_id.cmp(&other.fill_id))
    }
}

impl PartialOrd for FillSortKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A single execution fill input to the position and trade calculation engine.
///
/// Prices, quantities, commissions, and optional fees use exact base-10
/// [`Decimal`] values rather than binary floating-point numbers. When
/// deserialized via Serde, decimal fields are parsed losslessly from strings
/// (`Decimal::from_str_exact`) with scale `<=` [`MAX_INPUT_SCALE`] (`10`) and
/// bounds validated before any rounding can occur. Missing fees must be
/// represented as `None` and are never coerced to zero.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fill {
    pub fill_id: String,
    pub order_id: Option<String>,
    pub sequence: Option<u64>,
    pub timestamp_utc: UtcTimestamp,
    pub account_id: String,
    pub contract: String,
    pub side: Side,
    #[serde(deserialize_with = "deserialize_exact_quantity")]
    pub quantity: Decimal,
    #[serde(deserialize_with = "deserialize_exact_price")]
    pub price: Decimal,
    #[serde(default, deserialize_with = "deserialize_opt_exact_cost")]
    pub commission: Option<Decimal>,
    #[serde(default, deserialize_with = "deserialize_opt_exact_cost")]
    pub fee: Option<Decimal>,
}

impl Fill {
    /// Returns the deterministic [`FillSortKey`] for this fill.
    pub fn sort_key(&self) -> FillSortKey {
        FillSortKey {
            timestamp_utc: self.timestamp_utc,
            sequence: self.sequence,
            fill_id: self.fill_id.clone(),
        }
    }

    /// Returns the `(account_id, contract)` grouping key for this fill.
    pub fn position_key(&self) -> PositionKey {
        PositionKey {
            account_id: self.account_id.clone(),
            contract: self.contract.clone(),
        }
    }
}

/// A single execution slice contributing to a [`Trade`].
///
/// For non-reversal fills, `quantity == fill_quantity`. For a single fill that
/// reverses a position from long to short or short to long, the engine emits a
/// [`LegRole::ReversalClose`] leg on the closing trade and a
/// [`LegRole::ReversalOpen`] leg on the newly opened trade, each carrying its
/// portion in `quantity` and the original total fill size in `fill_quantity`.
///
/// Source fill `commission` and `fee` values are preserved verbatim without
/// turning `None` into zero. Cost allocation for this slice (`quantity / fill_quantity`)
/// is exposed in `allocated_commission`, `allocated_fee`, and `allocated_cost`,
/// with any omitted cost marked explicitly as [`MonetaryAmount::Unknown`].
/// Exit legs additionally expose matched entry cost and realized gross/net P&L.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeLeg {
    pub fill_id: String,
    pub order_id: Option<String>,
    pub sequence: Option<u64>,
    pub timestamp_utc: UtcTimestamp,
    pub side: Side,
    pub role: LegRole,
    pub quantity: Decimal,
    pub fill_quantity: Decimal,
    pub price: Decimal,
    pub notional_value: Decimal,
    pub matched_entry_price: Option<Decimal>,
    pub position_quantity_after: Decimal,
    pub position_average_entry_price_after: Option<Decimal>,
    pub commission: Option<Decimal>,
    pub fee: Option<Decimal>,
    pub allocated_commission: MonetaryAmount,
    pub allocated_fee: MonetaryAmount,
    pub allocated_cost: MonetaryAmount,
    pub matched_entry_cost: Option<MonetaryAmount>,
    pub realized_gross_pnl: Option<Decimal>,
    pub realized_cost: Option<MonetaryAmount>,
    pub realized_net_pnl: Option<MonetaryAmount>,
}

/// A currently open (non-flat) position for an `(account_id, contract)` pair at
/// the end of processing a fill set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Position {
    pub account_id: String,
    pub contract: String,
    pub instrument: String,
    pub currency: String,
    pub contract_multiplier: Decimal,
    pub trade_id: String,
    pub side: PositionSide,
    pub quantity: Decimal,
    pub average_entry_price: Decimal,
    pub notional_value: Decimal,
    pub open_commission: MonetaryAmount,
    pub open_fee: MonetaryAmount,
    pub open_cost: MonetaryAmount,
    pub opened_at: UtcTimestamp,
    pub last_fill_at: UtcTimestamp,
    pub has_missing_fee: bool,
    pub has_missing_cost: bool,
}

/// A flat-to-flat (or currently open) trade lifecycle reconstructed from fills
/// for a single `(account_id, contract)` group using the weighted average price
/// method, including realized gross P&L, allocated costs, realized net P&L, and R.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trade {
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
    pub legs: Vec<TradeLeg>,
}

/// Aggregated realized P&L, allocated costs, and R summary for a single currency.
///
/// Results are never summed across different currencies. Any missing cost
/// component on a matched quantity propagates as [`MonetaryAmount::Unknown`]
/// rather than being coerced to zero.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrencySummary {
    pub currency: String,
    pub closed_trade_count: u64,
    pub open_trade_count: u64,
    pub missing_cost_trade_count: u64,
    pub realized_gross_pnl: Decimal,
    pub realized_commission: MonetaryAmount,
    pub realized_fee: MonetaryAmount,
    pub realized_cost: MonetaryAmount,
    pub realized_net_pnl: MonetaryAmount,
    pub open_commission: MonetaryAmount,
    pub open_fee: MonetaryAmount,
    pub open_cost: MonetaryAmount,
    pub r_calculated_trade_count: u64,
    pub total_r: RMultiple,
}

/// Aggregated realized P&L, allocated costs, and R summary for a single
/// `(account_id, currency)` pair, keeping both accounts and currencies strictly
/// separated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountCurrencySummary {
    pub account_id: String,
    pub currency: String,
    pub closed_trade_count: u64,
    pub open_trade_count: u64,
    pub missing_cost_trade_count: u64,
    pub realized_gross_pnl: Decimal,
    pub realized_commission: MonetaryAmount,
    pub realized_fee: MonetaryAmount,
    pub realized_cost: MonetaryAmount,
    pub realized_net_pnl: MonetaryAmount,
    pub open_commission: MonetaryAmount,
    pub open_fee: MonetaryAmount,
    pub open_cost: MonetaryAmount,
    pub r_calculated_trade_count: u64,
    pub total_r: RMultiple,
}

/// Output produced by [`crate::calculate_positions_and_trades`] and
/// [`crate::calculate_positions_and_trades_with_risks`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalculationOutput {
    /// Currently open positions ordered deterministically by `(account_id, contract)`.
    pub positions: Vec<Position>,
    /// All reconstructed trades (`Open` and `Closed`) ordered deterministically by
    /// `(opened_at, account_id, contract, opening_fill_sort_key)`.
    pub trades: Vec<Trade>,
    /// Realized P&L, cost, and R totals separated strictly by currency and
    /// ordered deterministically by `currency` ascending.
    pub currency_summaries: Vec<CurrencySummary>,
    /// Realized P&L, cost, and R totals separated strictly by `(account_id, currency)`
    /// and ordered deterministically by `(account_id, currency)` ascending.
    pub account_currency_summaries: Vec<AccountCurrencySummary>,
}

impl CalculationOutput {
    /// Returns an iterator over all closed trades.
    pub fn closed_trades(&self) -> impl Iterator<Item = &Trade> {
        self.trades
            .iter()
            .filter(|trade| trade.status == TradeStatus::Closed)
    }

    /// Returns an iterator over all trades that remain open.
    pub fn open_trades(&self) -> impl Iterator<Item = &Trade> {
        self.trades
            .iter()
            .filter(|trade| trade.status == TradeStatus::Open)
    }

    /// Finds the current open position for `(account_id, contract)`, if any.
    pub fn position(&self, account_id: &str, contract: &str) -> Option<&Position> {
        self.positions
            .iter()
            .find(|pos| pos.account_id == account_id && pos.contract == contract)
    }

    /// Returns all trades belonging to `(account_id, contract)`.
    pub fn trades_for<'a>(
        &'a self,
        account_id: &'a str,
        contract: &'a str,
    ) -> impl Iterator<Item = &'a Trade> + 'a {
        self.trades
            .iter()
            .filter(move |trade| trade.account_id == account_id && trade.contract == contract)
    }

    /// Finds the summary for `currency`, if any trades exist in that currency.
    pub fn currency_summary(&self, currency: &str) -> Option<&CurrencySummary> {
        self.currency_summaries
            .iter()
            .find(|summary| summary.currency == currency)
    }

    /// Finds the summary for `(account_id, currency)`, if any trades exist for that pair.
    pub fn account_currency_summary(
        &self,
        account_id: &str,
        currency: &str,
    ) -> Option<&AccountCurrencySummary> {
        self.account_currency_summaries
            .iter()
            .find(|summary| summary.account_id == account_id && summary.currency == currency)
    }

    /// Returns all trades denominated in `currency`.
    pub fn trades_in_currency<'a>(
        &'a self,
        currency: &'a str,
    ) -> impl Iterator<Item = &'a Trade> + 'a {
        self.trades
            .iter()
            .filter(move |trade| trade.currency == currency)
    }

    /// Returns all open positions denominated in `currency`.
    pub fn positions_in_currency<'a>(
        &'a self,
        currency: &'a str,
    ) -> impl Iterator<Item = &'a Position> + 'a {
        self.positions
            .iter()
            .filter(move |pos| pos.currency == currency)
    }
}

/// Errors returned by [`crate::calculate_positions_and_trades`] and
/// [`crate::calculate_positions_and_trades_with_risks`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LedgerError {
    EmptyField {
        context: &'static str,
        field: &'static str,
    },
    InvalidCurrency {
        context: &'static str,
        identifier: String,
        currency: String,
    },
    DuplicateContractSpec {
        contract: String,
    },
    DuplicateTradeRisk {
        trade_id: String,
    },
    NonPositiveMultiplier {
        contract: String,
        multiplier: Decimal,
    },
    MultiplierOutOfBounds {
        contract: String,
        multiplier: Decimal,
        min: Decimal,
        max: Decimal,
    },
    UnknownContract {
        fill_id: String,
        contract: String,
    },
    NonPositiveQuantity {
        fill_id: String,
        quantity: Decimal,
    },
    QuantityOutOfBounds {
        fill_id: String,
        quantity: Decimal,
        max: Decimal,
    },
    NonPositivePrice {
        fill_id: String,
        price: Decimal,
    },
    PriceOutOfBounds {
        fill_id: String,
        price: Decimal,
        max: Decimal,
    },
    NegativeCommission {
        fill_id: String,
        commission: Decimal,
    },
    CommissionOutOfBounds {
        fill_id: String,
        commission: Decimal,
        max: Decimal,
    },
    NegativeFee {
        fill_id: String,
        fee: Decimal,
    },
    FeeOutOfBounds {
        fill_id: String,
        fee: Decimal,
        max: Decimal,
    },
    NegativeInitialRisk {
        trade_id: String,
        initial_risk: Decimal,
    },
    InitialRiskOutOfBounds {
        trade_id: String,
        initial_risk: Decimal,
        max: Decimal,
    },
    RiskCurrencyMismatch {
        trade_id: String,
        trade_currency: String,
        risk_currency: String,
    },
    ScaleOutOfBounds {
        context: &'static str,
        identifier: String,
        field: &'static str,
        scale: u32,
        max_scale: u32,
    },
    DuplicateSortKey {
        account_id: String,
        contract: String,
        timestamp_utc: UtcTimestamp,
        sequence: Option<u64>,
        fill_id: String,
    },
    DuplicateFillId {
        account_id: String,
        contract: String,
        fill_id: String,
    },
    ArithmeticOverflow {
        account_id: String,
        contract: String,
        fill_id: String,
        field: &'static str,
    },
}

impl fmt::Display for LedgerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyField { context, field } => {
                write!(f, "{context} field '{field}' must not be empty")
            }
            Self::InvalidCurrency {
                context,
                identifier,
                currency,
            } => {
                write!(
                    f,
                    "{context} '{identifier}' currency '{currency}' must be a non-empty uppercase ASCII code with no whitespace"
                )
            }
            Self::DuplicateContractSpec { contract } => {
                write!(f, "duplicate contract specification for '{contract}'")
            }
            Self::DuplicateTradeRisk { trade_id } => {
                write!(
                    f,
                    "duplicate initial risk specification for trade '{trade_id}'"
                )
            }
            Self::NonPositiveMultiplier {
                contract,
                multiplier,
            } => {
                write!(
                    f,
                    "contract '{contract}' multiplier must be positive, got {multiplier}"
                )
            }
            Self::MultiplierOutOfBounds {
                contract,
                multiplier,
                min,
                max,
            } => {
                write!(
                    f,
                    "contract '{contract}' multiplier {multiplier} is outside allowed bounds [{min}, {max}]"
                )
            }
            Self::UnknownContract { fill_id, contract } => {
                write!(
                    f,
                    "fill '{fill_id}' references unknown contract '{contract}'"
                )
            }
            Self::NonPositiveQuantity { fill_id, quantity } => {
                write!(
                    f,
                    "fill '{fill_id}' quantity must be positive, got {quantity}"
                )
            }
            Self::QuantityOutOfBounds {
                fill_id,
                quantity,
                max,
            } => {
                write!(
                    f,
                    "fill '{fill_id}' quantity {quantity} exceeds maximum allowed bound {max}"
                )
            }
            Self::NonPositivePrice { fill_id, price } => {
                write!(f, "fill '{fill_id}' price must be positive, got {price}")
            }
            Self::PriceOutOfBounds {
                fill_id,
                price,
                max,
            } => {
                write!(
                    f,
                    "fill '{fill_id}' price {price} exceeds maximum allowed bound {max}"
                )
            }
            Self::NegativeCommission {
                fill_id,
                commission,
            } => {
                write!(
                    f,
                    "fill '{fill_id}' commission must be non-negative, got {commission}"
                )
            }
            Self::CommissionOutOfBounds {
                fill_id,
                commission,
                max,
            } => {
                write!(
                    f,
                    "fill '{fill_id}' commission {commission} exceeds maximum allowed bound {max}"
                )
            }
            Self::NegativeFee { fill_id, fee } => {
                write!(f, "fill '{fill_id}' fee must be non-negative, got {fee}")
            }
            Self::FeeOutOfBounds { fill_id, fee, max } => {
                write!(
                    f,
                    "fill '{fill_id}' fee {fee} exceeds maximum allowed bound {max}"
                )
            }
            Self::NegativeInitialRisk {
                trade_id,
                initial_risk,
            } => {
                write!(
                    f,
                    "trade '{trade_id}' initial_risk must be non-negative, got {initial_risk}"
                )
            }
            Self::InitialRiskOutOfBounds {
                trade_id,
                initial_risk,
                max,
            } => {
                write!(
                    f,
                    "trade '{trade_id}' initial_risk {initial_risk} exceeds maximum allowed bound {max}"
                )
            }
            Self::RiskCurrencyMismatch {
                trade_id,
                trade_currency,
                risk_currency,
            } => {
                write!(
                    f,
                    "trade '{trade_id}' currency '{trade_currency}' does not match risk currency '{risk_currency}'"
                )
            }
            Self::ScaleOutOfBounds {
                context,
                identifier,
                field,
                scale,
                max_scale,
            } => {
                write!(
                    f,
                    "{context} '{identifier}' field '{field}' has scale {scale}, exceeding maximum allowed scale {max_scale}"
                )
            }
            Self::DuplicateSortKey {
                account_id,
                contract,
                timestamp_utc,
                sequence,
                fill_id,
            } => {
                write!(
                    f,
                    "duplicate fill sort key in ({account_id}, {contract}) at {timestamp_utc} (sequence={sequence:?}, fill_id='{fill_id}')"
                )
            }
            Self::DuplicateFillId {
                account_id,
                contract,
                fill_id,
            } => {
                write!(
                    f,
                    "duplicate fill_id '{fill_id}' within ({account_id}, {contract})"
                )
            }
            Self::ArithmeticOverflow {
                account_id,
                contract,
                fill_id,
                field,
            } => {
                write!(
                    f,
                    "decimal arithmetic overflow on field '{field}' while processing fill '{fill_id}' in ({account_id}, {contract})"
                )
            }
        }
    }
}

impl std::error::Error for LedgerError {}
