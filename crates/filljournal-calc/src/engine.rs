use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;

use crate::rational::{ExactRational, SignedRational};
use crate::timestamp::UtcTimestamp;
use crate::types::{
    AccountCurrencySummary, CalculationOutput, ContractSpec, CurrencySummary, Fill, FillSortKey,
    LedgerError, LegRole, MonetaryAmount, Position, PositionKey, PositionSide, RMultiple, Trade,
    TradeLeg, TradeRisk, TradeStatus, MAX_CONTRACT_MULTIPLIER, MAX_FILL_COST, MAX_FILL_PRICE,
    MAX_FILL_QUANTITY, MAX_INITIAL_RISK, MAX_INPUT_SCALE, MIN_CONTRACT_MULTIPLIER,
};

#[derive(Debug, Clone)]
enum ExactCost {
    Known(ExactRational),
    Unknown,
}

impl ExactCost {
    fn zero() -> Self {
        Self::Known(ExactRational::zero())
    }

    fn from_opt_decimal(value: Option<Decimal>) -> Option<Self> {
        match value {
            None => Some(Self::Unknown),
            Some(decimal) => Some(Self::Known(ExactRational::from_non_negative_decimal(
                decimal,
            )?)),
        }
    }

    fn checked_add(&self, rhs: &Self) -> Option<Self> {
        match (self, rhs) {
            (Self::Known(lhs), Self::Known(rhs)) => Some(Self::Known(lhs.checked_add(rhs)?)),
            _ => Some(Self::Unknown),
        }
    }

    /// Splits a cost into `(share_part, remainder)` where `share_part = self * ratio`
    /// and `remainder = self - share_part`, preserving exact conservation `share_part + remainder == self`.
    fn checked_split(&self, ratio: &ExactRational) -> Option<(Self, Self)> {
        match self {
            Self::Known(value) => {
                let first = value.checked_mul(ratio)?;
                let remainder = value.checked_sub(&first)?;
                Some((Self::Known(first), Self::Known(remainder)))
            }
            Self::Unknown => Some((Self::Unknown, Self::Unknown)),
        }
    }

    fn to_monetary_amount(&self) -> Option<MonetaryAmount> {
        match self {
            Self::Known(value) => Some(MonetaryAmount::Known(value.to_rounded_decimal()?)),
            Self::Unknown => Some(MonetaryAmount::Unknown),
        }
    }
}

#[derive(Debug, Clone)]
enum ExactSignedAmount {
    Known(SignedRational),
    Unknown,
}

impl ExactSignedAmount {
    fn from_gross_minus_cost(gross: &SignedRational, cost: &ExactCost) -> Option<Self> {
        match cost {
            ExactCost::Known(cost_rat) => {
                Some(Self::Known(gross.checked_sub_non_negative(cost_rat)?))
            }
            ExactCost::Unknown => Some(Self::Unknown),
        }
    }

    fn to_monetary_amount(&self) -> Option<MonetaryAmount> {
        match self {
            Self::Known(value) => Some(MonetaryAmount::Known(value.to_rounded_decimal()?)),
            Self::Unknown => Some(MonetaryAmount::Unknown),
        }
    }
}

#[derive(Debug, Clone)]
enum ExactRState {
    NotCalculable,
    Calculated(SignedRational),
    Unknown,
}

impl ExactRState {
    fn to_r_multiple(&self) -> Option<RMultiple> {
        match self {
            Self::NotCalculable => Some(RMultiple::NotCalculable),
            Self::Calculated(value) => Some(RMultiple::Calculated(value.to_rounded_decimal()?)),
            Self::Unknown => Some(RMultiple::Unknown),
        }
    }
}

struct ActiveTrade {
    trade_id: String,
    opening_sort_key: FillSortKey,
    side: PositionSide,
    opened_at: UtcTimestamp,
    last_fill_at: UtcTimestamp,
    open_quantity: ExactRational,
    open_avg_rational: ExactRational,
    open_avg_entry_price: Decimal,
    entry_quantity: ExactRational,
    exit_quantity: ExactRational,
    max_quantity: ExactRational,
    entry_cost_points: ExactRational,
    exit_proceeds_points: ExactRational,
    open_commission: ExactCost,
    open_fee: ExactCost,
    realized_gross_pnl: SignedRational,
    realized_commission: ExactCost,
    realized_fee: ExactCost,
    initial_risk: Option<Decimal>,
    positive_risk_rational: Option<ExactRational>,
    r_state: ExactRState,
    has_missing_fee: bool,
    has_missing_cost: bool,
    legs: Vec<TradeLeg>,
}

struct TradeRecord {
    opening_sort_key: FillSortKey,
    trade: Trade,
    last_fill_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct GlobalFillKey {
    fill_sort_key: FillSortKey,
    account_id: String,
    contract: String,
}

struct GroupState<'a> {
    spec: &'a ContractSpec,
    multiplier: Decimal,
    multiplier_rational: ExactRational,
    trade_seq: u64,
    active: Option<ActiveTrade>,
}

struct ExitSliceOutcome {
    allocated_commission: MonetaryAmount,
    allocated_fee: MonetaryAmount,
    allocated_cost: MonetaryAmount,
    matched_entry_cost: MonetaryAmount,
    realized_gross_pnl: Decimal,
    realized_cost: MonetaryAmount,
    realized_net_pnl: MonetaryAmount,
    leg_gross_pnl: SignedRational,
    leg_realized_commission: ExactCost,
    leg_realized_fee: ExactCost,
    leg_r_state: ExactRState,
    new_open_commission: ExactCost,
    new_open_fee: ExactCost,
    new_trade_gross_pnl: SignedRational,
    new_trade_realized_commission: ExactCost,
    new_trade_realized_fee: ExactCost,
    new_trade_r_state: ExactRState,
}

/// Reconstructs open [`Position`]s, [`Trade`]s, realized gross/net P&L,
/// proportionally allocated costs, and currency-separated summaries from
/// execution [`Fill`]s using the weighted average price method.
///
/// Because no [`TradeRisk`] inputs are provided, every trade's `r_multiple`
/// is [`RMultiple::NotCalculable`]. Use
/// [`calculate_positions_and_trades_with_risks`] to supply user-provided
/// initial monetary risk for R calculations.
pub fn calculate_positions_and_trades(
    fills: &[Fill],
    contracts: &[ContractSpec],
) -> Result<CalculationOutput, LedgerError> {
    calculate_positions_and_trades_with_risks(fills, contracts, &[])
}

/// Reconstructs open [`Position`]s, [`Trade`]s, realized gross/net P&L,
/// proportionally allocated costs, R-multiples, and currency-separated summaries
/// in a single pure calculation core.
///
/// Rules enforced by this engine:
/// - Fills are strictly grouped by `(account_id, contract)`. Two different
///   accounts trading the same instrument always form separate positions and
///   trades (no cross-account merge).
/// - Within each `(account_id, contract)` group, fills are deterministically
///   ordered by [`FillSortKey`] (`timestamp_utc`, then `sequence` with
///   `Some(n)` before `None`, then `fill_id`). Any permutation of inputs with
///   unique sort keys produces the identical output.
/// - Intake bounds and scale limits are validated upfront before processing:
///   - scale `<=` [`MAX_INPUT_SCALE`] (`10` decimal places) on all numeric fields
///   - `0 < fill.quantity <=` [`MAX_FILL_QUANTITY`] (`1e9`)
///   - `0 < fill.price <=` [`MAX_FILL_PRICE`] (`1e9`)
///   - [`MIN_CONTRACT_MULTIPLIER`] (`1e-6`) `<= spec.multiplier <=`
///     [`MAX_CONTRACT_MULTIPLIER`] (`1e5`)
///   - `0 <= commission, fee <=` [`MAX_FILL_COST`] (`1e12`) when present
///   - `0 <= initial_risk <=` [`MAX_INITIAL_RISK`] (`1e12`) when present
///   - canonical uppercase ASCII `currency` codes on contracts and trade risks
/// - Realized gross P&L uses exact weighted average price and contract
///   multiplier in arbitrary-precision rational arithmetic. Execution costs are
///   allocated proportionally to matched quantities (including across single-fill
///   reversals and partial closes).
/// - Missing cost components (`commission: None` or `fee: None`) are never
///   coerced to zero; they remain visibly marked as [`MonetaryAmount::Unknown`]
///   and propagate to any realized cost, realized net P&L, R, and currency
///   summary that depends on them.
/// - R is `realized_net_pnl / initial_risk`, calculated only when strictly
///   positive initial risk is provided for a trade with realized exit quantity.
///   Missing or zero risk produces [`RMultiple::NotCalculable`] (not zero and
///   not an error).
/// - Results are kept strictly separate by currency via `currency_summaries`
///   and `account_currency_summaries`.
/// - Checked arithmetic remains active on every fill and summary step; any
///   overflow returns [`LedgerError::ArithmeticOverflow`] identifying the
///   exact fill and field with no saturation or clamping.
pub fn calculate_positions_and_trades_with_risks(
    fills: &[Fill],
    contracts: &[ContractSpec],
    trade_risks: &[TradeRisk],
) -> Result<CalculationOutput, LedgerError> {
    let contract_map = build_contract_map(contracts)?;
    let risk_map = build_trade_risk_map(trade_risks)?;

    let mut grouped_fills: BTreeMap<PositionKey, Vec<(FillSortKey, &Fill)>> = BTreeMap::new();
    for fill in fills {
        validate_fill(fill, &contract_map)?;
        grouped_fills
            .entry(fill.position_key())
            .or_default()
            .push((fill.sort_key(), fill));
    }

    let mut global_entries: Vec<(GlobalFillKey, &Fill)> = Vec::with_capacity(fills.len());
    for (key, mut entries) in grouped_fills {
        entries.sort_by(|lhs, rhs| lhs.0.cmp(&rhs.0));
        validate_unique_group_keys(&key, &entries)?;
        for (sort_key, fill) in entries {
            global_entries.push((
                GlobalFillKey {
                    fill_sort_key: sort_key,
                    account_id: key.account_id.clone(),
                    contract: key.contract.clone(),
                },
                fill,
            ));
        }
    }

    global_entries.sort_by(|lhs, rhs| lhs.0.cmp(&rhs.0));
    process_sorted_fills(global_entries, &contract_map, &risk_map)
}

fn resolve_trade_risk(
    trade_id: &str,
    spec: &ContractSpec,
    risk_map: &BTreeMap<&str, &TradeRisk>,
    overflow: &dyn Fn(&'static str) -> LedgerError,
) -> Result<(Option<Decimal>, Option<ExactRational>), LedgerError> {
    let risk_entry = risk_map.get(trade_id).copied();
    if let Some(risk) = risk_entry {
        if risk.currency != spec.currency {
            return Err(LedgerError::RiskCurrencyMismatch {
                trade_id: trade_id.to_string(),
                trade_currency: spec.currency.clone(),
                risk_currency: risk.currency.clone(),
            });
        }
    }
    let initial_risk = risk_entry.and_then(|risk| risk.initial_risk.map(|v| v.normalize()));
    let positive_risk_rational = match initial_risk {
        Some(risk) if !risk.is_zero() => Some(
            ExactRational::from_non_negative_decimal(risk).ok_or_else(|| overflow("r_multiple"))?,
        ),
        _ => None,
    };
    Ok((initial_risk, positive_risk_rational))
}

/// Core chronological position, trade, P&L, cost, R, and summary state machine.
///
/// Processes all fills in global deterministic realization order
/// `(timestamp_utc, sequence, fill_id, account_id, contract)` while maintaining
/// strictly isolated per-`(account_id, contract)` position state and live
/// per-currency / per-`(account_id, currency)` summaries.
///
/// Kept separate from intake bounds validation so the checked-arithmetic
/// overflow backstop and exact fill attribution can be tested directly on
/// sequences that cross `Decimal::MAX` in two fills.
fn process_sorted_fills(
    sorted_entries: Vec<(GlobalFillKey, &Fill)>,
    contract_map: &BTreeMap<&str, &ContractSpec>,
    risk_map: &BTreeMap<&str, &TradeRisk>,
) -> Result<CalculationOutput, LedgerError> {
    let mut group_states: BTreeMap<PositionKey, GroupState<'_>> = BTreeMap::new();
    let mut sequenced_trades: Vec<TradeRecord> = Vec::new();
    let mut summaries = SummaryState::new();

    for (global_key, fill) in sorted_entries {
        let sort_key = global_key.fill_sort_key;
        let key = PositionKey::new(global_key.account_id, global_key.contract);

        let group = match group_states.entry(key.clone()) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let spec = contract_map.get(key.contract.as_str()).ok_or_else(|| {
                    LedgerError::UnknownContract {
                        fill_id: fill.fill_id.clone(),
                        contract: key.contract.clone(),
                    }
                })?;
                let multiplier = spec.multiplier.normalize();
                let multiplier_rational = ExactRational::from_non_negative_decimal(multiplier)
                    .ok_or_else(|| LedgerError::NonPositiveMultiplier {
                        contract: spec.contract.clone(),
                        multiplier,
                    })?;
                entry.insert(GroupState {
                    spec,
                    multiplier,
                    multiplier_rational,
                    trade_seq: 0,
                    active: None,
                })
            }
        };

        let spec = group.spec;
        let multiplier = group.multiplier;
        let multiplier_rational = &group.multiplier_rational;
        let qty = fill.quantity.normalize();
        let price = fill.price.normalize();
        let overflow = |field: &'static str| LedgerError::ArithmeticOverflow {
            account_id: key.account_id.clone(),
            contract: key.contract.clone(),
            fill_id: fill.fill_id.clone(),
            field,
        };
        let qty_rational =
            ExactRational::from_non_negative_decimal(qty).ok_or_else(|| overflow("quantity"))?;
        let price_rational =
            ExactRational::from_non_negative_decimal(price).ok_or_else(|| overflow("price"))?;
        let commission = fill.commission.map(|value| value.normalize());
        let fee = fill.fee.map(|value| value.normalize());
        let fill_commission_exact = ExactCost::from_opt_decimal(commission)
            .ok_or_else(|| overflow("allocated_commission"))?;
        let fill_fee_exact =
            ExactCost::from_opt_decimal(fee).ok_or_else(|| overflow("allocated_fee"))?;
        let missing_fee = fee.is_none();
        let missing_cost = commission.is_none() || fee.is_none();

        match group.active.take() {
            None => {
                group.trade_seq = group
                    .trade_seq
                    .checked_add(1)
                    .ok_or_else(|| overflow("trade_sequence"))?;
                let trade_id = format_trade_id(&key, group.trade_seq);
                let (initial_risk, positive_risk_rational) =
                    resolve_trade_risk(&trade_id, spec, risk_map, &overflow)?;

                let cost_points = qty_rational
                    .checked_mul(&price_rational)
                    .ok_or_else(|| overflow("notional_value"))?;
                let notional_value = cost_points
                    .checked_mul(multiplier_rational)
                    .and_then(|val| val.to_rounded_decimal())
                    .ok_or_else(|| overflow("notional_value"))?;
                let side = fill.side.opens_position_side();

                let allocated_commission = fill_commission_exact
                    .to_monetary_amount()
                    .ok_or_else(|| overflow("allocated_commission"))?;
                let allocated_fee = fill_fee_exact
                    .to_monetary_amount()
                    .ok_or_else(|| overflow("allocated_fee"))?;
                let allocated_cost = fill_commission_exact
                    .checked_add(&fill_fee_exact)
                    .and_then(|cost| cost.to_monetary_amount())
                    .ok_or_else(|| overflow("allocated_cost"))?;

                summaries.record_open_pool_update(
                    &key.account_id,
                    &key.contract,
                    &spec.currency,
                    &fill.fill_id,
                    &ExactCost::zero(),
                    &ExactCost::zero(),
                    &fill_commission_exact,
                    &fill_fee_exact,
                )?;

                let leg = TradeLeg {
                    fill_id: fill.fill_id.clone(),
                    order_id: fill.order_id.clone(),
                    sequence: fill.sequence,
                    timestamp_utc: fill.timestamp_utc,
                    side: fill.side,
                    role: LegRole::Open,
                    quantity: qty,
                    fill_quantity: qty,
                    price,
                    notional_value,
                    matched_entry_price: None,
                    position_quantity_after: qty,
                    position_average_entry_price_after: Some(price),
                    commission,
                    fee,
                    allocated_commission,
                    allocated_fee,
                    allocated_cost,
                    matched_entry_cost: None,
                    realized_gross_pnl: None,
                    realized_cost: None,
                    realized_net_pnl: None,
                };

                group.active = Some(ActiveTrade {
                    trade_id,
                    opening_sort_key: sort_key,
                    side,
                    opened_at: fill.timestamp_utc,
                    last_fill_at: fill.timestamp_utc,
                    open_quantity: qty_rational.clone(),
                    open_avg_rational: price_rational,
                    open_avg_entry_price: price,
                    entry_quantity: qty_rational.clone(),
                    exit_quantity: ExactRational::zero(),
                    max_quantity: qty_rational,
                    entry_cost_points: cost_points,
                    exit_proceeds_points: ExactRational::zero(),
                    open_commission: fill_commission_exact,
                    open_fee: fill_fee_exact,
                    realized_gross_pnl: SignedRational::zero(),
                    realized_commission: ExactCost::zero(),
                    realized_fee: ExactCost::zero(),
                    initial_risk,
                    positive_risk_rational,
                    r_state: ExactRState::NotCalculable,
                    has_missing_fee: missing_fee,
                    has_missing_cost: missing_cost,
                    legs: vec![leg],
                });
            }
            Some(mut state) if state.side.increases_with(fill.side) => {
                let add_cost_points = qty_rational
                    .checked_mul(&price_rational)
                    .ok_or_else(|| overflow("notional_value"))?;
                let notional_value = add_cost_points
                    .checked_mul(multiplier_rational)
                    .and_then(|val| val.to_rounded_decimal())
                    .ok_or_else(|| overflow("notional_value"))?;
                let new_open_qty_rational = state
                    .open_quantity
                    .checked_add(&qty_rational)
                    .ok_or_else(|| overflow("open_quantity"))?;
                let new_open_qty = new_open_qty_rational
                    .to_exact_decimal()
                    .ok_or_else(|| overflow("open_quantity"))?;
                let new_open_avg_rational = state
                    .open_avg_rational
                    .checked_weighted_average(&state.open_quantity, &price_rational, &qty_rational)
                    .ok_or_else(|| overflow("open_average_entry_price"))?;
                let new_open_avg = new_open_avg_rational
                    .to_rounded_decimal()
                    .ok_or_else(|| overflow("open_average_entry_price"))?;
                let new_entry_qty_rational = state
                    .entry_quantity
                    .checked_add(&qty_rational)
                    .ok_or_else(|| overflow("entry_quantity"))?;
                new_entry_qty_rational
                    .to_exact_decimal()
                    .ok_or_else(|| overflow("entry_quantity"))?;
                let new_entry_cost_points = state
                    .entry_cost_points
                    .checked_add(&add_cost_points)
                    .ok_or_else(|| overflow("entry_notional"))?;

                // Immediately validate cumulative entry notional, trade average entry price,
                // and open position notional so overflow is attributed to this exact fill.
                new_entry_cost_points
                    .checked_mul(multiplier_rational)
                    .and_then(|val| val.to_rounded_decimal())
                    .ok_or_else(|| overflow("entry_notional"))?;
                new_entry_cost_points
                    .checked_div(&new_entry_qty_rational)
                    .and_then(|val| val.to_rounded_decimal())
                    .ok_or_else(|| overflow("average_entry_price"))?;
                new_open_avg_rational
                    .checked_mul(&new_open_qty_rational)
                    .and_then(|pts| pts.checked_mul(multiplier_rational))
                    .and_then(|val| val.to_rounded_decimal())
                    .ok_or_else(|| overflow("position_notional"))?;

                let allocated_commission = fill_commission_exact
                    .to_monetary_amount()
                    .ok_or_else(|| overflow("allocated_commission"))?;
                let allocated_fee = fill_fee_exact
                    .to_monetary_amount()
                    .ok_or_else(|| overflow("allocated_fee"))?;
                let allocated_cost = fill_commission_exact
                    .checked_add(&fill_fee_exact)
                    .and_then(|cost| cost.to_monetary_amount())
                    .ok_or_else(|| overflow("allocated_cost"))?;

                let new_open_commission = state
                    .open_commission
                    .checked_add(&fill_commission_exact)
                    .ok_or_else(|| overflow("open_commission"))?;
                new_open_commission
                    .to_monetary_amount()
                    .ok_or_else(|| overflow("open_commission"))?;
                let new_open_fee = state
                    .open_fee
                    .checked_add(&fill_fee_exact)
                    .ok_or_else(|| overflow("open_fee"))?;
                new_open_fee
                    .to_monetary_amount()
                    .ok_or_else(|| overflow("open_fee"))?;
                new_open_commission
                    .checked_add(&new_open_fee)
                    .and_then(|cost| cost.to_monetary_amount())
                    .ok_or_else(|| overflow("open_cost"))?;

                summaries.record_open_pool_update(
                    &key.account_id,
                    &key.contract,
                    &spec.currency,
                    &fill.fill_id,
                    &state.open_commission,
                    &state.open_fee,
                    &new_open_commission,
                    &new_open_fee,
                )?;

                state.open_quantity = new_open_qty_rational.clone();
                state.open_avg_rational = new_open_avg_rational;
                state.open_avg_entry_price = new_open_avg;
                state.entry_quantity = new_entry_qty_rational;
                state.entry_cost_points = new_entry_cost_points;
                state.open_commission = new_open_commission;
                state.open_fee = new_open_fee;
                if new_open_qty_rational > state.max_quantity {
                    state.max_quantity = new_open_qty_rational;
                }
                state.last_fill_at = fill.timestamp_utc;
                state.has_missing_fee |= missing_fee;
                state.has_missing_cost |= missing_cost;

                state.legs.push(TradeLeg {
                    fill_id: fill.fill_id.clone(),
                    order_id: fill.order_id.clone(),
                    sequence: fill.sequence,
                    timestamp_utc: fill.timestamp_utc,
                    side: fill.side,
                    role: LegRole::Add,
                    quantity: qty,
                    fill_quantity: qty,
                    price,
                    notional_value,
                    matched_entry_price: None,
                    position_quantity_after: new_open_qty,
                    position_average_entry_price_after: Some(new_open_avg),
                    commission,
                    fee,
                    allocated_commission,
                    allocated_fee,
                    allocated_cost,
                    matched_entry_cost: None,
                    realized_gross_pnl: None,
                    realized_cost: None,
                    realized_net_pnl: None,
                });

                group.active = Some(state);
            }
            Some(mut state) => {
                let matched_entry = state.open_avg_entry_price;

                if qty_rational < state.open_quantity {
                    let exit_points = qty_rational
                        .checked_mul(&price_rational)
                        .ok_or_else(|| overflow("notional_value"))?;
                    let notional_value = exit_points
                        .checked_mul(multiplier_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("notional_value"))?;
                    let new_open_qty_rational = state
                        .open_quantity
                        .checked_sub(&qty_rational)
                        .ok_or_else(|| overflow("open_quantity"))?;
                    let new_open_qty = new_open_qty_rational
                        .to_exact_decimal()
                        .ok_or_else(|| overflow("open_quantity"))?;
                    let new_exit_qty_rational = state
                        .exit_quantity
                        .checked_add(&qty_rational)
                        .ok_or_else(|| overflow("exit_quantity"))?;
                    new_exit_qty_rational
                        .to_exact_decimal()
                        .ok_or_else(|| overflow("exit_quantity"))?;
                    let new_exit_proceeds = state
                        .exit_proceeds_points
                        .checked_add(&exit_points)
                        .ok_or_else(|| overflow("exit_notional"))?;

                    // Immediately validate cumulative exit notional and average exit price
                    // so any overflow is attributed to this fill rather than a later fill.
                    new_exit_proceeds
                        .checked_mul(multiplier_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("exit_notional"))?;
                    new_exit_proceeds
                        .checked_div(&new_exit_qty_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("average_exit_price"))?;

                    let outcome = evaluate_exit_slice(
                        &state,
                        &qty_rational,
                        &price_rational,
                        multiplier_rational,
                        &fill_commission_exact,
                        &fill_fee_exact,
                        false,
                        &overflow,
                    )?;

                    summaries.record_realized(
                        &key.account_id,
                        &key.contract,
                        &spec.currency,
                        &fill.fill_id,
                        &outcome.leg_gross_pnl,
                        &outcome.leg_realized_commission,
                        &outcome.leg_realized_fee,
                        &outcome.leg_r_state,
                        &state.open_commission,
                        &state.open_fee,
                        &outcome.new_open_commission,
                        &outcome.new_open_fee,
                    )?;

                    state.open_quantity = new_open_qty_rational;
                    state.exit_quantity = new_exit_qty_rational;
                    state.exit_proceeds_points = new_exit_proceeds;
                    state.open_commission = outcome.new_open_commission;
                    state.open_fee = outcome.new_open_fee;
                    state.realized_gross_pnl = outcome.new_trade_gross_pnl;
                    state.realized_commission = outcome.new_trade_realized_commission;
                    state.realized_fee = outcome.new_trade_realized_fee;
                    state.r_state = outcome.new_trade_r_state;
                    state.last_fill_at = fill.timestamp_utc;
                    state.has_missing_fee |= missing_fee;
                    state.has_missing_cost |= missing_cost;

                    state.legs.push(TradeLeg {
                        fill_id: fill.fill_id.clone(),
                        order_id: fill.order_id.clone(),
                        sequence: fill.sequence,
                        timestamp_utc: fill.timestamp_utc,
                        side: fill.side,
                        role: LegRole::PartialClose,
                        quantity: qty,
                        fill_quantity: qty,
                        price,
                        notional_value,
                        matched_entry_price: Some(matched_entry),
                        position_quantity_after: new_open_qty,
                        position_average_entry_price_after: Some(matched_entry),
                        commission,
                        fee,
                        allocated_commission: outcome.allocated_commission,
                        allocated_fee: outcome.allocated_fee,
                        allocated_cost: outcome.allocated_cost,
                        matched_entry_cost: Some(outcome.matched_entry_cost),
                        realized_gross_pnl: Some(outcome.realized_gross_pnl),
                        realized_cost: Some(outcome.realized_cost),
                        realized_net_pnl: Some(outcome.realized_net_pnl),
                    });

                    group.active = Some(state);
                } else if qty_rational == state.open_quantity {
                    let exit_points = qty_rational
                        .checked_mul(&price_rational)
                        .ok_or_else(|| overflow("notional_value"))?;
                    let notional_value = exit_points
                        .checked_mul(multiplier_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("notional_value"))?;
                    let new_exit_qty_rational = state
                        .exit_quantity
                        .checked_add(&qty_rational)
                        .ok_or_else(|| overflow("exit_quantity"))?;
                    new_exit_qty_rational
                        .to_exact_decimal()
                        .ok_or_else(|| overflow("exit_quantity"))?;
                    let new_exit_proceeds = state
                        .exit_proceeds_points
                        .checked_add(&exit_points)
                        .ok_or_else(|| overflow("exit_notional"))?;

                    new_exit_proceeds
                        .checked_mul(multiplier_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("exit_notional"))?;
                    new_exit_proceeds
                        .checked_div(&new_exit_qty_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("average_exit_price"))?;

                    let outcome = evaluate_exit_slice(
                        &state,
                        &qty_rational,
                        &price_rational,
                        multiplier_rational,
                        &fill_commission_exact,
                        &fill_fee_exact,
                        true,
                        &overflow,
                    )?;

                    summaries.record_realized(
                        &key.account_id,
                        &key.contract,
                        &spec.currency,
                        &fill.fill_id,
                        &outcome.leg_gross_pnl,
                        &outcome.leg_realized_commission,
                        &outcome.leg_realized_fee,
                        &outcome.leg_r_state,
                        &state.open_commission,
                        &state.open_fee,
                        &outcome.new_open_commission,
                        &outcome.new_open_fee,
                    )?;

                    state.open_quantity = ExactRational::zero();
                    state.exit_quantity = new_exit_qty_rational;
                    state.exit_proceeds_points = new_exit_proceeds;
                    state.open_commission = outcome.new_open_commission;
                    state.open_fee = outcome.new_open_fee;
                    state.realized_gross_pnl = outcome.new_trade_gross_pnl;
                    state.realized_commission = outcome.new_trade_realized_commission;
                    state.realized_fee = outcome.new_trade_realized_fee;
                    state.r_state = outcome.new_trade_r_state;
                    state.last_fill_at = fill.timestamp_utc;
                    state.has_missing_fee |= missing_fee;
                    state.has_missing_cost |= missing_cost;

                    state.legs.push(TradeLeg {
                        fill_id: fill.fill_id.clone(),
                        order_id: fill.order_id.clone(),
                        sequence: fill.sequence,
                        timestamp_utc: fill.timestamp_utc,
                        side: fill.side,
                        role: LegRole::Close,
                        quantity: qty,
                        fill_quantity: qty,
                        price,
                        notional_value,
                        matched_entry_price: Some(matched_entry),
                        position_quantity_after: Decimal::ZERO,
                        position_average_entry_price_after: None,
                        commission,
                        fee,
                        allocated_commission: outcome.allocated_commission,
                        allocated_fee: outcome.allocated_fee,
                        allocated_cost: outcome.allocated_cost,
                        matched_entry_cost: Some(outcome.matched_entry_cost),
                        realized_gross_pnl: Some(outcome.realized_gross_pnl),
                        realized_cost: Some(outcome.realized_cost),
                        realized_net_pnl: Some(outcome.realized_net_pnl),
                    });

                    let closed_record = finalize_trade(
                        state,
                        &key,
                        spec,
                        multiplier,
                        multiplier_rational,
                        TradeStatus::Closed,
                        Some(fill.timestamp_utc),
                    )?;
                    sequenced_trades.push(closed_record);
                    group.active = None;
                } else {
                    // Single-fill position reversal: close existing open quantity,
                    // then open an opposite-side position with the excess quantity,
                    // allocating fill costs proportionally by quantity.
                    let close_qty_rational = state.open_quantity.clone();
                    let close_qty = close_qty_rational
                        .to_exact_decimal()
                        .ok_or_else(|| overflow("close_quantity"))?;
                    let open_qty_rational = qty_rational
                        .checked_sub(&close_qty_rational)
                        .ok_or_else(|| overflow("reversal_open_quantity"))?;
                    let open_qty = open_qty_rational
                        .to_exact_decimal()
                        .ok_or_else(|| overflow("reversal_open_quantity"))?;

                    let close_share = close_qty_rational
                        .checked_div(&qty_rational)
                        .ok_or_else(|| overflow("allocated_cost"))?;
                    let (close_exit_commission, open_entry_commission) = fill_commission_exact
                        .checked_split(&close_share)
                        .ok_or_else(|| overflow("allocated_commission"))?;
                    let (close_exit_fee, open_entry_fee) = fill_fee_exact
                        .checked_split(&close_share)
                        .ok_or_else(|| overflow("allocated_fee"))?;

                    let close_points = close_qty_rational
                        .checked_mul(&price_rational)
                        .ok_or_else(|| overflow("notional_value"))?;
                    let close_notional = close_points
                        .checked_mul(multiplier_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("notional_value"))?;
                    let new_exit_qty_rational = state
                        .exit_quantity
                        .checked_add(&close_qty_rational)
                        .ok_or_else(|| overflow("exit_quantity"))?;
                    new_exit_qty_rational
                        .to_exact_decimal()
                        .ok_or_else(|| overflow("exit_quantity"))?;
                    let new_exit_proceeds = state
                        .exit_proceeds_points
                        .checked_add(&close_points)
                        .ok_or_else(|| overflow("exit_notional"))?;

                    new_exit_proceeds
                        .checked_mul(multiplier_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("exit_notional"))?;
                    new_exit_proceeds
                        .checked_div(&new_exit_qty_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("average_exit_price"))?;

                    let close_outcome = evaluate_exit_slice(
                        &state,
                        &close_qty_rational,
                        &price_rational,
                        multiplier_rational,
                        &close_exit_commission,
                        &close_exit_fee,
                        true,
                        &overflow,
                    )?;

                    summaries.record_realized(
                        &key.account_id,
                        &key.contract,
                        &spec.currency,
                        &fill.fill_id,
                        &close_outcome.leg_gross_pnl,
                        &close_outcome.leg_realized_commission,
                        &close_outcome.leg_realized_fee,
                        &close_outcome.leg_r_state,
                        &state.open_commission,
                        &state.open_fee,
                        &close_outcome.new_open_commission,
                        &close_outcome.new_open_fee,
                    )?;

                    state.open_quantity = ExactRational::zero();
                    state.exit_quantity = new_exit_qty_rational;
                    state.exit_proceeds_points = new_exit_proceeds;
                    state.open_commission = close_outcome.new_open_commission;
                    state.open_fee = close_outcome.new_open_fee;
                    state.realized_gross_pnl = close_outcome.new_trade_gross_pnl;
                    state.realized_commission = close_outcome.new_trade_realized_commission;
                    state.realized_fee = close_outcome.new_trade_realized_fee;
                    state.r_state = close_outcome.new_trade_r_state;
                    state.last_fill_at = fill.timestamp_utc;
                    state.has_missing_fee |= missing_fee;
                    state.has_missing_cost |= missing_cost;

                    state.legs.push(TradeLeg {
                        fill_id: fill.fill_id.clone(),
                        order_id: fill.order_id.clone(),
                        sequence: fill.sequence,
                        timestamp_utc: fill.timestamp_utc,
                        side: fill.side,
                        role: LegRole::ReversalClose,
                        quantity: close_qty,
                        fill_quantity: qty,
                        price,
                        notional_value: close_notional,
                        matched_entry_price: Some(matched_entry),
                        position_quantity_after: Decimal::ZERO,
                        position_average_entry_price_after: None,
                        commission,
                        fee,
                        allocated_commission: close_outcome.allocated_commission,
                        allocated_fee: close_outcome.allocated_fee,
                        allocated_cost: close_outcome.allocated_cost,
                        matched_entry_cost: Some(close_outcome.matched_entry_cost),
                        realized_gross_pnl: Some(close_outcome.realized_gross_pnl),
                        realized_cost: Some(close_outcome.realized_cost),
                        realized_net_pnl: Some(close_outcome.realized_net_pnl),
                    });

                    let new_side = state.side.opposite();
                    let closed_record = finalize_trade(
                        state,
                        &key,
                        spec,
                        multiplier,
                        multiplier_rational,
                        TradeStatus::Closed,
                        Some(fill.timestamp_utc),
                    )?;
                    sequenced_trades.push(closed_record);

                    group.trade_seq = group
                        .trade_seq
                        .checked_add(1)
                        .ok_or_else(|| overflow("trade_sequence"))?;
                    let new_trade_id = format_trade_id(&key, group.trade_seq);
                    let (new_initial_risk, new_positive_risk_rational) =
                        resolve_trade_risk(&new_trade_id, spec, risk_map, &overflow)?;

                    let open_points = open_qty_rational
                        .checked_mul(&price_rational)
                        .ok_or_else(|| overflow("notional_value"))?;
                    let open_notional = open_points
                        .checked_mul(multiplier_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("notional_value"))?;

                    let open_allocated_commission = open_entry_commission
                        .to_monetary_amount()
                        .ok_or_else(|| overflow("allocated_commission"))?;
                    let open_allocated_fee = open_entry_fee
                        .to_monetary_amount()
                        .ok_or_else(|| overflow("allocated_fee"))?;
                    let open_allocated_cost = open_entry_commission
                        .checked_add(&open_entry_fee)
                        .and_then(|cost| cost.to_monetary_amount())
                        .ok_or_else(|| overflow("allocated_cost"))?;

                    summaries.record_open_pool_update(
                        &key.account_id,
                        &key.contract,
                        &spec.currency,
                        &fill.fill_id,
                        &ExactCost::zero(),
                        &ExactCost::zero(),
                        &open_entry_commission,
                        &open_entry_fee,
                    )?;

                    let open_leg = TradeLeg {
                        fill_id: fill.fill_id.clone(),
                        order_id: fill.order_id.clone(),
                        sequence: fill.sequence,
                        timestamp_utc: fill.timestamp_utc,
                        side: fill.side,
                        role: LegRole::ReversalOpen,
                        quantity: open_qty,
                        fill_quantity: qty,
                        price,
                        notional_value: open_notional,
                        matched_entry_price: None,
                        position_quantity_after: open_qty,
                        position_average_entry_price_after: Some(price),
                        commission,
                        fee,
                        allocated_commission: open_allocated_commission,
                        allocated_fee: open_allocated_fee,
                        allocated_cost: open_allocated_cost,
                        matched_entry_cost: None,
                        realized_gross_pnl: None,
                        realized_cost: None,
                        realized_net_pnl: None,
                    };

                    group.active = Some(ActiveTrade {
                        trade_id: new_trade_id,
                        opening_sort_key: sort_key,
                        side: new_side,
                        opened_at: fill.timestamp_utc,
                        last_fill_at: fill.timestamp_utc,
                        open_quantity: open_qty_rational.clone(),
                        open_avg_rational: price_rational,
                        open_avg_entry_price: price,
                        entry_quantity: open_qty_rational.clone(),
                        exit_quantity: ExactRational::zero(),
                        max_quantity: open_qty_rational,
                        entry_cost_points: open_points,
                        exit_proceeds_points: ExactRational::zero(),
                        open_commission: open_entry_commission,
                        open_fee: open_entry_fee,
                        realized_gross_pnl: SignedRational::zero(),
                        realized_commission: ExactCost::zero(),
                        realized_fee: ExactCost::zero(),
                        initial_risk: new_initial_risk,
                        positive_risk_rational: new_positive_risk_rational,
                        r_state: ExactRState::NotCalculable,
                        has_missing_fee: missing_fee,
                        has_missing_cost: missing_cost,
                        legs: vec![open_leg],
                    });
                }
            }
        }
    }

    let mut positions = Vec::new();
    for (key, group) in group_states {
        if let Some(state) = group.active {
            let last_fill_id = state
                .legs
                .last()
                .map(|leg| leg.fill_id.clone())
                .unwrap_or_default();
            let pos_overflow = |field: &'static str| LedgerError::ArithmeticOverflow {
                account_id: key.account_id.clone(),
                contract: key.contract.clone(),
                fill_id: last_fill_id.clone(),
                field,
            };
            let position_quantity = state
                .open_quantity
                .to_exact_decimal()
                .ok_or_else(|| pos_overflow("open_quantity"))?;
            let notional_value = state
                .open_avg_rational
                .checked_mul(&state.open_quantity)
                .and_then(|pts| pts.checked_mul(&group.multiplier_rational))
                .and_then(|val| val.to_rounded_decimal())
                .ok_or_else(|| pos_overflow("position_notional"))?;
            let open_commission = state
                .open_commission
                .to_monetary_amount()
                .ok_or_else(|| pos_overflow("open_commission"))?;
            let open_fee = state
                .open_fee
                .to_monetary_amount()
                .ok_or_else(|| pos_overflow("open_fee"))?;
            let open_cost = state
                .open_commission
                .checked_add(&state.open_fee)
                .and_then(|cost| cost.to_monetary_amount())
                .ok_or_else(|| pos_overflow("open_cost"))?;

            let position = Position {
                account_id: key.account_id.clone(),
                contract: key.contract.clone(),
                instrument: group.spec.instrument.clone(),
                currency: group.spec.currency.clone(),
                contract_multiplier: group.multiplier,
                trade_id: state.trade_id.clone(),
                side: state.side,
                quantity: position_quantity,
                average_entry_price: state.open_avg_entry_price,
                notional_value,
                open_commission,
                open_fee,
                open_cost,
                opened_at: state.opened_at,
                last_fill_at: state.last_fill_at,
                has_missing_fee: state.has_missing_fee,
                has_missing_cost: state.has_missing_cost,
            };

            let open_record = finalize_trade(
                state,
                &key,
                group.spec,
                group.multiplier,
                &group.multiplier_rational,
                TradeStatus::Open,
                None,
            )?;
            sequenced_trades.push(open_record);
            positions.push(position);
        }
    }

    sequenced_trades.sort_by(|lhs, rhs| {
        lhs.trade
            .opened_at
            .cmp(&rhs.trade.opened_at)
            .then_with(|| lhs.trade.account_id.cmp(&rhs.trade.account_id))
            .then_with(|| lhs.trade.contract.cmp(&rhs.trade.contract))
            .then_with(|| lhs.opening_sort_key.cmp(&rhs.opening_sort_key))
    });

    let (currency_summaries, account_currency_summaries) = summaries.finalize(&sequenced_trades)?;

    let trades = sequenced_trades
        .into_iter()
        .map(|record| record.trade)
        .collect();

    Ok(CalculationOutput {
        positions,
        trades,
        currency_summaries,
        account_currency_summaries,
    })
}

#[allow(clippy::too_many_arguments)]
fn evaluate_exit_slice(
    state: &ActiveTrade,
    matched_qty: &ExactRational,
    exit_price: &ExactRational,
    multiplier: &ExactRational,
    exit_commission: &ExactCost,
    exit_fee: &ExactCost,
    is_full_close: bool,
    overflow: &dyn Fn(&'static str) -> LedgerError,
) -> Result<ExitSliceOutcome, LedgerError> {
    let (matched_entry_commission, new_open_commission, matched_entry_fee, new_open_fee) =
        if is_full_close {
            (
                state.open_commission.clone(),
                ExactCost::zero(),
                state.open_fee.clone(),
                ExactCost::zero(),
            )
        } else {
            let match_ratio = matched_qty
                .checked_div(&state.open_quantity)
                .ok_or_else(|| overflow("matched_entry_cost"))?;
            let (mc, rc) = state
                .open_commission
                .checked_split(&match_ratio)
                .ok_or_else(|| overflow("matched_entry_commission"))?;
            let (mf, rf) = state
                .open_fee
                .checked_split(&match_ratio)
                .ok_or_else(|| overflow("matched_entry_fee"))?;
            (mc, rc, mf, rf)
        };

    matched_entry_commission
        .to_monetary_amount()
        .ok_or_else(|| overflow("matched_entry_commission"))?;
    matched_entry_fee
        .to_monetary_amount()
        .ok_or_else(|| overflow("matched_entry_fee"))?;
    let matched_entry_cost = matched_entry_commission
        .checked_add(&matched_entry_fee)
        .and_then(|cost| cost.to_monetary_amount())
        .ok_or_else(|| overflow("matched_entry_cost"))?;

    new_open_commission
        .to_monetary_amount()
        .ok_or_else(|| overflow("open_commission"))?;
    new_open_fee
        .to_monetary_amount()
        .ok_or_else(|| overflow("open_fee"))?;
    new_open_commission
        .checked_add(&new_open_fee)
        .and_then(|cost| cost.to_monetary_amount())
        .ok_or_else(|| overflow("open_cost"))?;

    let allocated_commission = exit_commission
        .to_monetary_amount()
        .ok_or_else(|| overflow("allocated_commission"))?;
    let allocated_fee = exit_fee
        .to_monetary_amount()
        .ok_or_else(|| overflow("allocated_fee"))?;
    let allocated_cost = exit_commission
        .checked_add(exit_fee)
        .and_then(|cost| cost.to_monetary_amount())
        .ok_or_else(|| overflow("allocated_cost"))?;

    let leg_realized_commission = matched_entry_commission
        .checked_add(exit_commission)
        .ok_or_else(|| overflow("realized_commission"))?;
    leg_realized_commission
        .to_monetary_amount()
        .ok_or_else(|| overflow("realized_commission"))?;
    let leg_realized_fee = matched_entry_fee
        .checked_add(exit_fee)
        .ok_or_else(|| overflow("realized_fee"))?;
    leg_realized_fee
        .to_monetary_amount()
        .ok_or_else(|| overflow("realized_fee"))?;
    let leg_realized_cost_exact = leg_realized_commission
        .checked_add(&leg_realized_fee)
        .ok_or_else(|| overflow("realized_cost"))?;
    let realized_cost = leg_realized_cost_exact
        .to_monetary_amount()
        .ok_or_else(|| overflow("realized_cost"))?;

    let price_diff = match state.side {
        PositionSide::Long => {
            SignedRational::diff_non_negative(exit_price, &state.open_avg_rational)
        }
        PositionSide::Short => {
            SignedRational::diff_non_negative(&state.open_avg_rational, exit_price)
        }
    }
    .ok_or_else(|| overflow("realized_gross_pnl"))?;
    let leg_gross_rat = price_diff
        .checked_mul_non_negative(matched_qty)
        .and_then(|pts| pts.checked_mul_non_negative(multiplier))
        .ok_or_else(|| overflow("realized_gross_pnl"))?;
    let realized_gross_pnl = leg_gross_rat
        .to_rounded_decimal()
        .ok_or_else(|| overflow("realized_gross_pnl"))?;

    let leg_net_exact =
        ExactSignedAmount::from_gross_minus_cost(&leg_gross_rat, &leg_realized_cost_exact)
            .ok_or_else(|| overflow("realized_net_pnl"))?;
    let realized_net_pnl = leg_net_exact
        .to_monetary_amount()
        .ok_or_else(|| overflow("realized_net_pnl"))?;

    // Immediately validate cumulative trade realized gross, costs, net P&L, and R
    // so any intermediate or cumulative overflow is attributed directly to this fill.
    let new_trade_gross_pnl = state
        .realized_gross_pnl
        .checked_add(&leg_gross_rat)
        .ok_or_else(|| overflow("realized_gross_pnl"))?;
    new_trade_gross_pnl
        .to_rounded_decimal()
        .ok_or_else(|| overflow("realized_gross_pnl"))?;

    let new_trade_realized_commission = state
        .realized_commission
        .checked_add(&leg_realized_commission)
        .ok_or_else(|| overflow("realized_commission"))?;
    new_trade_realized_commission
        .to_monetary_amount()
        .ok_or_else(|| overflow("realized_commission"))?;

    let new_trade_realized_fee = state
        .realized_fee
        .checked_add(&leg_realized_fee)
        .ok_or_else(|| overflow("realized_fee"))?;
    new_trade_realized_fee
        .to_monetary_amount()
        .ok_or_else(|| overflow("realized_fee"))?;

    let new_trade_realized_cost = new_trade_realized_commission
        .checked_add(&new_trade_realized_fee)
        .ok_or_else(|| overflow("realized_cost"))?;
    new_trade_realized_cost
        .to_monetary_amount()
        .ok_or_else(|| overflow("realized_cost"))?;

    let new_trade_net_exact =
        ExactSignedAmount::from_gross_minus_cost(&new_trade_gross_pnl, &new_trade_realized_cost)
            .ok_or_else(|| overflow("realized_net_pnl"))?;
    new_trade_net_exact
        .to_monetary_amount()
        .ok_or_else(|| overflow("realized_net_pnl"))?;

    let (leg_r_state, new_trade_r_state) = match &state.positive_risk_rational {
        None => (ExactRState::NotCalculable, ExactRState::NotCalculable),
        Some(risk_rat) => {
            let leg_r = match &leg_net_exact {
                ExactSignedAmount::Unknown => ExactRState::Unknown,
                ExactSignedAmount::Known(net_rat) => {
                    let r_rat = net_rat
                        .checked_div_non_negative(risk_rat)
                        .ok_or_else(|| overflow("r_multiple"))?;
                    r_rat
                        .to_rounded_decimal()
                        .ok_or_else(|| overflow("r_multiple"))?;
                    ExactRState::Calculated(r_rat)
                }
            };
            let trade_r = match &new_trade_net_exact {
                ExactSignedAmount::Unknown => ExactRState::Unknown,
                ExactSignedAmount::Known(net_rat) => {
                    let r_rat = net_rat
                        .checked_div_non_negative(risk_rat)
                        .ok_or_else(|| overflow("r_multiple"))?;
                    r_rat
                        .to_rounded_decimal()
                        .ok_or_else(|| overflow("r_multiple"))?;
                    ExactRState::Calculated(r_rat)
                }
            };
            (leg_r, trade_r)
        }
    };

    Ok(ExitSliceOutcome {
        allocated_commission,
        allocated_fee,
        allocated_cost,
        matched_entry_cost,
        realized_gross_pnl,
        realized_cost,
        realized_net_pnl,
        leg_gross_pnl: leg_gross_rat,
        leg_realized_commission,
        leg_realized_fee,
        leg_r_state,
        new_open_commission,
        new_open_fee,
        new_trade_gross_pnl,
        new_trade_realized_commission,
        new_trade_realized_fee,
        new_trade_r_state,
    })
}

pub(crate) fn validate_currency(
    context: &'static str,
    identifier: &str,
    currency: &str,
) -> Result<(), LedgerError> {
    if currency.trim().is_empty() {
        return Err(LedgerError::EmptyField {
            context,
            field: "currency",
        });
    }
    if !currency
        .bytes()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        || !currency.bytes().any(|b| b.is_ascii_uppercase())
    {
        return Err(LedgerError::InvalidCurrency {
            context,
            identifier: identifier.to_string(),
            currency: currency.to_string(),
        });
    }
    Ok(())
}

fn build_contract_map(
    contracts: &[ContractSpec],
) -> Result<BTreeMap<&str, &ContractSpec>, LedgerError> {
    let mut map = BTreeMap::new();
    for spec in contracts {
        if spec.contract.trim().is_empty() {
            return Err(LedgerError::EmptyField {
                context: "ContractSpec",
                field: "contract",
            });
        }
        if spec.instrument.trim().is_empty() {
            return Err(LedgerError::EmptyField {
                context: "ContractSpec",
                field: "instrument",
            });
        }
        validate_currency("ContractSpec", &spec.contract, &spec.currency)?;
        if spec.multiplier.scale() > MAX_INPUT_SCALE {
            return Err(LedgerError::ScaleOutOfBounds {
                context: "ContractSpec",
                identifier: spec.contract.clone(),
                field: "multiplier",
                scale: spec.multiplier.scale(),
                max_scale: MAX_INPUT_SCALE,
            });
        }
        if spec.multiplier <= Decimal::ZERO {
            return Err(LedgerError::NonPositiveMultiplier {
                contract: spec.contract.clone(),
                multiplier: spec.multiplier,
            });
        }
        if spec.multiplier < MIN_CONTRACT_MULTIPLIER || spec.multiplier > MAX_CONTRACT_MULTIPLIER {
            return Err(LedgerError::MultiplierOutOfBounds {
                contract: spec.contract.clone(),
                multiplier: spec.multiplier,
                min: MIN_CONTRACT_MULTIPLIER,
                max: MAX_CONTRACT_MULTIPLIER,
            });
        }
        if map.insert(spec.contract.as_str(), spec).is_some() {
            return Err(LedgerError::DuplicateContractSpec {
                contract: spec.contract.clone(),
            });
        }
    }
    Ok(map)
}

fn build_trade_risk_map(
    trade_risks: &[TradeRisk],
) -> Result<BTreeMap<&str, &TradeRisk>, LedgerError> {
    let mut map = BTreeMap::new();
    for risk in trade_risks {
        if risk.trade_id.trim().is_empty() {
            return Err(LedgerError::EmptyField {
                context: "TradeRisk",
                field: "trade_id",
            });
        }
        validate_currency("TradeRisk", &risk.trade_id, &risk.currency)?;
        if let Some(initial_risk) = risk.initial_risk {
            if initial_risk.scale() > MAX_INPUT_SCALE {
                return Err(LedgerError::ScaleOutOfBounds {
                    context: "TradeRisk",
                    identifier: risk.trade_id.clone(),
                    field: "initial_risk",
                    scale: initial_risk.scale(),
                    max_scale: MAX_INPUT_SCALE,
                });
            }
            if initial_risk < Decimal::ZERO {
                return Err(LedgerError::NegativeInitialRisk {
                    trade_id: risk.trade_id.clone(),
                    initial_risk,
                });
            }
            if initial_risk > MAX_INITIAL_RISK {
                return Err(LedgerError::InitialRiskOutOfBounds {
                    trade_id: risk.trade_id.clone(),
                    initial_risk,
                    max: MAX_INITIAL_RISK,
                });
            }
        }
        if map.insert(risk.trade_id.as_str(), risk).is_some() {
            return Err(LedgerError::DuplicateTradeRisk {
                trade_id: risk.trade_id.clone(),
            });
        }
    }
    Ok(map)
}

fn validate_fill(
    fill: &Fill,
    contract_map: &BTreeMap<&str, &ContractSpec>,
) -> Result<(), LedgerError> {
    if fill.fill_id.trim().is_empty() {
        return Err(LedgerError::EmptyField {
            context: "Fill",
            field: "fill_id",
        });
    }
    if fill.account_id.trim().is_empty() {
        return Err(LedgerError::EmptyField {
            context: "Fill",
            field: "account_id",
        });
    }
    if fill.contract.trim().is_empty() {
        return Err(LedgerError::EmptyField {
            context: "Fill",
            field: "contract",
        });
    }
    if !contract_map.contains_key(fill.contract.as_str()) {
        return Err(LedgerError::UnknownContract {
            fill_id: fill.fill_id.clone(),
            contract: fill.contract.clone(),
        });
    }
    if fill.quantity.scale() > MAX_INPUT_SCALE {
        return Err(LedgerError::ScaleOutOfBounds {
            context: "Fill",
            identifier: fill.fill_id.clone(),
            field: "quantity",
            scale: fill.quantity.scale(),
            max_scale: MAX_INPUT_SCALE,
        });
    }
    if fill.quantity <= Decimal::ZERO {
        return Err(LedgerError::NonPositiveQuantity {
            fill_id: fill.fill_id.clone(),
            quantity: fill.quantity,
        });
    }
    if fill.quantity > MAX_FILL_QUANTITY {
        return Err(LedgerError::QuantityOutOfBounds {
            fill_id: fill.fill_id.clone(),
            quantity: fill.quantity,
            max: MAX_FILL_QUANTITY,
        });
    }
    if fill.price.scale() > MAX_INPUT_SCALE {
        return Err(LedgerError::ScaleOutOfBounds {
            context: "Fill",
            identifier: fill.fill_id.clone(),
            field: "price",
            scale: fill.price.scale(),
            max_scale: MAX_INPUT_SCALE,
        });
    }
    if fill.price <= Decimal::ZERO {
        return Err(LedgerError::NonPositivePrice {
            fill_id: fill.fill_id.clone(),
            price: fill.price,
        });
    }
    if fill.price > MAX_FILL_PRICE {
        return Err(LedgerError::PriceOutOfBounds {
            fill_id: fill.fill_id.clone(),
            price: fill.price,
            max: MAX_FILL_PRICE,
        });
    }
    if let Some(commission) = fill.commission {
        if commission.scale() > MAX_INPUT_SCALE {
            return Err(LedgerError::ScaleOutOfBounds {
                context: "Fill",
                identifier: fill.fill_id.clone(),
                field: "commission",
                scale: commission.scale(),
                max_scale: MAX_INPUT_SCALE,
            });
        }
        if commission < Decimal::ZERO {
            return Err(LedgerError::NegativeCommission {
                fill_id: fill.fill_id.clone(),
                commission,
            });
        }
        if commission > MAX_FILL_COST {
            return Err(LedgerError::CommissionOutOfBounds {
                fill_id: fill.fill_id.clone(),
                commission,
                max: MAX_FILL_COST,
            });
        }
    }
    if let Some(fee) = fill.fee {
        if fee.scale() > MAX_INPUT_SCALE {
            return Err(LedgerError::ScaleOutOfBounds {
                context: "Fill",
                identifier: fill.fill_id.clone(),
                field: "fee",
                scale: fee.scale(),
                max_scale: MAX_INPUT_SCALE,
            });
        }
        if fee < Decimal::ZERO {
            return Err(LedgerError::NegativeFee {
                fill_id: fill.fill_id.clone(),
                fee,
            });
        }
        if fee > MAX_FILL_COST {
            return Err(LedgerError::FeeOutOfBounds {
                fill_id: fill.fill_id.clone(),
                fee,
                max: MAX_FILL_COST,
            });
        }
    }
    Ok(())
}

fn validate_unique_group_keys(
    key: &PositionKey,
    sorted_entries: &[(FillSortKey, &Fill)],
) -> Result<(), LedgerError> {
    for pair in sorted_entries.windows(2) {
        if pair[0].0 == pair[1].0 {
            return Err(LedgerError::DuplicateSortKey {
                account_id: key.account_id.clone(),
                contract: key.contract.clone(),
                timestamp_utc: pair[0].0.timestamp_utc,
                sequence: pair[0].0.sequence,
                fill_id: pair[0].0.fill_id.clone(),
            });
        }
    }

    let mut seen_fill_ids = BTreeSet::new();
    for (_, fill) in sorted_entries {
        if !seen_fill_ids.insert(fill.fill_id.as_str()) {
            return Err(LedgerError::DuplicateFillId {
                account_id: key.account_id.clone(),
                contract: key.contract.clone(),
                fill_id: fill.fill_id.clone(),
            });
        }
    }
    Ok(())
}

/// Formats a collision-free trade ID from `(account_id, contract, seq)`.
///
/// Percent-encodes `%` (`%25`) and `:` (`%3A`) inside `account_id` and
/// `contract` so the `:` field separators are unambiguous across arbitrary
/// account and contract identifiers (for example, `("A:B", "C")` -> `"A%3AB:C:1"`
/// vs `("A", "B:C")` -> `"A:B%3AC:1"`), while ordinary identifiers without `:`
/// or `%` stay directly readable (such as `"DEMO-A:SYN-IDX:1"`).
fn format_trade_id(key: &PositionKey, seq: u64) -> String {
    format!(
        "{}:{}:{seq}",
        encode_trade_id_segment(&key.account_id),
        encode_trade_id_segment(&key.contract)
    )
}

fn encode_trade_id_segment(segment: &str) -> String {
    let mut encoded = String::with_capacity(segment.len());
    for ch in segment.chars() {
        match ch {
            '%' => encoded.push_str("%25"),
            ':' => encoded.push_str("%3A"),
            other => encoded.push(other),
        }
    }
    encoded
}

#[allow(clippy::too_many_arguments)]
fn finalize_trade(
    state: ActiveTrade,
    key: &PositionKey,
    spec: &ContractSpec,
    multiplier: Decimal,
    multiplier_rational: &ExactRational,
    status: TradeStatus,
    closed_at: Option<UtcTimestamp>,
) -> Result<TradeRecord, LedgerError> {
    let last_fill_id = state
        .legs
        .last()
        .map(|leg| leg.fill_id.clone())
        .unwrap_or_default();
    let last_exit_fill_id = state
        .legs
        .iter()
        .rev()
        .find(|leg| leg.role.is_exit())
        .map(|leg| leg.fill_id.clone());

    let overflow = |field: &'static str| LedgerError::ArithmeticOverflow {
        account_id: key.account_id.clone(),
        contract: key.contract.clone(),
        fill_id: last_fill_id.clone(),
        field,
    };
    let exit_overflow = |field: &'static str| LedgerError::ArithmeticOverflow {
        account_id: key.account_id.clone(),
        contract: key.contract.clone(),
        fill_id: last_exit_fill_id
            .clone()
            .unwrap_or_else(|| last_fill_id.clone()),
        field,
    };

    let entry_quantity = state
        .entry_quantity
        .to_exact_decimal()
        .ok_or_else(|| overflow("entry_quantity"))?;
    let exit_quantity = state
        .exit_quantity
        .to_exact_decimal()
        .ok_or_else(|| overflow("exit_quantity"))?;
    let open_quantity = state
        .open_quantity
        .to_exact_decimal()
        .ok_or_else(|| overflow("open_quantity"))?;
    let max_quantity = state
        .max_quantity
        .to_exact_decimal()
        .ok_or_else(|| overflow("max_quantity"))?;

    let average_entry_price = state
        .entry_cost_points
        .checked_div(&state.entry_quantity)
        .and_then(|avg| avg.to_rounded_decimal())
        .ok_or_else(|| overflow("average_entry_price"))?;

    let average_exit_price = if !state.exit_quantity.is_zero() {
        Some(
            state
                .exit_proceeds_points
                .checked_div(&state.exit_quantity)
                .and_then(|avg| avg.to_rounded_decimal())
                .ok_or_else(|| exit_overflow("average_exit_price"))?,
        )
    } else {
        None
    };

    let entry_notional = state
        .entry_cost_points
        .checked_mul(multiplier_rational)
        .and_then(|val| val.to_rounded_decimal())
        .ok_or_else(|| overflow("entry_notional"))?;

    let exit_notional = state
        .exit_proceeds_points
        .checked_mul(multiplier_rational)
        .and_then(|val| val.to_rounded_decimal())
        .ok_or_else(|| exit_overflow("exit_notional"))?;

    let realized_gross_pnl = state
        .realized_gross_pnl
        .to_rounded_decimal()
        .ok_or_else(|| exit_overflow("realized_gross_pnl"))?;
    let realized_commission = state
        .realized_commission
        .to_monetary_amount()
        .ok_or_else(|| exit_overflow("realized_commission"))?;
    let realized_fee = state
        .realized_fee
        .to_monetary_amount()
        .ok_or_else(|| exit_overflow("realized_fee"))?;
    let realized_cost_exact = state
        .realized_commission
        .checked_add(&state.realized_fee)
        .ok_or_else(|| exit_overflow("realized_cost"))?;
    let realized_cost = realized_cost_exact
        .to_monetary_amount()
        .ok_or_else(|| exit_overflow("realized_cost"))?;
    let realized_net_pnl =
        ExactSignedAmount::from_gross_minus_cost(&state.realized_gross_pnl, &realized_cost_exact)
            .and_then(|net| net.to_monetary_amount())
            .ok_or_else(|| exit_overflow("realized_net_pnl"))?;

    let open_commission = state
        .open_commission
        .to_monetary_amount()
        .ok_or_else(|| overflow("open_commission"))?;
    let open_fee = state
        .open_fee
        .to_monetary_amount()
        .ok_or_else(|| overflow("open_fee"))?;
    let open_cost = state
        .open_commission
        .checked_add(&state.open_fee)
        .and_then(|cost| cost.to_monetary_amount())
        .ok_or_else(|| overflow("open_cost"))?;

    let r_multiple = state
        .r_state
        .to_r_multiple()
        .ok_or_else(|| exit_overflow("r_multiple"))?;

    let open_average_entry_price = match status {
        TradeStatus::Open => Some(state.open_avg_entry_price),
        TradeStatus::Closed => None,
    };

    let trade = Trade {
        trade_id: state.trade_id,
        account_id: key.account_id.clone(),
        contract: key.contract.clone(),
        instrument: spec.instrument.clone(),
        currency: spec.currency.clone(),
        contract_multiplier: multiplier,
        side: state.side,
        status,
        opened_at: state.opened_at,
        closed_at,
        entry_quantity,
        exit_quantity,
        open_quantity,
        max_quantity,
        average_entry_price,
        open_average_entry_price,
        average_exit_price,
        entry_notional,
        exit_notional,
        realized_gross_pnl,
        realized_commission,
        realized_fee,
        realized_cost,
        realized_net_pnl,
        open_commission,
        open_fee,
        open_cost,
        initial_risk: state.initial_risk,
        r_multiple,
        has_missing_fee: state.has_missing_fee,
        has_missing_cost: state.has_missing_cost,
        legs: state.legs,
    };

    Ok(TradeRecord {
        opening_sort_key: state.opening_sort_key,
        trade,
        last_fill_id,
    })
}

fn update_open_pool(
    known_sum: &ExactRational,
    unknown_count: u64,
    old: &ExactCost,
    new: &ExactCost,
) -> Option<(ExactRational, u64)> {
    let (after_remove_sum, after_remove_unknown) = match old {
        ExactCost::Known(prev) => (known_sum.checked_sub(prev)?, unknown_count),
        ExactCost::Unknown => (known_sum.clone(), unknown_count.checked_sub(1)?),
    };
    let (next_sum, next_unknown) = match new {
        ExactCost::Known(next) => (after_remove_sum.checked_add(next)?, after_remove_unknown),
        ExactCost::Unknown => (after_remove_sum, after_remove_unknown.checked_add(1)?),
    };
    Some((next_sum, next_unknown))
}

struct SummaryAccumulator {
    closed_trade_count: u64,
    open_trade_count: u64,
    missing_cost_trade_count: u64,
    realized_gross_pnl: SignedRational,
    realized_commission: ExactCost,
    realized_fee: ExactCost,
    known_open_commission: ExactRational,
    unknown_open_commission_count: u64,
    known_open_fee: ExactRational,
    unknown_open_fee_count: u64,
    r_calculated_trade_count: u64,
    r_state: ExactRState,
}

impl SummaryAccumulator {
    fn new() -> Self {
        Self {
            closed_trade_count: 0,
            open_trade_count: 0,
            missing_cost_trade_count: 0,
            realized_gross_pnl: SignedRational::zero(),
            realized_commission: ExactCost::zero(),
            realized_fee: ExactCost::zero(),
            known_open_commission: ExactRational::zero(),
            unknown_open_commission_count: 0,
            known_open_fee: ExactRational::zero(),
            unknown_open_fee_count: 0,
            r_calculated_trade_count: 0,
            r_state: ExactRState::NotCalculable,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_open_pool_update(
        &mut self,
        account_id: &str,
        contract: &str,
        fill_id: &str,
        old_open_commission: &ExactCost,
        old_open_fee: &ExactCost,
        new_open_commission: &ExactCost,
        new_open_fee: &ExactCost,
        fields: SummaryFieldNames,
    ) -> Result<(), LedgerError> {
        let overflow = |field: &'static str| LedgerError::ArithmeticOverflow {
            account_id: account_id.to_string(),
            contract: contract.to_string(),
            fill_id: fill_id.to_string(),
            field,
        };

        let (next_comm_sum, next_comm_unknown) = update_open_pool(
            &self.known_open_commission,
            self.unknown_open_commission_count,
            old_open_commission,
            new_open_commission,
        )
        .ok_or_else(|| overflow(fields.open_commission))?;
        if next_comm_unknown == 0 {
            next_comm_sum
                .to_rounded_decimal()
                .ok_or_else(|| overflow(fields.open_commission))?;
        }

        let (next_fee_sum, next_fee_unknown) = update_open_pool(
            &self.known_open_fee,
            self.unknown_open_fee_count,
            old_open_fee,
            new_open_fee,
        )
        .ok_or_else(|| overflow(fields.open_fee))?;
        if next_fee_unknown == 0 {
            next_fee_sum
                .to_rounded_decimal()
                .ok_or_else(|| overflow(fields.open_fee))?;
        }

        if next_comm_unknown == 0 && next_fee_unknown == 0 {
            next_comm_sum
                .checked_add(&next_fee_sum)
                .and_then(|sum| sum.to_rounded_decimal())
                .ok_or_else(|| overflow(fields.open_cost))?;
        }

        self.known_open_commission = next_comm_sum;
        self.unknown_open_commission_count = next_comm_unknown;
        self.known_open_fee = next_fee_sum;
        self.unknown_open_fee_count = next_fee_unknown;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_realized(
        &mut self,
        account_id: &str,
        contract: &str,
        fill_id: &str,
        gross_pnl: &SignedRational,
        realized_commission: &ExactCost,
        realized_fee: &ExactCost,
        delta_r: &ExactRState,
        old_open_commission: &ExactCost,
        old_open_fee: &ExactCost,
        new_open_commission: &ExactCost,
        new_open_fee: &ExactCost,
        fields: SummaryFieldNames,
    ) -> Result<(), LedgerError> {
        let overflow = |field: &'static str| LedgerError::ArithmeticOverflow {
            account_id: account_id.to_string(),
            contract: contract.to_string(),
            fill_id: fill_id.to_string(),
            field,
        };

        let new_gross = self
            .realized_gross_pnl
            .checked_add(gross_pnl)
            .ok_or_else(|| overflow(fields.realized_gross_pnl))?;
        new_gross
            .to_rounded_decimal()
            .ok_or_else(|| overflow(fields.realized_gross_pnl))?;

        let new_realized_comm = self
            .realized_commission
            .checked_add(realized_commission)
            .ok_or_else(|| overflow(fields.realized_commission))?;
        new_realized_comm
            .to_monetary_amount()
            .ok_or_else(|| overflow(fields.realized_commission))?;

        let new_realized_fee = self
            .realized_fee
            .checked_add(realized_fee)
            .ok_or_else(|| overflow(fields.realized_fee))?;
        new_realized_fee
            .to_monetary_amount()
            .ok_or_else(|| overflow(fields.realized_fee))?;

        let new_realized_cost = new_realized_comm
            .checked_add(&new_realized_fee)
            .ok_or_else(|| overflow(fields.realized_cost))?;
        new_realized_cost
            .to_monetary_amount()
            .ok_or_else(|| overflow(fields.realized_cost))?;

        ExactSignedAmount::from_gross_minus_cost(&new_gross, &new_realized_cost)
            .and_then(|net| net.to_monetary_amount())
            .ok_or_else(|| overflow(fields.realized_net_pnl))?;

        let next_r_state = match delta_r {
            ExactRState::NotCalculable => self.r_state.clone(),
            ExactRState::Unknown => ExactRState::Unknown,
            ExactRState::Calculated(r) => match &self.r_state {
                ExactRState::NotCalculable => ExactRState::Calculated(r.clone()),
                ExactRState::Calculated(prev) => {
                    let sum = prev
                        .checked_add(r)
                        .ok_or_else(|| overflow(fields.total_r))?;
                    sum.to_rounded_decimal()
                        .ok_or_else(|| overflow(fields.total_r))?;
                    ExactRState::Calculated(sum)
                }
                ExactRState::Unknown => ExactRState::Unknown,
            },
        };

        self.apply_open_pool_update(
            account_id,
            contract,
            fill_id,
            old_open_commission,
            old_open_fee,
            new_open_commission,
            new_open_fee,
            fields,
        )?;

        self.realized_gross_pnl = new_gross;
        self.realized_commission = new_realized_comm;
        self.realized_fee = new_realized_fee;
        self.r_state = next_r_state;
        Ok(())
    }

    fn apply_trade_counts(
        &mut self,
        record: &TradeRecord,
        fields: SummaryFieldNames,
    ) -> Result<(), LedgerError> {
        let count_overflow = |field: &'static str| LedgerError::ArithmeticOverflow {
            account_id: record.trade.account_id.clone(),
            contract: record.trade.contract.clone(),
            fill_id: record.last_fill_id.clone(),
            field,
        };

        match record.trade.status {
            TradeStatus::Closed => {
                self.closed_trade_count = self
                    .closed_trade_count
                    .checked_add(1)
                    .ok_or_else(|| count_overflow(fields.trade_count))?;
            }
            TradeStatus::Open => {
                self.open_trade_count = self
                    .open_trade_count
                    .checked_add(1)
                    .ok_or_else(|| count_overflow(fields.trade_count))?;
            }
        }
        if record.trade.has_missing_cost {
            self.missing_cost_trade_count = self
                .missing_cost_trade_count
                .checked_add(1)
                .ok_or_else(|| count_overflow(fields.trade_count))?;
        }
        if record.trade.r_multiple.is_calculated() {
            self.r_calculated_trade_count = self
                .r_calculated_trade_count
                .checked_add(1)
                .ok_or_else(|| count_overflow(fields.total_r))?;
        }
        Ok(())
    }

    fn into_currency_summary(self, currency: String) -> CurrencySummary {
        let realized_gross_pnl = self
            .realized_gross_pnl
            .to_rounded_decimal()
            .expect("validated during accumulation");
        let realized_commission = self
            .realized_commission
            .to_monetary_amount()
            .expect("validated during accumulation");
        let realized_fee = self
            .realized_fee
            .to_monetary_amount()
            .expect("validated during accumulation");
        let realized_cost_exact = self
            .realized_commission
            .checked_add(&self.realized_fee)
            .expect("validated during accumulation");
        let realized_cost = realized_cost_exact
            .to_monetary_amount()
            .expect("validated during accumulation");
        let realized_net_pnl = ExactSignedAmount::from_gross_minus_cost(
            &self.realized_gross_pnl,
            &realized_cost_exact,
        )
        .and_then(|net| net.to_monetary_amount())
        .expect("validated during accumulation");

        let open_commission = if self.unknown_open_commission_count == 0 {
            MonetaryAmount::Known(
                self.known_open_commission
                    .to_rounded_decimal()
                    .expect("validated during accumulation"),
            )
        } else {
            MonetaryAmount::Unknown
        };
        let open_fee = if self.unknown_open_fee_count == 0 {
            MonetaryAmount::Known(
                self.known_open_fee
                    .to_rounded_decimal()
                    .expect("validated during accumulation"),
            )
        } else {
            MonetaryAmount::Unknown
        };
        let open_cost =
            if self.unknown_open_commission_count == 0 && self.unknown_open_fee_count == 0 {
                MonetaryAmount::Known(
                    self.known_open_commission
                        .checked_add(&self.known_open_fee)
                        .and_then(|sum| sum.to_rounded_decimal())
                        .expect("validated during accumulation"),
                )
            } else {
                MonetaryAmount::Unknown
            };
        let total_r = self
            .r_state
            .to_r_multiple()
            .expect("validated during accumulation");

        CurrencySummary {
            currency,
            closed_trade_count: self.closed_trade_count,
            open_trade_count: self.open_trade_count,
            missing_cost_trade_count: self.missing_cost_trade_count,
            realized_gross_pnl,
            realized_commission,
            realized_fee,
            realized_cost,
            realized_net_pnl,
            open_commission,
            open_fee,
            open_cost,
            r_calculated_trade_count: self.r_calculated_trade_count,
            total_r,
        }
    }

    fn into_account_currency_summary(
        self,
        account_id: String,
        currency: String,
    ) -> AccountCurrencySummary {
        let base = self.into_currency_summary(currency);
        AccountCurrencySummary {
            account_id,
            currency: base.currency,
            closed_trade_count: base.closed_trade_count,
            open_trade_count: base.open_trade_count,
            missing_cost_trade_count: base.missing_cost_trade_count,
            realized_gross_pnl: base.realized_gross_pnl,
            realized_commission: base.realized_commission,
            realized_fee: base.realized_fee,
            realized_cost: base.realized_cost,
            realized_net_pnl: base.realized_net_pnl,
            open_commission: base.open_commission,
            open_fee: base.open_fee,
            open_cost: base.open_cost,
            r_calculated_trade_count: base.r_calculated_trade_count,
            total_r: base.total_r,
        }
    }
}

#[derive(Clone, Copy)]
struct SummaryFieldNames {
    trade_count: &'static str,
    realized_gross_pnl: &'static str,
    realized_commission: &'static str,
    realized_fee: &'static str,
    realized_cost: &'static str,
    realized_net_pnl: &'static str,
    open_commission: &'static str,
    open_fee: &'static str,
    open_cost: &'static str,
    total_r: &'static str,
}

const CURRENCY_SUMMARY_FIELDS: SummaryFieldNames = SummaryFieldNames {
    trade_count: "currency_trade_count",
    realized_gross_pnl: "currency_realized_gross_pnl",
    realized_commission: "currency_realized_commission",
    realized_fee: "currency_realized_fee",
    realized_cost: "currency_realized_cost",
    realized_net_pnl: "currency_realized_net_pnl",
    open_commission: "currency_open_commission",
    open_fee: "currency_open_fee",
    open_cost: "currency_open_cost",
    total_r: "currency_total_r",
};

const ACCOUNT_CURRENCY_SUMMARY_FIELDS: SummaryFieldNames = SummaryFieldNames {
    trade_count: "account_currency_trade_count",
    realized_gross_pnl: "account_currency_realized_gross_pnl",
    realized_commission: "account_currency_realized_commission",
    realized_fee: "account_currency_realized_fee",
    realized_cost: "account_currency_realized_cost",
    realized_net_pnl: "account_currency_realized_net_pnl",
    open_commission: "account_currency_open_commission",
    open_fee: "account_currency_open_fee",
    open_cost: "account_currency_open_cost",
    total_r: "account_currency_total_r",
};

struct SummaryState {
    by_account_currency: BTreeMap<(String, String), SummaryAccumulator>,
    by_currency: BTreeMap<String, SummaryAccumulator>,
}

impl SummaryState {
    fn new() -> Self {
        Self {
            by_account_currency: BTreeMap::new(),
            by_currency: BTreeMap::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record_open_pool_update(
        &mut self,
        account_id: &str,
        contract: &str,
        currency: &str,
        fill_id: &str,
        old_open_commission: &ExactCost,
        old_open_fee: &ExactCost,
        new_open_commission: &ExactCost,
        new_open_fee: &ExactCost,
    ) -> Result<(), LedgerError> {
        self.by_account_currency
            .entry((account_id.to_string(), currency.to_string()))
            .or_insert_with(SummaryAccumulator::new)
            .apply_open_pool_update(
                account_id,
                contract,
                fill_id,
                old_open_commission,
                old_open_fee,
                new_open_commission,
                new_open_fee,
                ACCOUNT_CURRENCY_SUMMARY_FIELDS,
            )?;
        self.by_currency
            .entry(currency.to_string())
            .or_insert_with(SummaryAccumulator::new)
            .apply_open_pool_update(
                account_id,
                contract,
                fill_id,
                old_open_commission,
                old_open_fee,
                new_open_commission,
                new_open_fee,
                CURRENCY_SUMMARY_FIELDS,
            )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn record_realized(
        &mut self,
        account_id: &str,
        contract: &str,
        currency: &str,
        fill_id: &str,
        gross_pnl: &SignedRational,
        realized_commission: &ExactCost,
        realized_fee: &ExactCost,
        delta_r: &ExactRState,
        old_open_commission: &ExactCost,
        old_open_fee: &ExactCost,
        new_open_commission: &ExactCost,
        new_open_fee: &ExactCost,
    ) -> Result<(), LedgerError> {
        self.by_account_currency
            .entry((account_id.to_string(), currency.to_string()))
            .or_insert_with(SummaryAccumulator::new)
            .apply_realized(
                account_id,
                contract,
                fill_id,
                gross_pnl,
                realized_commission,
                realized_fee,
                delta_r,
                old_open_commission,
                old_open_fee,
                new_open_commission,
                new_open_fee,
                ACCOUNT_CURRENCY_SUMMARY_FIELDS,
            )?;
        self.by_currency
            .entry(currency.to_string())
            .or_insert_with(SummaryAccumulator::new)
            .apply_realized(
                account_id,
                contract,
                fill_id,
                gross_pnl,
                realized_commission,
                realized_fee,
                delta_r,
                old_open_commission,
                old_open_fee,
                new_open_commission,
                new_open_fee,
                CURRENCY_SUMMARY_FIELDS,
            )?;
        Ok(())
    }

    fn finalize(
        mut self,
        records: &[TradeRecord],
    ) -> Result<(Vec<CurrencySummary>, Vec<AccountCurrencySummary>), LedgerError> {
        for record in records {
            self.by_account_currency
                .entry((
                    record.trade.account_id.clone(),
                    record.trade.currency.clone(),
                ))
                .or_insert_with(SummaryAccumulator::new)
                .apply_trade_counts(record, ACCOUNT_CURRENCY_SUMMARY_FIELDS)?;

            self.by_currency
                .entry(record.trade.currency.clone())
                .or_insert_with(SummaryAccumulator::new)
                .apply_trade_counts(record, CURRENCY_SUMMARY_FIELDS)?;
        }

        let currency_summaries = self
            .by_currency
            .into_iter()
            .map(|(currency, acc)| acc.into_currency_summary(currency))
            .collect();
        let account_currency_summaries = self
            .by_account_currency
            .into_iter()
            .map(|((account_id, currency), acc)| {
                acc.into_account_currency_summary(account_id, currency)
            })
            .collect();

        Ok((currency_summaries, account_currency_summaries))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{
        parse_contract_multiplier, parse_exact_input_decimal, parse_fill_cost, parse_fill_price,
        parse_fill_quantity, parse_initial_risk, DecimalParseError, Side,
        MAX_WORST_CASE_FILLS_BEFORE_NOTIONAL_OVERFLOW,
    };

    fn dec(value: &str) -> Decimal {
        Decimal::from_str_exact(value).expect("valid exact decimal literal")
    }

    fn ts(value: &str) -> UtcTimestamp {
        UtcTimestamp::parse_rfc3339_utc(value).expect("valid UTC timestamp")
    }

    fn sample_contract() -> ContractSpec {
        ContractSpec {
            contract: "SYN-IDX".to_string(),
            instrument: "SYN-IDX".to_string(),
            currency: "USD".to_string(),
            multiplier: dec("5"),
        }
    }

    fn sample_fill(fill_id: &str, timestamp: &str, side: Side, qty: &str, price: &str) -> Fill {
        Fill {
            fill_id: fill_id.to_string(),
            order_id: Some("ORD-1".to_string()),
            sequence: None,
            timestamp_utc: ts(timestamp),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-IDX".to_string(),
            side,
            quantity: dec(qty),
            price: dec(price),
            commission: Some(dec("1.30")),
            fee: Some(dec("0.56")),
        }
    }

    #[test]
    fn documented_intake_bounds_and_capacity_calculation_hold() {
        assert_eq!(MAX_INPUT_SCALE, 10);
        assert_eq!(MAX_FILL_QUANTITY, dec("1000000000"));
        assert_eq!(MAX_FILL_PRICE, dec("1000000000"));
        assert_eq!(MIN_CONTRACT_MULTIPLIER, dec("0.000001"));
        assert_eq!(MAX_CONTRACT_MULTIPLIER, dec("100000"));
        assert_eq!(MAX_FILL_COST, dec("1000000000000"));

        // Worst-case single-fill notional: 1e9 * 1e9 * 1e5 = 1e23.
        let worst_fill_notional = MAX_FILL_QUANTITY
            .checked_mul(MAX_FILL_PRICE)
            .expect("1e18")
            .checked_mul(MAX_CONTRACT_MULTIPLIER)
            .expect("1e23");
        assert_eq!(worst_fill_notional, dec("100000000000000000000000"));

        // floor(Decimal::MAX / 1e23) = 792_281 fills fit; 792_282 overflows.
        let max_fills = Decimal::from(MAX_WORST_CASE_FILLS_BEFORE_NOTIONAL_OVERFLOW);
        assert_eq!(MAX_WORST_CASE_FILLS_BEFORE_NOTIONAL_OVERFLOW, 792_281);
        assert!(worst_fill_notional.checked_mul(max_fills).is_some());
        assert!(worst_fill_notional
            .checked_mul(Decimal::from(
                MAX_WORST_CASE_FILLS_BEFORE_NOTIONAL_OVERFLOW + 1
            ))
            .is_none());
    }

    #[test]
    fn exact_decimal_parsing_and_json_deserialization_reject_over_scale_and_over_bound() {
        // Regression case: "1000000000000.00000000000000001" has 17 decimal places
        // and exceeds 28-digit Decimal precision; must be rejected before rounding.
        assert!(matches!(
            parse_exact_input_decimal("1000000000000.00000000000000001"),
            Err(DecimalParseError::ScaleExceedsMax {
                scale: 17,
                max_scale: 10,
                ..
            })
        ));
        assert!(parse_fill_quantity("1000000000000.00000000000000001").is_err());

        // Within numeric bounds (<= 1e9) but 11 decimal places (> MAX_INPUT_SCALE = 10).
        assert!(matches!(
            parse_fill_quantity("1.00000000001"),
            Err(DecimalParseError::ScaleExceedsMax {
                scale: 11,
                max_scale: 10,
                ..
            })
        ));
        assert!(matches!(
            parse_fill_price("100.00000000000"),
            Err(DecimalParseError::ScaleExceedsMax {
                scale: 11,
                max_scale: 10,
                ..
            })
        ));

        // Exactly 10 decimal places within bounds is accepted losslessly.
        assert_eq!(parse_fill_quantity("0.0000000001"), Ok(dec("0.0000000001")));
        assert_eq!(
            parse_fill_price("999999999.9999999999"),
            Ok(dec("999999999.9999999999"))
        );
        assert_eq!(
            parse_contract_multiplier("0.000001"),
            Ok(MIN_CONTRACT_MULTIPLIER)
        );
        assert_eq!(
            parse_contract_multiplier("100000"),
            Ok(MAX_CONTRACT_MULTIPLIER)
        );
        assert_eq!(parse_fill_cost("1000000000000"), Ok(MAX_FILL_COST));

        // Out of numeric bounds rejected on parse.
        assert!(matches!(
            parse_fill_quantity("1000000001"),
            Err(DecimalParseError::OutOfBounds {
                field: "quantity",
                ..
            })
        ));
        assert!(matches!(
            parse_fill_price("1000000001"),
            Err(DecimalParseError::OutOfBounds { field: "price", .. })
        ));
        assert!(matches!(
            parse_contract_multiplier("100001"),
            Err(DecimalParseError::OutOfBounds {
                field: "multiplier",
                ..
            })
        ));

        // 31 total digits with scale 10 still fails Decimal::from_str_exact without rounding.
        assert!(matches!(
            parse_exact_input_decimal("100000000000000000000.0000000001"),
            Err(DecimalParseError::PrecisionOrRangeOverflow { .. })
        ));
        // Scale 10 but strictly above 1e9 is rejected by bounds without rounding.
        assert!(matches!(
            parse_fill_quantity("1000000000.0000000001"),
            Err(DecimalParseError::OutOfBounds {
                field: "quantity",
                ..
            })
        ));

        // JSON deserialization rejects binary float numbers, over-scale strings, and over-bound strings.
        assert!(serde_json::from_str::<ContractSpec>(
            r#"{"contract":"SYN-X","instrument":"SYN-X","currency":"USD","multiplier":"1.00000000001"}"#
        )
        .is_err());
        assert!(serde_json::from_str::<ContractSpec>(
            r#"{"contract":"SYN-X","instrument":"SYN-X","currency":"USD","multiplier":"100001"}"#
        )
        .is_err());
        assert!(serde_json::from_str::<ContractSpec>(
            r#"{"contract":"SYN-X","instrument":"SYN-X","currency":"USD","multiplier":5.0}"#
        )
        .is_err());
        // Missing currency is rejected on ContractSpec JSON.
        assert!(serde_json::from_str::<ContractSpec>(
            r#"{"contract":"SYN-X","instrument":"SYN-X","multiplier":"5"}"#
        )
        .is_err());

        // TradeRisk parsing & serde validation.
        assert_eq!(parse_initial_risk("0"), Ok(dec("0")));
        assert_eq!(parse_initial_risk("1000000000000"), Ok(MAX_INITIAL_RISK));
        assert!(matches!(
            parse_initial_risk("-1"),
            Err(DecimalParseError::OutOfBounds {
                field: "initial_risk",
                ..
            })
        ));
        assert!(matches!(
            parse_initial_risk("1000000000001"),
            Err(DecimalParseError::OutOfBounds {
                field: "initial_risk",
                ..
            })
        ));
        assert!(matches!(
            parse_initial_risk("1.00000000001"),
            Err(DecimalParseError::ScaleExceedsMax {
                scale: 11,
                max_scale: 10,
                ..
            })
        ));
        assert!(serde_json::from_str::<TradeRisk>(
            r#"{"tradeId":"DEMO-A:SYN-IDX:1","currency":"USD","initialRisk":100.5}"#
        )
        .is_err());
        assert!(serde_json::from_str::<TradeRisk>(
            r#"{"tradeId":"DEMO-A:SYN-IDX:1","currency":"USD","initialRisk":"1.00000000001"}"#
        )
        .is_err());
        let parsed_risk: TradeRisk = serde_json::from_str(
            r#"{"tradeId":"DEMO-A:SYN-IDX:1","currency":"USD","initialRisk":"25.50"}"#,
        )
        .expect("valid TradeRisk JSON");
        assert_eq!(parsed_risk.initial_risk, Some(dec("25.50")));
        let parsed_null_risk: TradeRisk = serde_json::from_str(
            r#"{"tradeId":"DEMO-A:SYN-IDX:1","currency":"USD","initialRisk":null}"#,
        )
        .expect("null initialRisk valid");
        assert_eq!(parsed_null_risk.initial_risk, None);
        let json_over_precision = r#"{
            "fillId": "F1",
            "orderId": null,
            "sequence": null,
            "timestampUtc": "2026-01-05T14:30:00Z",
            "accountId": "DEMO-A",
            "contract": "SYN-IDX",
            "side": "buy",
            "quantity": "1000000000000.00000000000000001",
            "price": "100",
            "commission": null,
            "fee": null
        }"#;
        assert!(serde_json::from_str::<Fill>(json_over_precision).is_err());

        let json_scale_11 = r#"{
            "fillId": "F1",
            "orderId": null,
            "sequence": null,
            "timestampUtc": "2026-01-05T14:30:00Z",
            "accountId": "DEMO-A",
            "contract": "SYN-IDX",
            "side": "buy",
            "quantity": "1.00000000001",
            "price": "100",
            "commission": null,
            "fee": null
        }"#;
        assert!(serde_json::from_str::<Fill>(json_scale_11).is_err());

        let json_float_number = r#"{
            "fillId": "F1",
            "orderId": null,
            "sequence": null,
            "timestampUtc": "2026-01-05T14:30:00Z",
            "accountId": "DEMO-A",
            "contract": "SYN-IDX",
            "side": "buy",
            "quantity": 1.5,
            "price": "100",
            "commission": null,
            "fee": null
        }"#;
        assert!(serde_json::from_str::<Fill>(json_float_number).is_err());

        let json_valid = r#"{
            "fillId": "F1",
            "orderId": "ORD-1",
            "sequence": 1,
            "timestampUtc": "2026-01-05T14:30:00Z",
            "accountId": "DEMO-A",
            "contract": "SYN-IDX",
            "side": "buy",
            "quantity": "0.0000000001",
            "price": "4200.25",
            "commission": "1.30",
            "fee": null
        }"#;
        let parsed_fill: Fill = serde_json::from_str(json_valid).expect("valid JSON fill");
        assert_eq!(parsed_fill.quantity, dec("0.0000000001"));
        assert_eq!(parsed_fill.fee, None);
    }

    #[test]
    fn empty_fills_produce_empty_positions_and_trades() {
        let output =
            calculate_positions_and_trades(&[], &[sample_contract()]).expect("empty fills ok");
        assert!(output.positions.is_empty());
        assert!(output.trades.is_empty());
    }

    #[test]
    fn validates_contract_specs_and_fill_fields_including_bounds_and_scale() {
        let valid_fill = sample_fill("F1", "2026-01-05T14:30:00Z", Side::Buy, "1", "100");

        // Unknown contract
        assert!(matches!(
            calculate_positions_and_trades(std::slice::from_ref(&valid_fill), &[]),
            Err(LedgerError::UnknownContract { .. })
        ));

        // Duplicate contract spec
        assert!(matches!(
            calculate_positions_and_trades(&[], &[sample_contract(), sample_contract()]),
            Err(LedgerError::DuplicateContractSpec { .. })
        ));

        // Non-positive, out-of-bounds, and over-scale multiplier; invalid currency
        let zero_mult = ContractSpec {
            contract: "SYN-IDX".to_string(),
            instrument: "SYN-IDX".to_string(),
            currency: "USD".to_string(),
            multiplier: dec("0"),
        };
        assert!(matches!(
            calculate_positions_and_trades(&[], &[zero_mult]),
            Err(LedgerError::NonPositiveMultiplier { .. })
        ));
        let tiny_mult = ContractSpec {
            contract: "SYN-IDX".to_string(),
            instrument: "SYN-IDX".to_string(),
            currency: "USD".to_string(),
            multiplier: dec("0.0000001"),
        };
        assert!(matches!(
            calculate_positions_and_trades(&[], &[tiny_mult]),
            Err(LedgerError::MultiplierOutOfBounds { .. })
        ));
        let huge_mult = ContractSpec {
            contract: "SYN-IDX".to_string(),
            instrument: "SYN-IDX".to_string(),
            currency: "USD".to_string(),
            multiplier: dec("100001"),
        };
        assert!(matches!(
            calculate_positions_and_trades(&[], &[huge_mult]),
            Err(LedgerError::MultiplierOutOfBounds { .. })
        ));
        let over_scale_mult = ContractSpec {
            contract: "SYN-IDX".to_string(),
            instrument: "SYN-IDX".to_string(),
            currency: "USD".to_string(),
            multiplier: dec("1.00000000001"),
        };
        assert!(matches!(
            calculate_positions_and_trades(&[], &[over_scale_mult]),
            Err(LedgerError::ScaleOutOfBounds {
                context: "ContractSpec",
                field: "multiplier",
                scale: 11,
                max_scale: 10,
                ..
            })
        ));
        let empty_currency = ContractSpec {
            contract: "SYN-IDX".to_string(),
            instrument: "SYN-IDX".to_string(),
            currency: "   ".to_string(),
            multiplier: dec("5"),
        };
        assert!(matches!(
            calculate_positions_and_trades(&[], &[empty_currency]),
            Err(LedgerError::EmptyField {
                context: "ContractSpec",
                field: "currency",
            })
        ));
        let lowercase_currency = ContractSpec {
            contract: "SYN-IDX".to_string(),
            instrument: "SYN-IDX".to_string(),
            currency: "usd".to_string(),
            multiplier: dec("5"),
        };
        assert!(matches!(
            calculate_positions_and_trades(&[], &[lowercase_currency]),
            Err(LedgerError::InvalidCurrency {
                context: "ContractSpec",
                ..
            })
        ));

        // TradeRisk validation: empty trade_id, invalid currency, negative, over-bound, over-scale, duplicate, currency mismatch.
        let valid_close_fills = vec![
            sample_fill("F1", "2026-01-05T14:30:00Z", Side::Buy, "1", "100"),
            sample_fill("F2", "2026-01-05T14:31:00Z", Side::Sell, "1", "102"),
        ];
        assert!(matches!(
            calculate_positions_and_trades_with_risks(
                &valid_close_fills,
                &[sample_contract()],
                &[TradeRisk {
                    trade_id: " ".to_string(),
                    currency: "USD".to_string(),
                    initial_risk: Some(dec("10")),
                }],
            ),
            Err(LedgerError::EmptyField {
                context: "TradeRisk",
                field: "trade_id",
            })
        ));
        assert!(matches!(
            calculate_positions_and_trades_with_risks(
                &valid_close_fills,
                &[sample_contract()],
                &[TradeRisk {
                    trade_id: "DEMO-A:SYN-IDX:1".to_string(),
                    currency: "usd".to_string(),
                    initial_risk: Some(dec("10")),
                }],
            ),
            Err(LedgerError::InvalidCurrency {
                context: "TradeRisk",
                ..
            })
        ));
        assert!(matches!(
            calculate_positions_and_trades_with_risks(
                &valid_close_fills,
                &[sample_contract()],
                &[TradeRisk {
                    trade_id: "DEMO-A:SYN-IDX:1".to_string(),
                    currency: "USD".to_string(),
                    initial_risk: Some(dec("-5")),
                }],
            ),
            Err(LedgerError::NegativeInitialRisk { .. })
        ));
        assert!(matches!(
            calculate_positions_and_trades_with_risks(
                &valid_close_fills,
                &[sample_contract()],
                &[TradeRisk {
                    trade_id: "DEMO-A:SYN-IDX:1".to_string(),
                    currency: "USD".to_string(),
                    initial_risk: Some(dec("1000000000001")),
                }],
            ),
            Err(LedgerError::InitialRiskOutOfBounds { .. })
        ));
        assert!(matches!(
            calculate_positions_and_trades_with_risks(
                &valid_close_fills,
                &[sample_contract()],
                &[TradeRisk {
                    trade_id: "DEMO-A:SYN-IDX:1".to_string(),
                    currency: "USD".to_string(),
                    initial_risk: Some(dec("1.00000000001")),
                }],
            ),
            Err(LedgerError::ScaleOutOfBounds {
                context: "TradeRisk",
                field: "initial_risk",
                scale: 11,
                max_scale: 10,
                ..
            })
        ));
        assert!(matches!(
            calculate_positions_and_trades_with_risks(
                &valid_close_fills,
                &[sample_contract()],
                &[
                    TradeRisk {
                        trade_id: "DEMO-A:SYN-IDX:1".to_string(),
                        currency: "USD".to_string(),
                        initial_risk: Some(dec("10")),
                    },
                    TradeRisk {
                        trade_id: "DEMO-A:SYN-IDX:1".to_string(),
                        currency: "USD".to_string(),
                        initial_risk: Some(dec("20")),
                    },
                ],
            ),
            Err(LedgerError::DuplicateTradeRisk { .. })
        ));
        assert!(matches!(
            calculate_positions_and_trades_with_risks(
                &valid_close_fills,
                &[sample_contract()],
                &[TradeRisk {
                    trade_id: "DEMO-A:SYN-IDX:1".to_string(),
                    currency: "EUR".to_string(),
                    initial_risk: Some(dec("10")),
                }],
            ),
            Err(LedgerError::RiskCurrencyMismatch {
                ref trade_currency,
                ref risk_currency,
                ..
            }) if trade_currency == "USD" && risk_currency == "EUR"
        ));

        // Non-positive, out-of-bounds, and over-scale quantity
        let mut zero_qty = valid_fill.clone();
        zero_qty.quantity = dec("0");
        assert!(matches!(
            calculate_positions_and_trades(&[zero_qty], &[sample_contract()]),
            Err(LedgerError::NonPositiveQuantity { .. })
        ));
        let mut huge_qty = valid_fill.clone();
        huge_qty.quantity = dec("1000000001");
        assert!(matches!(
            calculate_positions_and_trades(&[huge_qty], &[sample_contract()]),
            Err(LedgerError::QuantityOutOfBounds { .. })
        ));
        let mut over_scale_qty = valid_fill.clone();
        over_scale_qty.quantity = dec("1.00000000001");
        assert!(matches!(
            calculate_positions_and_trades(&[over_scale_qty], &[sample_contract()]),
            Err(LedgerError::ScaleOutOfBounds {
                context: "Fill",
                field: "quantity",
                scale: 11,
                max_scale: 10,
                ..
            })
        ));

        // Non-positive, out-of-bounds, and over-scale price
        let mut neg_price = valid_fill.clone();
        neg_price.price = dec("-10");
        assert!(matches!(
            calculate_positions_and_trades(&[neg_price], &[sample_contract()]),
            Err(LedgerError::NonPositivePrice { .. })
        ));
        let mut huge_price = valid_fill.clone();
        huge_price.price = dec("1000000001");
        assert!(matches!(
            calculate_positions_and_trades(&[huge_price], &[sample_contract()]),
            Err(LedgerError::PriceOutOfBounds { .. })
        ));
        let mut over_scale_price = valid_fill.clone();
        over_scale_price.price = dec("10.00000000001");
        assert!(matches!(
            calculate_positions_and_trades(&[over_scale_price], &[sample_contract()]),
            Err(LedgerError::ScaleOutOfBounds {
                context: "Fill",
                field: "price",
                scale: 11,
                max_scale: 10,
                ..
            })
        ));

        // Negative, out-of-bounds, and over-scale commission & fee
        let mut neg_comm = valid_fill.clone();
        neg_comm.commission = Some(dec("-0.01"));
        assert!(matches!(
            calculate_positions_and_trades(&[neg_comm], &[sample_contract()]),
            Err(LedgerError::NegativeCommission { .. })
        ));
        let mut huge_comm = valid_fill.clone();
        huge_comm.commission = Some(dec("1000000000001"));
        assert!(matches!(
            calculate_positions_and_trades(&[huge_comm], &[sample_contract()]),
            Err(LedgerError::CommissionOutOfBounds { .. })
        ));
        let mut over_scale_comm = valid_fill.clone();
        over_scale_comm.commission = Some(dec("0.00000000001"));
        assert!(matches!(
            calculate_positions_and_trades(&[over_scale_comm], &[sample_contract()]),
            Err(LedgerError::ScaleOutOfBounds {
                field: "commission",
                ..
            })
        ));

        let mut neg_fee = valid_fill.clone();
        neg_fee.fee = Some(dec("-0.01"));
        assert!(matches!(
            calculate_positions_and_trades(&[neg_fee], &[sample_contract()]),
            Err(LedgerError::NegativeFee { .. })
        ));
        let mut huge_fee = valid_fill.clone();
        huge_fee.fee = Some(dec("1000000000001"));
        assert!(matches!(
            calculate_positions_and_trades(&[huge_fee], &[sample_contract()]),
            Err(LedgerError::FeeOutOfBounds { .. })
        ));
        let mut over_scale_fee = valid_fill.clone();
        over_scale_fee.fee = Some(dec("0.00000000001"));
        assert!(matches!(
            calculate_positions_and_trades(&[over_scale_fee], &[sample_contract()]),
            Err(LedgerError::ScaleOutOfBounds { field: "fee", .. })
        ));

        // Blank fill_id
        let mut blank_id = valid_fill.clone();
        blank_id.fill_id = "   ".to_string();
        assert!(matches!(
            calculate_positions_and_trades(&[blank_id], &[sample_contract()]),
            Err(LedgerError::EmptyField {
                context: "Fill",
                field: "fill_id"
            })
        ));
    }

    #[test]
    fn rejects_duplicate_sort_keys_and_duplicate_fill_ids_in_same_group() {
        let f1 = sample_fill("F1", "2026-01-05T14:30:00Z", Side::Buy, "1", "100");
        let f1_dup_key = sample_fill("F1", "2026-01-05T14:30:00Z", Side::Sell, "1", "101");

        assert!(matches!(
            calculate_positions_and_trades(&[f1.clone(), f1_dup_key], &[sample_contract()]),
            Err(LedgerError::DuplicateSortKey { .. })
        ));

        let f1_later = sample_fill("F1", "2026-01-05T14:31:00Z", Side::Sell, "1", "101");
        assert!(matches!(
            calculate_positions_and_trades(&[f1, f1_later], &[sample_contract()]),
            Err(LedgerError::DuplicateFillId { .. })
        ));
    }

    #[test]
    fn checked_backstop_attributes_accumulated_overflow_immediately_to_f2() {
        // With the public intake bounds (qty <= 1e9, price <= 1e9, mult <= 1e5),
        // a single fill notional is at most 1e23, so crossing Decimal::MAX (~7.92e28)
        // requires 792,282 valid fills. We therefore test the checked-arithmetic
        // backstop directly via `process_group_fills` to prove that when an
        // accumulated sum crosses Decimal::MAX at F2 (with a trailing F3 present),
        // the overflow error is attributed immediately to F2—never to F3.
        let spec = ContractSpec {
            contract: "SYN-BACKSTOP".to_string(),
            instrument: "SYN-BACKSTOP".to_string(),
            currency: "USD".to_string(),
            multiplier: dec("1"),
        };
        let mut contract_map: BTreeMap<&str, &ContractSpec> = BTreeMap::new();
        contract_map.insert(spec.contract.as_str(), &spec);
        let no_risks: BTreeMap<&str, &TradeRisk> = BTreeMap::new();
        fn make_entries<'a>(fills: &[&'a Fill]) -> Vec<(GlobalFillKey, &'a Fill)> {
            let mut out: Vec<_> = fills
                .iter()
                .map(|&f| {
                    (
                        GlobalFillKey {
                            fill_sort_key: f.sort_key(),
                            account_id: f.account_id.clone(),
                            contract: f.contract.clone(),
                        },
                        f,
                    )
                })
                .collect();
            out.sort_by(|lhs, rhs| lhs.0.cmp(&rhs.0));
            out
        }

        // Case 1: entry_notional crosses Decimal::MAX at F2 (5e28 + 5e28 = 1e29 > 7.92e28),
        // followed by a harmless F3 partial close.
        let f1 = Fill {
            fill_id: "F1".to_string(),
            order_id: None,
            sequence: Some(1),
            timestamp_utc: ts("2026-01-05T14:30:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Buy,
            quantity: dec("500000000000000"),
            price: dec("100000000000000"),
            commission: None,
            fee: None,
        };
        let f2 = Fill {
            fill_id: "F2".to_string(),
            order_id: None,
            sequence: Some(2),
            timestamp_utc: ts("2026-01-05T14:31:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Buy,
            quantity: dec("500000000000000"),
            price: dec("100000000000000"),
            commission: None,
            fee: None,
        };
        let f3 = Fill {
            fill_id: "F3".to_string(),
            order_id: None,
            sequence: Some(3),
            timestamp_utc: ts("2026-01-05T14:32:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Sell,
            quantity: dec("1"),
            price: dec("100"),
            commission: None,
            fee: None,
        };
        let entries = make_entries(&[&f1, &f2, &f3]);
        assert_eq!(
            process_sorted_fills(entries, &contract_map, &no_risks).err(),
            Some(LedgerError::ArithmeticOverflow {
                account_id: "DEMO-A".to_string(),
                contract: "SYN-BACKSTOP".to_string(),
                fill_id: "F2".to_string(),
                field: "entry_notional",
            })
        );

        // Case 2: exit_notional crosses Decimal::MAX at F2 (after opening Long 2e15 @ 1),
        // followed by a trailing F3 partial close.
        let e0 = Fill {
            fill_id: "E0".to_string(),
            order_id: None,
            sequence: Some(0),
            timestamp_utc: ts("2026-01-05T14:29:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Buy,
            quantity: dec("2000000000000000"),
            price: dec("1"),
            commission: None,
            fee: None,
        };
        let e1 = Fill {
            fill_id: "F1".to_string(),
            order_id: None,
            sequence: Some(1),
            timestamp_utc: ts("2026-01-05T14:30:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Sell,
            quantity: dec("500000000000000"),
            price: dec("100000000000000"),
            commission: None,
            fee: None,
        };
        let e2 = Fill {
            fill_id: "F2".to_string(),
            order_id: None,
            sequence: Some(2),
            timestamp_utc: ts("2026-01-05T14:31:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Sell,
            quantity: dec("500000000000000"),
            price: dec("100000000000000"),
            commission: None,
            fee: None,
        };
        let e3 = Fill {
            fill_id: "F3".to_string(),
            order_id: None,
            sequence: Some(3),
            timestamp_utc: ts("2026-01-05T14:32:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Sell,
            quantity: dec("1"),
            price: dec("100"),
            commission: None,
            fee: None,
        };
        let exit_entries = make_entries(&[&e0, &e1, &e2, &e3]);
        assert_eq!(
            process_sorted_fills(exit_entries, &contract_map, &no_risks).err(),
            Some(LedgerError::ArithmeticOverflow {
                account_id: "DEMO-A".to_string(),
                contract: "SYN-BACKSTOP".to_string(),
                fill_id: "F2".to_string(),
                field: "exit_notional",
            })
        );

        // Case 3: open_quantity crosses Decimal::MAX at F2 (Decimal::MAX + 0.1),
        // followed by F3 Sell Decimal::MAX; fails immediately at F2 on "open_quantity".
        let q1 = Fill {
            fill_id: "F1".to_string(),
            order_id: None,
            sequence: Some(1),
            timestamp_utc: ts("2026-01-05T14:30:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Buy,
            quantity: Decimal::MAX,
            price: dec("0.1"),
            commission: None,
            fee: None,
        };
        let q2 = Fill {
            fill_id: "F2".to_string(),
            order_id: None,
            sequence: Some(2),
            timestamp_utc: ts("2026-01-05T14:31:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Buy,
            quantity: dec("0.1"),
            price: dec("0.1"),
            commission: None,
            fee: None,
        };
        let q3 = Fill {
            fill_id: "F3".to_string(),
            order_id: None,
            sequence: Some(3),
            timestamp_utc: ts("2026-01-05T14:32:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Sell,
            quantity: Decimal::MAX,
            price: dec("0.1"),
            commission: None,
            fee: None,
        };
        let qty_entries = make_entries(&[&q1, &q2, &q3]);
        assert_eq!(
            process_sorted_fills(qty_entries, &contract_map, &no_risks).err(),
            Some(LedgerError::ArithmeticOverflow {
                account_id: "DEMO-A".to_string(),
                contract: "SYN-BACKSTOP".to_string(),
                fill_id: "F2".to_string(),
                field: "open_quantity",
            })
        );

        // Case 4: realized_net_pnl crosses Decimal::MIN at F2:
        // M0 opens Long 1 @ Decimal::MAX (entry_notional = Decimal::MAX, fits).
        // F2 sells 1 @ 0.5 with commission 2:
        //   gross = -(Decimal::MAX - 0.5) (fits!)
        //   net   = -(Decimal::MAX - 0.5) - 2 = -(Decimal::MAX + 1.5) < Decimal::MIN -> overflows!
        // Trailing F3 is never blamed.
        let m0 = Fill {
            fill_id: "M0".to_string(),
            order_id: None,
            sequence: Some(0),
            timestamp_utc: ts("2026-01-05T14:29:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Buy,
            quantity: dec("1"),
            price: Decimal::MAX,
            commission: Some(dec("0")),
            fee: Some(dec("0")),
        };
        let m1 = Fill {
            fill_id: "F2".to_string(),
            order_id: None,
            sequence: Some(1),
            timestamp_utc: ts("2026-01-05T14:30:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Sell,
            quantity: dec("1"),
            price: dec("0.5"),
            commission: Some(dec("2")),
            fee: Some(dec("0")),
        };
        let m2 = Fill {
            fill_id: "F3".to_string(),
            order_id: None,
            sequence: Some(2),
            timestamp_utc: ts("2026-01-05T14:31:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Buy,
            quantity: dec("1"),
            price: dec("1"),
            commission: Some(dec("0")),
            fee: Some(dec("0")),
        };
        let net_entries = make_entries(&[&m0, &m1, &m2]);
        assert_eq!(
            process_sorted_fills(net_entries, &contract_map, &no_risks).err(),
            Some(LedgerError::ArithmeticOverflow {
                account_id: "DEMO-A".to_string(),
                contract: "SYN-BACKSTOP".to_string(),
                fill_id: "F2".to_string(),
                field: "realized_net_pnl",
            })
        );

        // Case 5: currency_realized_gross_pnl overflows across two valid closed trades,
        // attributed directly to the second trade's closing fill (never a trailing third trade).
        let t1_open = Fill {
            fill_id: "T1-OPEN".to_string(),
            order_id: None,
            sequence: Some(1),
            timestamp_utc: ts("2026-01-05T14:30:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Buy,
            quantity: dec("1"),
            price: dec("1"),
            commission: Some(dec("0")),
            fee: Some(dec("0")),
        };
        let t1_close = Fill {
            fill_id: "T1-CLOSE".to_string(),
            order_id: None,
            sequence: Some(2),
            timestamp_utc: ts("2026-01-05T14:31:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Sell,
            quantity: dec("1"),
            price: dec("50000000000000000000000000001"),
            commission: Some(dec("0")),
            fee: Some(dec("0")),
        };
        let t2_open = Fill {
            fill_id: "T2-OPEN".to_string(),
            order_id: None,
            sequence: Some(3),
            timestamp_utc: ts("2026-01-05T14:32:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Buy,
            quantity: dec("1"),
            price: dec("1"),
            commission: Some(dec("0")),
            fee: Some(dec("0")),
        };
        let t2_close = Fill {
            fill_id: "T2-CLOSE".to_string(),
            order_id: None,
            sequence: Some(4),
            timestamp_utc: ts("2026-01-05T14:33:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Sell,
            quantity: dec("1"),
            price: dec("50000000000000000000000000001"),
            commission: Some(dec("0")),
            fee: Some(dec("0")),
        };
        let t3_open = Fill {
            fill_id: "T3-OPEN".to_string(),
            order_id: None,
            sequence: Some(5),
            timestamp_utc: ts("2026-01-05T14:34:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Buy,
            quantity: dec("1"),
            price: dec("10"),
            commission: Some(dec("0")),
            fee: Some(dec("0")),
        };
        let t3_close = Fill {
            fill_id: "T3-CLOSE".to_string(),
            order_id: None,
            sequence: Some(6),
            timestamp_utc: ts("2026-01-05T14:35:00Z"),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Sell,
            quantity: dec("1"),
            price: dec("11"),
            commission: Some(dec("0")),
            fee: Some(dec("0")),
        };
        let summary_entries = make_entries(&[
            &t1_open, &t1_close, &t2_open, &t2_close, &t3_open, &t3_close,
        ]);
        assert_eq!(
            process_sorted_fills(summary_entries, &contract_map, &no_risks).err(),
            Some(LedgerError::ArithmeticOverflow {
                account_id: "DEMO-A".to_string(),
                contract: "SYN-BACKSTOP".to_string(),
                fill_id: "T2-CLOSE".to_string(),
                field: "account_currency_realized_gross_pnl",
            })
        );

        // Case 6: Two separate accounts in the same currency each fit within Decimal::MAX
        // individually (5e28 each), so account-level summaries succeed while the combined
        // currency summary overflows immediately at DEMO-B's closing fill.
        let b1_open = Fill {
            fill_id: "B1-OPEN".to_string(),
            order_id: None,
            sequence: Some(1),
            timestamp_utc: ts("2026-01-05T14:32:00Z"),
            account_id: "DEMO-B".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Buy,
            quantity: dec("1"),
            price: dec("1"),
            commission: Some(dec("0")),
            fee: Some(dec("0")),
        };
        let b1_close = Fill {
            fill_id: "B1-CLOSE".to_string(),
            order_id: None,
            sequence: Some(2),
            timestamp_utc: ts("2026-01-05T14:33:00Z"),
            account_id: "DEMO-B".to_string(),
            contract: "SYN-BACKSTOP".to_string(),
            side: Side::Sell,
            quantity: dec("1"),
            price: dec("50000000000000000000000000001"),
            commission: Some(dec("0")),
            fee: Some(dec("0")),
        };
        let cross_account_entries = make_entries(&[&t1_open, &t1_close, &b1_open, &b1_close]);
        assert_eq!(
            process_sorted_fills(cross_account_entries, &contract_map, &no_risks).err(),
            Some(LedgerError::ArithmeticOverflow {
                account_id: "DEMO-B".to_string(),
                contract: "SYN-BACKSTOP".to_string(),
                fill_id: "B1-CLOSE".to_string(),
                field: "currency_realized_gross_pnl",
            })
        );

        // Case 7: currency_total_r overflows across two accounts whose individual R fits
        // (~5e28 each -> sum ~1e29 > Decimal::MAX), attributed to DEMO-B's closing fill.
        let r_spec = ContractSpec {
            contract: "SYN-ROVF".to_string(),
            instrument: "SYN-ROVF".to_string(),
            currency: "USD".to_string(),
            multiplier: dec("100000"),
        };
        let r_fills = vec![
            Fill {
                fill_id: "RA-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: ts("2026-01-05T14:30:00Z"),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-ROVF".to_string(),
                side: Side::Buy,
                quantity: dec("1000000000"),
                price: dec("1"),
                commission: Some(dec("0")),
                fee: Some(dec("0")),
            },
            Fill {
                fill_id: "RA-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: ts("2026-01-05T14:31:00Z"),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-ROVF".to_string(),
                side: Side::Sell,
                quantity: dec("1000000000"),
                price: dec("500000001"),
                commission: Some(dec("0")),
                fee: Some(dec("0")),
            },
            Fill {
                fill_id: "RB-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: ts("2026-01-05T14:32:00Z"),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-ROVF".to_string(),
                side: Side::Buy,
                quantity: dec("1000000000"),
                price: dec("1"),
                commission: Some(dec("0")),
                fee: Some(dec("0")),
            },
            Fill {
                fill_id: "RB-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: ts("2026-01-05T14:33:00Z"),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-ROVF".to_string(),
                side: Side::Sell,
                quantity: dec("1000000000"),
                price: dec("500000001"),
                commission: Some(dec("0")),
                fee: Some(dec("0")),
            },
        ];
        // Each trade gross = 5e8 * 1e9 * 1e5 = 5e22. With initial_risk = 0.000001 (1e-6),
        // each trade R = 5e28 (fits!), while USD currency total_r = 1e29 > Decimal::MAX.
        let r_risks = vec![
            TradeRisk {
                trade_id: "DEMO-A:SYN-ROVF:1".to_string(),
                currency: "USD".to_string(),
                initial_risk: Some(dec("0.000001")),
            },
            TradeRisk {
                trade_id: "DEMO-B:SYN-ROVF:1".to_string(),
                currency: "USD".to_string(),
                initial_risk: Some(dec("0.000001")),
            },
        ];
        assert_eq!(
            calculate_positions_and_trades_with_risks(&r_fills, &[r_spec], &r_risks).err(),
            Some(LedgerError::ArithmeticOverflow {
                account_id: "DEMO-B".to_string(),
                contract: "SYN-ROVF".to_string(),
                fill_id: "RB-2".to_string(),
                field: "currency_total_r",
            })
        );
    }

    #[test]
    fn consecutive_reversals_and_multiple_round_trips_reset_state_cleanly() {
        let fills = vec![
            Fill {
                fee: None,
                ..sample_fill("F1", "2026-01-05T14:30:00Z", Side::Buy, "2", "100")
            },
            sample_fill("F2", "2026-01-05T14:35:00Z", Side::Sell, "5", "110"),
            sample_fill("F3", "2026-01-05T14:40:00Z", Side::Buy, "4", "104"),
            sample_fill("F4", "2026-01-05T14:45:00Z", Side::Sell, "1", "108"),
            sample_fill("F5", "2026-01-05T14:50:00Z", Side::Sell, "2", "112"),
        ];

        let output =
            calculate_positions_and_trades(&fills, &[sample_contract()]).expect("valid sequence");

        assert_eq!(output.positions.len(), 1);
        assert_eq!(output.positions[0].trade_id, "DEMO-A:SYN-IDX:4");
        assert_eq!(output.positions[0].side, PositionSide::Short);
        assert_eq!(output.positions[0].quantity, dec("2"));
        assert_eq!(output.positions[0].average_entry_price, dec("112"));
        assert!(!output.positions[0].has_missing_fee);

        assert_eq!(output.trades.len(), 4);
        assert_eq!(output.trades[0].trade_id, "DEMO-A:SYN-IDX:1");
        assert_eq!(output.trades[0].status, TradeStatus::Closed);
        assert!(output.trades[0].has_missing_fee);

        assert_eq!(output.trades[1].trade_id, "DEMO-A:SYN-IDX:2");
        assert_eq!(output.trades[1].side, PositionSide::Short);
        assert_eq!(output.trades[1].status, TradeStatus::Closed);
        assert!(!output.trades[1].has_missing_fee);

        assert_eq!(output.trades[2].trade_id, "DEMO-A:SYN-IDX:3");
        assert_eq!(output.trades[2].side, PositionSide::Long);
        assert_eq!(output.trades[2].status, TradeStatus::Closed);
        assert!(!output.trades[2].has_missing_fee);

        assert_eq!(output.trades[3].trade_id, "DEMO-A:SYN-IDX:4");
        assert_eq!(output.trades[3].side, PositionSide::Short);
        assert_eq!(output.trades[3].status, TradeStatus::Open);
        assert!(!output.trades[3].has_missing_fee);
    }

    #[test]
    fn json_serialization_uses_decimal_strings_and_preserves_unknown_and_not_calculable_states() {
        let fills = vec![
            Fill {
                fee: None,
                ..sample_fill("F1", "2026-01-05T14:30:00Z", Side::Buy, "2.5", "4200.25")
            },
            sample_fill("F2", "2026-01-05T14:35:00Z", Side::Sell, "1", "4202.25"),
        ];

        let output =
            calculate_positions_and_trades(&fills, &[sample_contract()]).expect("valid sequence");
        let json = serde_json::to_value(&output).expect("serialize output");

        assert_eq!(json["positions"][0]["currency"], "USD");
        assert_eq!(json["positions"][0]["quantity"], "1.5");
        assert_eq!(json["positions"][0]["averageEntryPrice"], "4200.25");
        assert_eq!(json["positions"][0]["notionalValue"], "31501.875");
        assert_eq!(json["positions"][0]["hasMissingFee"], true);
        assert_eq!(json["positions"][0]["hasMissingCost"], true);
        assert_eq!(json["positions"][0]["openCost"]["state"], "unknown");
        assert!(json["trades"][0]["legs"][0]["fee"].is_null());
        assert_eq!(json["trades"][0]["realizedGrossPnl"], "10");
        assert_eq!(json["trades"][0]["realizedCost"]["state"], "unknown");
        assert_eq!(json["trades"][0]["realizedNetPnl"]["state"], "unknown");
        assert_eq!(json["trades"][0]["rMultiple"]["state"], "notCalculable");
        assert_eq!(json["currencySummaries"][0]["currency"], "USD");
        assert_eq!(json["currencySummaries"][0]["realizedGrossPnl"], "10");
        assert_eq!(
            json["currencySummaries"][0]["realizedCost"]["state"],
            "unknown"
        );
        assert_eq!(
            json["currencySummaries"][0]["realizedNetPnl"]["state"],
            "unknown"
        );
        assert_eq!(
            json["currencySummaries"][0]["totalR"]["state"],
            "notCalculable"
        );

        let decoded: CalculationOutput =
            serde_json::from_value(json).expect("deserialize round-trip");
        assert_eq!(decoded, output);
    }

    #[test]
    fn trade_id_encoding_is_collision_free_for_ambiguous_separators() {
        let pairs = [
            ("A:B", "C"),
            ("A", "B:C"),
            ("A%3AB", "C"),
            ("A", "B%3AC"),
            (":", "::"),
            ("::", ":"),
            ("%", "%25"),
            ("%25", "%"),
        ];

        let mut ids = BTreeSet::new();
        for (account, contract) in pairs {
            let key = PositionKey::new(account, contract);
            let id = format_trade_id(&key, 1);
            assert!(
                ids.insert(id.clone()),
                "trade_id collision detected for ({account}, {contract}) -> {id}"
            );
        }
        assert_eq!(ids.len(), pairs.len());
    }

    #[test]
    fn deeply_nested_partial_close_and_readd_with_prime_denominators_stays_bounded() {
        let mut fills = Vec::new();
        fills.push(sample_fill(
            "F000",
            "2026-01-05T14:00:00Z",
            Side::Buy,
            "0.005",
            "100",
        ));

        let mut seq = 1_u64;
        for step in 1..=45_u64 {
            let close_qty = if step % 2 == 0 { "0.002" } else { "0.003" };
            let add_qty = if step % 2 == 0 { "0.002" } else { "0.003" };
            let minute = step / 30;
            let second = (step % 30) * 2;
            fills.push(Fill {
                sequence: Some(seq),
                ..sample_fill(
                    &format!("F{seq:03}"),
                    &format!("2026-01-05T14:{minute:02}:{second:02}Z"),
                    Side::Sell,
                    close_qty,
                    &(100 + step).to_string(),
                )
            });
            seq += 1;
            fills.push(Fill {
                sequence: Some(seq),
                ..sample_fill(
                    &format!("F{seq:03}"),
                    &format!("2026-01-05T14:{minute:02}:{:02}Z", second + 1),
                    Side::Buy,
                    add_qty,
                    &(100 + step).to_string(),
                )
            });
            seq += 1;
        }

        let output =
            calculate_positions_and_trades(&fills, &[sample_contract()]).expect("deep chain ok");
        assert_eq!(output.positions.len(), 1);
        let pos = &output.positions[0];
        assert_eq!(pos.quantity, dec("0.005"));
        assert!(pos.average_entry_price > dec("100"));
        assert!(pos.average_entry_price < dec("145"));
    }

    #[test]
    fn property_exact_rational_net_quantity_conservation_or_explicit_error() {
        let contracts = [
            ContractSpec {
                contract: "SYN-IDX".to_string(),
                instrument: "SYN-IDX".to_string(),
                currency: "USD".to_string(),
                multiplier: dec("5"),
            },
            ContractSpec {
                contract: "SYN-FRAC".to_string(),
                instrument: "SYN-FRAC".to_string(),
                currency: "EUR".to_string(),
                multiplier: dec("1"),
            },
        ];
        let accounts = ["DEMO-A", "DEMO-B"];
        let qty_pool = [
            "1",
            "2",
            "5",
            "0.1",
            "0.2",
            "0.001",
            "0.002",
            "0.375",
            "12.5",
            "0.0000000001",
            "1000000000",
            "1.00000000001",
            "1000000001",
            "79228162514264337593543950335",
        ];
        let price_pool = [
            "0.1",
            "10",
            "100.25",
            "4200.5",
            "0.0000000001",
            "1000000000",
        ];

        let mut prng: u64 = 0x5EED_0005_2026_0105;
        let mut next_u64 = || -> u64 {
            prng = prng.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = prng;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        };

        let mut ok_count = 0usize;
        let mut err_count = 0usize;

        for case in 0..500usize {
            let fill_count = (next_u64() as usize % 20) + 1;
            let include_invalid = case % 5 == 0;
            let qty_bound = if include_invalid {
                qty_pool.len()
            } else {
                qty_pool.len() - 3
            };
            let mut fills = Vec::with_capacity(fill_count);

            for i in 0..fill_count {
                let account = accounts[(next_u64() as usize) % accounts.len()];
                let contract = contracts[(next_u64() as usize) % contracts.len()]
                    .contract
                    .as_str();
                let side = if (next_u64() & 1) == 0 {
                    Side::Buy
                } else {
                    Side::Sell
                };
                let qty = qty_pool[(next_u64() as usize) % qty_bound];
                let price = price_pool[(next_u64() as usize) % price_pool.len()];
                fills.push(Fill {
                    fill_id: format!("PROP-{case}-{i}"),
                    order_id: None,
                    sequence: Some(i as u64),
                    timestamp_utc: UtcTimestamp::from_unix_secs(1_767_623_400 + (i as i64))
                        .expect("valid timestamp"),
                    account_id: account.to_string(),
                    contract: contract.to_string(),
                    side,
                    quantity: dec(qty),
                    price: dec(price),
                    commission: Some(dec("0.10")),
                    fee: if (next_u64() & 3) == 0 {
                        None
                    } else {
                        Some(dec("0.05"))
                    },
                });
            }

            match calculate_positions_and_trades(&fills, &contracts) {
                Err(_) => {
                    err_count += 1;
                }
                Ok(output) => {
                    ok_count += 1;
                    let mut buys: BTreeMap<PositionKey, ExactRational> = BTreeMap::new();
                    let mut sells: BTreeMap<PositionKey, ExactRational> = BTreeMap::new();
                    let mut keys = BTreeSet::new();

                    for fill in &fills {
                        let key = fill.position_key();
                        keys.insert(key.clone());
                        let q = ExactRational::from_non_negative_decimal(fill.quantity)
                            .expect("positive fill qty");
                        let bucket = match fill.side {
                            Side::Buy => buys.entry(key).or_insert_with(ExactRational::zero),
                            Side::Sell => sells.entry(key).or_insert_with(ExactRational::zero),
                        };
                        *bucket = bucket.checked_add(&q).expect("rational sum");
                    }

                    for key in keys {
                        let buy_sum = buys.get(&key).cloned().unwrap_or_else(ExactRational::zero);
                        let sell_sum = sells.get(&key).cloned().unwrap_or_else(ExactRational::zero);
                        let pos = output.position(&key.account_id, &key.contract);

                        match buy_sum.cmp(&sell_sum) {
                            std::cmp::Ordering::Equal => {
                                assert!(
                                    pos.is_none(),
                                    "case {case}: flat net buys==sells must leave no open position"
                                );
                            }
                            std::cmp::Ordering::Greater => {
                                let expected = buy_sum
                                    .checked_sub(&sell_sum)
                                    .expect("buy > sell")
                                    .to_exact_decimal()
                                    .expect("exact net long qty");
                                let pos = pos.expect("case must have open long position");
                                assert_eq!(pos.side, PositionSide::Long);
                                assert_eq!(pos.quantity, expected);
                            }
                            std::cmp::Ordering::Less => {
                                let expected = sell_sum
                                    .checked_sub(&buy_sum)
                                    .expect("sell > buy")
                                    .to_exact_decimal()
                                    .expect("exact net short qty");
                                let pos = pos.expect("case must have open short position");
                                assert_eq!(pos.side, PositionSide::Short);
                                assert_eq!(pos.quantity, expected);
                            }
                        }
                    }
                }
            }
        }

        assert!(
            ok_count > 350,
            "property test must cover many valid runs (got {ok_count})"
        );
        assert!(
            err_count > 20,
            "property test must also exercise bounds/scale rejections (got {err_count})"
        );
    }
}
