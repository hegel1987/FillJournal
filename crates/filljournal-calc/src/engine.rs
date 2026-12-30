use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;

use crate::rational::ExactRational;
use crate::timestamp::UtcTimestamp;
use crate::types::{
    CalculationOutput, ContractSpec, Fill, FillSortKey, LedgerError, LegRole, Position,
    PositionKey, PositionSide, Trade, TradeLeg, TradeStatus, MAX_CONTRACT_MULTIPLIER,
    MAX_FILL_COST, MAX_FILL_PRICE, MAX_FILL_QUANTITY, MAX_INPUT_SCALE, MIN_CONTRACT_MULTIPLIER,
};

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
    has_missing_fee: bool,
    legs: Vec<TradeLeg>,
}

struct GroupOutput {
    position: Option<Position>,
    trades: Vec<(FillSortKey, Trade)>,
}

/// Reconstructs open [`Position`]s and [`Trade`]s from execution [`Fill`]s
/// using the weighted average price method.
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
/// - Single-fill worst-case notional is `1e9 * 1e9 * 1e5 = 1e23`, so up to
///   `792_281` consecutive maximum-notional fills fit before `Decimal::MAX`
///   (`~7.9228e28`). Checked arithmetic remains active on every fill and checks
///   cumulative entry/exit/position notionals immediately at the fill that
///   increases them, attributing any overflow to that exact fill and field.
/// - Single fills that cross through flat (long to short or short to long) are
///   split into a [`LegRole::ReversalClose`] leg on the closing trade and a
///   [`LegRole::ReversalOpen`] leg on the newly opened trade.
/// - Missing fees (`fee: None`) are preserved as `None` on trade legs and
///   surfaced via `has_missing_fee`, never coerced to zero.
pub fn calculate_positions_and_trades(
    fills: &[Fill],
    contracts: &[ContractSpec],
) -> Result<CalculationOutput, LedgerError> {
    let contract_map = build_contract_map(contracts)?;

    let mut grouped_fills: BTreeMap<PositionKey, Vec<(FillSortKey, &Fill)>> = BTreeMap::new();
    for fill in fills {
        validate_fill(fill, &contract_map)?;
        grouped_fills
            .entry(fill.position_key())
            .or_default()
            .push((fill.sort_key(), fill));
    }

    let mut positions = Vec::new();
    let mut sequenced_trades: Vec<(FillSortKey, Trade)> = Vec::new();

    for (key, mut entries) in grouped_fills {
        entries.sort_by(|lhs, rhs| lhs.0.cmp(&rhs.0));
        validate_unique_group_keys(&key, &entries)?;

        let spec = contract_map
            .get(key.contract.as_str())
            .expect("fill contract validated against contract_map");

        let group_output = process_group_fills(&key, spec, entries)?;
        if let Some(position) = group_output.position {
            positions.push(position);
        }
        sequenced_trades.extend(group_output.trades);
    }

    sequenced_trades.sort_by(|(lhs_key, lhs_trade), (rhs_key, rhs_trade)| {
        lhs_trade
            .opened_at
            .cmp(&rhs_trade.opened_at)
            .then_with(|| lhs_trade.account_id.cmp(&rhs_trade.account_id))
            .then_with(|| lhs_trade.contract.cmp(&rhs_trade.contract))
            .then_with(|| lhs_key.cmp(rhs_key))
    });

    let trades = sequenced_trades
        .into_iter()
        .map(|(_, trade)| trade)
        .collect();

    Ok(CalculationOutput { positions, trades })
}

/// Core per-group position and trade state machine.
///
/// Kept separate from intake bounds validation so the checked-arithmetic
/// overflow backstop and exact fill attribution can be tested directly on
/// sequences that cross `Decimal::MAX` in two fills.
fn process_group_fills(
    key: &PositionKey,
    spec: &ContractSpec,
    sorted_entries: Vec<(FillSortKey, &Fill)>,
) -> Result<GroupOutput, LedgerError> {
    let multiplier = spec.multiplier.normalize();
    let multiplier_rational =
        ExactRational::from_non_negative_decimal(multiplier).ok_or_else(|| {
            LedgerError::NonPositiveMultiplier {
                contract: spec.contract.clone(),
                multiplier,
            }
        })?;

    let mut sequenced_trades: Vec<(FillSortKey, Trade)> = Vec::new();
    let mut group_trade_seq: u64 = 0;
    let mut active: Option<ActiveTrade> = None;

    for (sort_key, fill) in sorted_entries {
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
        let missing_fee = fee.is_none();

        match active.take() {
            None => {
                group_trade_seq = group_trade_seq
                    .checked_add(1)
                    .ok_or_else(|| overflow("trade_sequence"))?;
                let cost_points = qty_rational
                    .checked_mul(&price_rational)
                    .ok_or_else(|| overflow("notional_value"))?;
                let notional_value = cost_points
                    .checked_mul(&multiplier_rational)
                    .and_then(|val| val.to_rounded_decimal())
                    .ok_or_else(|| overflow("notional_value"))?;
                let side = fill.side.opens_position_side();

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
                };

                active = Some(ActiveTrade {
                    trade_id: format_trade_id(key, group_trade_seq),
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
                    has_missing_fee: missing_fee,
                    legs: vec![leg],
                });
            }
            Some(mut state) if state.side.increases_with(fill.side) => {
                let add_cost_points = qty_rational
                    .checked_mul(&price_rational)
                    .ok_or_else(|| overflow("notional_value"))?;
                let notional_value = add_cost_points
                    .checked_mul(&multiplier_rational)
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
                    .checked_mul(&multiplier_rational)
                    .and_then(|val| val.to_rounded_decimal())
                    .ok_or_else(|| overflow("entry_notional"))?;
                new_entry_cost_points
                    .checked_div(&new_entry_qty_rational)
                    .and_then(|val| val.to_rounded_decimal())
                    .ok_or_else(|| overflow("average_entry_price"))?;
                new_open_avg_rational
                    .checked_mul(&new_open_qty_rational)
                    .and_then(|pts| pts.checked_mul(&multiplier_rational))
                    .and_then(|val| val.to_rounded_decimal())
                    .ok_or_else(|| overflow("position_notional"))?;

                state.open_quantity = new_open_qty_rational.clone();
                state.open_avg_rational = new_open_avg_rational;
                state.open_avg_entry_price = new_open_avg;
                state.entry_quantity = new_entry_qty_rational;
                state.entry_cost_points = new_entry_cost_points;
                if new_open_qty_rational > state.max_quantity {
                    state.max_quantity = new_open_qty_rational;
                }
                state.last_fill_at = fill.timestamp_utc;
                state.has_missing_fee |= missing_fee;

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
                });

                active = Some(state);
            }
            Some(mut state) => {
                let matched_entry = state.open_avg_entry_price;

                if qty_rational < state.open_quantity {
                    let exit_points = qty_rational
                        .checked_mul(&price_rational)
                        .ok_or_else(|| overflow("notional_value"))?;
                    let notional_value = exit_points
                        .checked_mul(&multiplier_rational)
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
                        .checked_mul(&multiplier_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("exit_notional"))?;
                    new_exit_proceeds
                        .checked_div(&new_exit_qty_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("average_exit_price"))?;

                    state.open_quantity = new_open_qty_rational;
                    state.exit_quantity = new_exit_qty_rational;
                    state.exit_proceeds_points = new_exit_proceeds;
                    state.last_fill_at = fill.timestamp_utc;
                    state.has_missing_fee |= missing_fee;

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
                    });

                    active = Some(state);
                } else if qty_rational == state.open_quantity {
                    let exit_points = qty_rational
                        .checked_mul(&price_rational)
                        .ok_or_else(|| overflow("notional_value"))?;
                    let notional_value = exit_points
                        .checked_mul(&multiplier_rational)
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
                        .checked_mul(&multiplier_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("exit_notional"))?;
                    new_exit_proceeds
                        .checked_div(&new_exit_qty_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("average_exit_price"))?;

                    state.open_quantity = ExactRational::zero();
                    state.exit_quantity = new_exit_qty_rational;
                    state.exit_proceeds_points = new_exit_proceeds;
                    state.last_fill_at = fill.timestamp_utc;
                    state.has_missing_fee |= missing_fee;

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
                    });

                    let (opening_key, closed_trade) = finalize_trade(
                        state,
                        key,
                        spec,
                        multiplier,
                        &multiplier_rational,
                        TradeStatus::Closed,
                        Some(fill.timestamp_utc),
                    )?;
                    sequenced_trades.push((opening_key, closed_trade));
                    active = None;
                } else {
                    // Single-fill position reversal: close existing open quantity,
                    // then open an opposite-side position with the excess quantity.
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

                    let close_points = close_qty_rational
                        .checked_mul(&price_rational)
                        .ok_or_else(|| overflow("notional_value"))?;
                    let close_notional = close_points
                        .checked_mul(&multiplier_rational)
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
                        .checked_mul(&multiplier_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("exit_notional"))?;
                    new_exit_proceeds
                        .checked_div(&new_exit_qty_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("average_exit_price"))?;

                    state.open_quantity = ExactRational::zero();
                    state.exit_quantity = new_exit_qty_rational;
                    state.exit_proceeds_points = new_exit_proceeds;
                    state.last_fill_at = fill.timestamp_utc;
                    state.has_missing_fee |= missing_fee;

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
                    });

                    let new_side = state.side.opposite();
                    let (opening_key, closed_trade) = finalize_trade(
                        state,
                        key,
                        spec,
                        multiplier,
                        &multiplier_rational,
                        TradeStatus::Closed,
                        Some(fill.timestamp_utc),
                    )?;
                    sequenced_trades.push((opening_key, closed_trade));

                    group_trade_seq = group_trade_seq
                        .checked_add(1)
                        .ok_or_else(|| overflow("trade_sequence"))?;
                    let open_points = open_qty_rational
                        .checked_mul(&price_rational)
                        .ok_or_else(|| overflow("notional_value"))?;
                    let open_notional = open_points
                        .checked_mul(&multiplier_rational)
                        .and_then(|val| val.to_rounded_decimal())
                        .ok_or_else(|| overflow("notional_value"))?;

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
                    };

                    active = Some(ActiveTrade {
                        trade_id: format_trade_id(key, group_trade_seq),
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
                        has_missing_fee: missing_fee,
                        legs: vec![open_leg],
                    });
                }
            }
        }
    }

    let open_position = if let Some(state) = active {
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
            .and_then(|pts| pts.checked_mul(&multiplier_rational))
            .and_then(|val| val.to_rounded_decimal())
            .ok_or_else(|| pos_overflow("position_notional"))?;

        let position = Position {
            account_id: key.account_id.clone(),
            contract: key.contract.clone(),
            instrument: spec.instrument.clone(),
            contract_multiplier: multiplier,
            trade_id: state.trade_id.clone(),
            side: state.side,
            quantity: position_quantity,
            average_entry_price: state.open_avg_entry_price,
            notional_value,
            opened_at: state.opened_at,
            last_fill_at: state.last_fill_at,
            has_missing_fee: state.has_missing_fee,
        };

        let (opening_key, open_trade) = finalize_trade(
            state,
            key,
            spec,
            multiplier,
            &multiplier_rational,
            TradeStatus::Open,
            None,
        )?;
        sequenced_trades.push((opening_key, open_trade));
        Some(position)
    } else {
        None
    };

    Ok(GroupOutput {
        position: open_position,
        trades: sequenced_trades,
    })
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

fn finalize_trade(
    state: ActiveTrade,
    key: &PositionKey,
    spec: &ContractSpec,
    multiplier: Decimal,
    multiplier_rational: &ExactRational,
    status: TradeStatus,
    closed_at: Option<UtcTimestamp>,
) -> Result<(FillSortKey, Trade), LedgerError> {
    let last_fill_id = state
        .legs
        .last()
        .map(|leg| leg.fill_id.clone())
        .unwrap_or_default();
    let overflow = |field: &'static str| LedgerError::ArithmeticOverflow {
        account_id: key.account_id.clone(),
        contract: key.contract.clone(),
        fill_id: last_fill_id.clone(),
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
                .ok_or_else(|| overflow("average_exit_price"))?,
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
        .ok_or_else(|| overflow("exit_notional"))?;

    let open_average_entry_price = match status {
        TradeStatus::Open => Some(state.open_avg_entry_price),
        TradeStatus::Closed => None,
    };

    let trade = Trade {
        trade_id: state.trade_id,
        account_id: key.account_id.clone(),
        contract: key.contract.clone(),
        instrument: spec.instrument.clone(),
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
        has_missing_fee: state.has_missing_fee,
        legs: state.legs,
    };

    Ok((state.opening_sort_key, trade))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{
        parse_contract_multiplier, parse_exact_input_decimal, parse_fill_cost, parse_fill_price,
        parse_fill_quantity, DecimalParseError, Side,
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
            r#"{"contract":"SYN-X","instrument":"SYN-X","multiplier":"1.00000000001"}"#
        )
        .is_err());
        assert!(serde_json::from_str::<ContractSpec>(
            r#"{"contract":"SYN-X","instrument":"SYN-X","multiplier":"100001"}"#
        )
        .is_err());
        assert!(serde_json::from_str::<ContractSpec>(
            r#"{"contract":"SYN-X","instrument":"SYN-X","multiplier":5.0}"#
        )
        .is_err());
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

        // Non-positive, out-of-bounds, and over-scale multiplier
        let zero_mult = ContractSpec {
            contract: "SYN-IDX".to_string(),
            instrument: "SYN-IDX".to_string(),
            multiplier: dec("0"),
        };
        assert!(matches!(
            calculate_positions_and_trades(&[], &[zero_mult]),
            Err(LedgerError::NonPositiveMultiplier { .. })
        ));
        let tiny_mult = ContractSpec {
            contract: "SYN-IDX".to_string(),
            instrument: "SYN-IDX".to_string(),
            multiplier: dec("0.0000001"),
        };
        assert!(matches!(
            calculate_positions_and_trades(&[], &[tiny_mult]),
            Err(LedgerError::MultiplierOutOfBounds { .. })
        ));
        let huge_mult = ContractSpec {
            contract: "SYN-IDX".to_string(),
            instrument: "SYN-IDX".to_string(),
            multiplier: dec("100001"),
        };
        assert!(matches!(
            calculate_positions_and_trades(&[], &[huge_mult]),
            Err(LedgerError::MultiplierOutOfBounds { .. })
        ));
        let over_scale_mult = ContractSpec {
            contract: "SYN-IDX".to_string(),
            instrument: "SYN-IDX".to_string(),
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
            multiplier: dec("1"),
        };
        let key = PositionKey::new("DEMO-A", "SYN-BACKSTOP");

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
        let entries = vec![
            (f1.sort_key(), &f1),
            (f2.sort_key(), &f2),
            (f3.sort_key(), &f3),
        ];
        assert_eq!(
            process_group_fills(&key, &spec, entries).err(),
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
        let exit_entries = vec![
            (e0.sort_key(), &e0),
            (e1.sort_key(), &e1),
            (e2.sort_key(), &e2),
            (e3.sort_key(), &e3),
        ];
        assert_eq!(
            process_group_fills(&key, &spec, exit_entries).err(),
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
        let qty_entries = vec![
            (q1.sort_key(), &q1),
            (q2.sort_key(), &q2),
            (q3.sort_key(), &q3),
        ];
        assert_eq!(
            process_group_fills(&key, &spec, qty_entries).err(),
            Some(LedgerError::ArithmeticOverflow {
                account_id: "DEMO-A".to_string(),
                contract: "SYN-BACKSTOP".to_string(),
                fill_id: "F2".to_string(),
                field: "open_quantity",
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
    fn json_serialization_uses_decimal_strings_and_preserves_null_missing_fee() {
        let fill = Fill {
            fee: None,
            ..sample_fill("F1", "2026-01-05T14:30:00Z", Side::Buy, "2.5", "4200.25")
        };

        let output =
            calculate_positions_and_trades(&[fill], &[sample_contract()]).expect("valid sequence");
        let json = serde_json::to_value(&output).expect("serialize output");

        assert_eq!(json["positions"][0]["quantity"], "2.5");
        assert_eq!(json["positions"][0]["averageEntryPrice"], "4200.25");
        assert_eq!(json["positions"][0]["notionalValue"], "52503.125");
        assert_eq!(json["positions"][0]["hasMissingFee"], true);
        assert!(json["trades"][0]["legs"][0]["fee"].is_null());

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
                multiplier: dec("5"),
            },
            ContractSpec {
                contract: "SYN-FRAC".to_string(),
                instrument: "SYN-FRAC".to_string(),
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
