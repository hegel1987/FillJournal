//! Pure trade report aggregation engine for FillJournal.
//!
//! Computes exact base-10 performance metrics, groupings (by instrument, tag,
//! account, and UTC day), realized result curves, and normalized SVG chart
//! geometry strictly in Rust using arbitrary-precision rational intermediates.
//!
//! Design invariants:
//! - Simulation accounts (`sim`, `demo`, `paper`) are separated from live /
//!   non-simulation accounts (`live`, `other`) by default
//!   ([`ReportOptions::separate_simulation_accounts`] = `true`).
//! - Currencies are never summed together without FX conversion; every
//!   summary, curve, and grouped breakdown belongs to a single currency.
//! - Missing execution costs (`MonetaryAmount::Unknown`) are never coerced to
//!   zero; they propagate to realized costs, realized net P&L, win rate,
//!   R-multiple totals/averages, and cumulative net result curves while being
//!   counted explicitly in missing-cost counters.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::engine::validate_currency;
use crate::rational::{ExactRational, SignedRational};
use crate::timestamp::UtcTimestamp;
use crate::types::{LedgerError, LegRole, MonetaryAmount, RMultiple, Trade, TradeStatus};

const PERMILLE_SCALE: u64 = 1_000;

/// Account classification used by the pure report engine to separate
/// simulation accounts from live/non-simulation accounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportAccountKind {
    Live,
    Sim,
    Demo,
    Paper,
    Other,
}

impl ReportAccountKind {
    /// Returns `true` for simulation/practice account types (`sim`, `demo`, `paper`).
    pub const fn is_simulation(self) -> bool {
        matches!(self, Self::Sim | Self::Demo | Self::Paper)
    }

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

impl fmt::Display for ReportAccountKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Top-level account-separation segment within a [`TradeReport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReportAccountScope {
    /// Non-simulation accounts (`live`, `other`).
    Live,
    /// Simulation accounts (`sim`, `demo`, `paper`).
    Simulation,
    /// Explicitly combined live and simulation accounts (`separate_simulation_accounts = false`).
    Combined,
}

/// Closed-trade net win rate expressed as an exact base-10 percentage in `[0, 100]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "camelCase")]
pub enum WinRate {
    /// Exact percentage `winning_closed_trades * 100 / closed_trades` rounded with
    /// round-half-even to the nearest representable `Decimal`.
    Calculated(Decimal),
    /// No closed trades exist in the scope/group.
    NotCalculable,
    /// At least one closed trade has unknown realized net P&L due to missing costs.
    Unknown,
}

impl WinRate {
    pub const fn calculated(value: Decimal) -> Self {
        Self::Calculated(value)
    }

    pub const fn is_calculated(self) -> bool {
        matches!(self, Self::Calculated(_))
    }

    pub const fn is_not_calculable(self) -> bool {
        matches!(self, Self::NotCalculable)
    }

    pub const fn is_unknown(self) -> bool {
        matches!(self, Self::Unknown)
    }

    pub const fn value(self) -> Option<Decimal> {
        match self {
            Self::Calculated(value) => Some(value),
            Self::NotCalculable | Self::Unknown => None,
        }
    }
}

impl fmt::Display for WinRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Calculated(value) => write!(f, "{value}%"),
            Self::NotCalculable => f.write_str("not calculable"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}

/// Lightweight tag metadata attached to a [`ReportTradeInput`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportTag {
    pub tag_id: i64,
    pub name: String,
}

/// Minimal leg fields required to derive per-exit-execution realized events
/// (including exact proportional entry commission/fee allocation across
/// multi-day partial closes, scale-ins, and reversals).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportLegInput {
    pub leg_index: u64,
    pub fill_id: String,
    pub sequence: Option<u64>,
    pub timestamp_utc: UtcTimestamp,
    pub role: LegRole,
    pub quantity: Decimal,
    pub allocated_commission: MonetaryAmount,
    pub allocated_fee: MonetaryAmount,
    pub realized_gross_pnl: Option<Decimal>,
    pub realized_cost: Option<MonetaryAmount>,
    pub realized_net_pnl: Option<MonetaryAmount>,
}

/// A single exit execution slice belonging to a [`ReportTradeInput`] that
/// realized P&L and execution costs at a specific UTC timestamp.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportRealizedEvent {
    pub fill_id: String,
    pub sequence: Option<u64>,
    pub leg_index: u64,
    pub timestamp_utc: UtcTimestamp,
    pub realized_gross_pnl: Decimal,
    pub realized_commission: MonetaryAmount,
    pub realized_fee: MonetaryAmount,
    pub realized_cost: MonetaryAmount,
    pub realized_net_pnl: MonetaryAmount,
    pub has_missing_fee: bool,
    pub has_missing_cost: bool,
}

/// Single filtered trade input fed into [`calculate_trade_report`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportTradeInput {
    pub trade_id: String,
    pub account_id: String,
    pub account_display_name: String,
    pub account_kind: ReportAccountKind,
    pub contract: String,
    pub instrument: String,
    pub currency: String,
    pub status: TradeStatus,
    pub opened_at: UtcTimestamp,
    pub closed_at: Option<UtcTimestamp>,
    pub last_exit_at: Option<UtcTimestamp>,
    pub exit_quantity: Decimal,
    pub realized_gross_pnl: Decimal,
    pub realized_commission: MonetaryAmount,
    pub realized_fee: MonetaryAmount,
    pub realized_cost: MonetaryAmount,
    pub realized_net_pnl: MonetaryAmount,
    pub open_commission: MonetaryAmount,
    pub open_fee: MonetaryAmount,
    pub open_cost: MonetaryAmount,
    pub r_multiple: RMultiple,
    pub has_missing_fee: bool,
    pub has_missing_cost: bool,
    pub tags: Vec<ReportTag>,
    /// Per-exit-execution realized slices in chronological leg order.
    ///
    /// Populated automatically by [`Self::from_trade`] and by storage queries
    /// so multi-day partial exits attribute realized P&L, costs, and curve
    /// points to each exit execution's exact UTC timestamp/day without
    /// rewriting historical days. When omitted by direct callers, a single
    /// fallback event is synthesized if the trade has realized results.
    #[serde(default)]
    pub realized_events: Vec<ReportRealizedEvent>,
}

impl ReportTradeInput {
    /// Builds a [`ReportTradeInput`] directly from a calculated [`Trade`].
    pub fn from_trade(
        trade: &Trade,
        account_display_name: impl Into<String>,
        account_kind: ReportAccountKind,
        tags: Vec<ReportTag>,
    ) -> Self {
        let last_exit_at = trade
            .legs
            .iter()
            .rev()
            .find(|leg| leg.role.is_exit())
            .map(|leg| leg.timestamp_utc);
        let leg_inputs: Vec<ReportLegInput> = trade
            .legs
            .iter()
            .enumerate()
            .map(|(idx, leg)| ReportLegInput {
                leg_index: u64::try_from(idx).unwrap_or(u64::MAX),
                fill_id: leg.fill_id.clone(),
                sequence: leg.sequence,
                timestamp_utc: leg.timestamp_utc,
                role: leg.role,
                quantity: leg.quantity,
                allocated_commission: leg.allocated_commission,
                allocated_fee: leg.allocated_fee,
                realized_gross_pnl: leg.realized_gross_pnl,
                realized_cost: leg.realized_cost,
                realized_net_pnl: leg.realized_net_pnl,
            })
            .collect();
        let realized_events = extract_realized_events_from_legs(
            &trade.account_id,
            &trade.contract,
            &trade.trade_id,
            &leg_inputs,
            trade.realized_gross_pnl,
            trade.realized_commission,
            trade.realized_fee,
            trade.realized_cost,
            trade.realized_net_pnl,
        )
        .unwrap_or_default();
        Self {
            trade_id: trade.trade_id.clone(),
            account_id: trade.account_id.clone(),
            account_display_name: account_display_name.into(),
            account_kind,
            contract: trade.contract.clone(),
            instrument: trade.instrument.clone(),
            currency: trade.currency.clone(),
            status: trade.status,
            opened_at: trade.opened_at,
            closed_at: trade.closed_at,
            last_exit_at,
            exit_quantity: trade.exit_quantity,
            realized_gross_pnl: trade.realized_gross_pnl,
            realized_commission: trade.realized_commission,
            realized_fee: trade.realized_fee,
            realized_cost: trade.realized_cost,
            realized_net_pnl: trade.realized_net_pnl,
            open_commission: trade.open_commission,
            open_fee: trade.open_fee,
            open_cost: trade.open_cost,
            r_multiple: trade.r_multiple,
            has_missing_fee: trade.has_missing_fee,
            has_missing_cost: trade.has_missing_cost,
            tags,
            realized_events,
        }
    }

    /// Returns the canonical UTC timestamp used for day grouping and curve ordering.
    ///
    /// Closed trades use `closed_at`; open trades with partial closes use
    /// `last_exit_at`; open trades without exits fall back to `opened_at`.
    pub fn realization_timestamp(&self) -> UtcTimestamp {
        self.closed_at
            .or_else(|| {
                if !self.exit_quantity.is_zero() {
                    self.last_exit_at
                } else {
                    None
                }
            })
            .unwrap_or(self.opened_at)
    }

    fn effective_has_missing_cost(&self) -> bool {
        self.has_missing_cost
            || self.realized_commission.is_unknown()
            || self.realized_fee.is_unknown()
            || self.realized_cost.is_unknown()
            || self.realized_net_pnl.is_unknown()
            || self.open_commission.is_unknown()
            || self.open_fee.is_unknown()
            || self.open_cost.is_unknown()
    }

    fn effective_has_missing_fee(&self) -> bool {
        self.has_missing_fee || self.realized_fee.is_unknown() || self.open_fee.is_unknown()
    }

    fn has_missing_realized_cost(&self) -> bool {
        self.realized_commission.is_unknown()
            || self.realized_fee.is_unknown()
            || self.realized_cost.is_unknown()
            || self.realized_net_pnl.is_unknown()
    }

    fn has_missing_open_cost(&self) -> bool {
        self.open_commission.is_unknown()
            || self.open_fee.is_unknown()
            || self.open_cost.is_unknown()
    }
}

/// Configuration options controlling [`calculate_trade_report`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportOptions {
    /// When `true` (default), simulation accounts (`sim`, `demo`, `paper`) are
    /// reported in their own section separate from live / non-simulation accounts.
    pub separate_simulation_accounts: bool,
}

impl Default for ReportOptions {
    fn default() -> Self {
        Self {
            separate_simulation_accounts: true,
        }
    }
}

/// Aggregated report metrics for a single currency within a summary or group row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportMetrics {
    pub trade_count: u64,
    pub closed_trade_count: u64,
    pub open_trade_count: u64,
    pub winning_trade_count: u64,
    pub losing_trade_count: u64,
    pub breakeven_trade_count: u64,
    pub unknown_outcome_trade_count: u64,
    pub win_rate: WinRate,
    pub realized_gross_pnl: Decimal,
    pub realized_commission: MonetaryAmount,
    pub realized_fee: MonetaryAmount,
    pub realized_cost: MonetaryAmount,
    pub realized_net_pnl: MonetaryAmount,
    pub open_commission: MonetaryAmount,
    pub open_fee: MonetaryAmount,
    pub open_cost: MonetaryAmount,
    pub r_calculated_trade_count: u64,
    pub r_unknown_trade_count: u64,
    pub r_not_calculable_trade_count: u64,
    pub total_r: RMultiple,
    pub average_r: RMultiple,
    pub missing_cost_trade_count: u64,
    pub missing_fee_trade_count: u64,
    pub missing_realized_cost_trade_count: u64,
    pub missing_open_cost_trade_count: u64,
}

/// Normalized horizontal bar magnitudes (`0..=1000`) computed in Rust using
/// exact rational scaling so the UI plots grouped charts without client-side
/// arithmetic or floating-point parsing of monetary decimals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupBarGeometry {
    pub gross_magnitude_permille: u32,
    pub net_magnitude_permille: Option<u32>,
}

/// Report breakdown row grouped by root instrument symbol within one currency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstrumentReportRow {
    pub instrument: String,
    pub contracts: Vec<String>,
    pub metrics: ReportMetrics,
    pub chart: GroupBarGeometry,
}

/// Report breakdown row grouped by trade tag (or untagged) within one currency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagReportRow {
    pub tag_id: Option<i64>,
    pub tag_name: String,
    pub is_untagged: bool,
    pub metrics: ReportMetrics,
    pub chart: GroupBarGeometry,
}

/// Report breakdown row grouped by account within one currency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountReportRow {
    pub account_id: String,
    pub display_name: String,
    pub account_kind: ReportAccountKind,
    pub is_simulation: bool,
    pub metrics: ReportMetrics,
    pub chart: GroupBarGeometry,
}

/// Report breakdown row grouped by UTC calendar day (`YYYY-MM-DD`) within one currency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayReportRow {
    pub day_utc: String,
    pub metrics: ReportMetrics,
    pub chart: GroupBarGeometry,
}

/// Single chronological point on the realized result curve for one currency.
///
/// Each point corresponds to one exit execution (partial close, full close, or
/// reversal close) so multi-day partial exits preserve each realization date's
/// historical result rather than rewriting earlier days when a trade closes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RealizedCurvePoint {
    pub point_index: u64,
    pub trade_id: String,
    pub fill_id: String,
    pub account_id: String,
    pub contract: String,
    pub instrument: String,
    pub timestamp_utc: UtcTimestamp,
    pub day_utc: String,
    pub trade_realized_gross_pnl: Decimal,
    pub trade_realized_cost: MonetaryAmount,
    pub trade_realized_net_pnl: MonetaryAmount,
    pub cumulative_realized_gross_pnl: Decimal,
    pub cumulative_realized_cost: MonetaryAmount,
    pub cumulative_realized_net_pnl: MonetaryAmount,
    pub has_missing_cost: bool,
    /// Horizontal plot coordinate (`0..=1000`, with origin at `0`).
    pub x_permille: u32,
    /// Vertical plot coordinate (`0..=1000`, `0` = `max_value`, `1000` = `min_value`)
    /// for cumulative realized gross P&L.
    pub gross_y_permille: u32,
    /// Vertical plot coordinate (`0..=1000`) for cumulative realized net P&L
    /// when known, or `None` once missing costs make cumulative net unknown.
    pub net_y_permille: Option<u32>,
}

/// Cumulative realized result curve for a single currency within a section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RealizedResultCurve {
    pub points: Vec<RealizedCurvePoint>,
    pub min_value: Decimal,
    pub max_value: Decimal,
    /// Vertical plot coordinate (`0..=1000`) of the zero baseline.
    pub zero_y_permille: u32,
    pub has_unknown_net_segment: bool,
}

/// Complete report for a single currency inside a [`ReportSection`].
///
/// Currencies are never summed together without conversion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrencyReport {
    pub currency: String,
    pub summary: ReportMetrics,
    pub realized_curve: RealizedResultCurve,
    pub by_instrument: Vec<InstrumentReportRow>,
    pub by_tag: Vec<TagReportRow>,
    pub by_account: Vec<AccountReportRow>,
    pub by_day: Vec<DayReportRow>,
    pub has_multi_tag_overlap: bool,
    #[serde(default)]
    pub has_multi_day_trade_overlap: bool,
}

/// Account-scope report section (Live/Non-Simulation, Simulation, or Combined).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSection {
    pub scope: ReportAccountScope,
    pub label: String,
    pub is_simulation: bool,
    pub trade_count: u64,
    pub missing_cost_trade_count: u64,
    pub missing_fee_trade_count: u64,
    pub account_ids: Vec<String>,
    pub currencies: Vec<CurrencyReport>,
}

/// Complete aggregated report calculated in Rust from a filtered set of trades.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeReport {
    pub separate_simulation_accounts: bool,
    pub is_empty: bool,
    pub total_trade_count: u64,
    pub live_trade_count: u64,
    pub simulation_trade_count: u64,
    pub missing_cost_trade_count: u64,
    pub missing_fee_trade_count: u64,
    pub currencies: Vec<String>,
    pub sections: Vec<ReportSection>,
}

#[derive(Debug, Clone)]
enum ExactCostSum {
    Known(ExactRational),
    Unknown,
}

impl ExactCostSum {
    fn zero() -> Self {
        Self::Known(ExactRational::zero())
    }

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

    fn checked_add_pool(&self, rhs: &Self) -> Option<Self> {
        match (self, rhs) {
            (Self::Known(lhs), Self::Known(rhs)) => Some(Self::Known(lhs.checked_add(rhs)?)),
            _ => Some(Self::Unknown),
        }
    }

    fn add_monetary(&mut self, amount: MonetaryAmount) -> Option<()> {
        match (&mut *self, amount) {
            (Self::Unknown, _) => Some(()),
            (_, MonetaryAmount::Unknown) => {
                *self = Self::Unknown;
                Some(())
            }
            (Self::Known(sum), MonetaryAmount::Known(val)) => {
                let rhs = ExactRational::from_non_negative_decimal(val)?;
                *sum = sum.checked_add(&rhs)?;
                Some(())
            }
        }
    }

    fn to_monetary_amount(&self) -> Option<MonetaryAmount> {
        match self {
            Self::Known(val) => Some(MonetaryAmount::Known(val.to_rounded_decimal()?)),
            Self::Unknown => Some(MonetaryAmount::Unknown),
        }
    }
}

#[derive(Debug, Clone)]
enum ExactSignedSum {
    Known(SignedRational),
    Unknown,
}

impl ExactSignedSum {
    fn zero() -> Self {
        Self::Known(SignedRational::zero())
    }

    fn add_monetary(&mut self, amount: MonetaryAmount) -> Option<()> {
        match (&mut *self, amount) {
            (Self::Unknown, _) => Some(()),
            (_, MonetaryAmount::Unknown) => {
                *self = Self::Unknown;
                Some(())
            }
            (Self::Known(sum), MonetaryAmount::Known(val)) => {
                let rhs = SignedRational::from_decimal(val)?;
                *sum = sum.checked_add(&rhs)?;
                Some(())
            }
        }
    }

    fn to_monetary_amount(&self) -> Option<MonetaryAmount> {
        match self {
            Self::Known(val) => Some(MonetaryAmount::Known(val.to_rounded_decimal()?)),
            Self::Unknown => Some(MonetaryAmount::Unknown),
        }
    }
}

#[derive(Debug, Clone)]
struct MetricsAccumulator {
    closed_trade_count: u64,
    open_trade_count: u64,
    winning_trade_count: u64,
    losing_trade_count: u64,
    breakeven_trade_count: u64,
    unknown_outcome_trade_count: u64,
    realized_gross_pnl: SignedRational,
    realized_commission: ExactCostSum,
    realized_fee: ExactCostSum,
    realized_cost: ExactCostSum,
    realized_net_pnl: ExactSignedSum,
    open_commission: ExactCostSum,
    open_fee: ExactCostSum,
    open_cost: ExactCostSum,
    r_sum: SignedRational,
    r_calculated_trade_count: u64,
    r_unknown_trade_count: u64,
    r_not_calculable_trade_count: u64,
    missing_cost_trade_count: u64,
    missing_fee_trade_count: u64,
    missing_realized_cost_trade_count: u64,
    missing_open_cost_trade_count: u64,
}

impl MetricsAccumulator {
    fn new() -> Self {
        Self {
            closed_trade_count: 0,
            open_trade_count: 0,
            winning_trade_count: 0,
            losing_trade_count: 0,
            breakeven_trade_count: 0,
            unknown_outcome_trade_count: 0,
            realized_gross_pnl: SignedRational::zero(),
            realized_commission: ExactCostSum::zero(),
            realized_fee: ExactCostSum::zero(),
            realized_cost: ExactCostSum::zero(),
            realized_net_pnl: ExactSignedSum::zero(),
            open_commission: ExactCostSum::zero(),
            open_fee: ExactCostSum::zero(),
            open_cost: ExactCostSum::zero(),
            r_sum: SignedRational::zero(),
            r_calculated_trade_count: 0,
            r_unknown_trade_count: 0,
            r_not_calculable_trade_count: 0,
            missing_cost_trade_count: 0,
            missing_fee_trade_count: 0,
            missing_realized_cost_trade_count: 0,
            missing_open_cost_trade_count: 0,
        }
    }

    fn push(&mut self, trade: &ReportTradeInput) -> Result<(), LedgerError> {
        let overflow = |field: &'static str| LedgerError::ArithmeticOverflow {
            account_id: trade.account_id.clone(),
            contract: trade.contract.clone(),
            fill_id: trade.trade_id.clone(),
            field,
        };

        match trade.status {
            TradeStatus::Closed => {
                self.closed_trade_count = self
                    .closed_trade_count
                    .checked_add(1)
                    .ok_or_else(|| overflow("closed_trade_count"))?;
                match trade.realized_net_pnl {
                    MonetaryAmount::Known(net) => {
                        if net > Decimal::ZERO {
                            self.winning_trade_count = self
                                .winning_trade_count
                                .checked_add(1)
                                .ok_or_else(|| overflow("winning_trade_count"))?;
                        } else if net < Decimal::ZERO {
                            self.losing_trade_count = self
                                .losing_trade_count
                                .checked_add(1)
                                .ok_or_else(|| overflow("losing_trade_count"))?;
                        } else {
                            self.breakeven_trade_count = self
                                .breakeven_trade_count
                                .checked_add(1)
                                .ok_or_else(|| overflow("breakeven_trade_count"))?;
                        }
                    }
                    MonetaryAmount::Unknown => {
                        self.unknown_outcome_trade_count = self
                            .unknown_outcome_trade_count
                            .checked_add(1)
                            .ok_or_else(|| overflow("unknown_outcome_trade_count"))?;
                    }
                }
            }
            TradeStatus::Open => {
                self.open_trade_count = self
                    .open_trade_count
                    .checked_add(1)
                    .ok_or_else(|| overflow("open_trade_count"))?;
            }
        }

        let gross_rat = SignedRational::from_decimal(trade.realized_gross_pnl)
            .ok_or_else(|| overflow("realized_gross_pnl"))?;
        self.realized_gross_pnl = self
            .realized_gross_pnl
            .checked_add(&gross_rat)
            .ok_or_else(|| overflow("realized_gross_pnl"))?;

        self.realized_commission
            .add_monetary(trade.realized_commission)
            .ok_or_else(|| overflow("realized_commission"))?;
        self.realized_fee
            .add_monetary(trade.realized_fee)
            .ok_or_else(|| overflow("realized_fee"))?;
        self.realized_cost
            .add_monetary(trade.realized_cost)
            .ok_or_else(|| overflow("realized_cost"))?;
        self.realized_net_pnl
            .add_monetary(trade.realized_net_pnl)
            .ok_or_else(|| overflow("realized_net_pnl"))?;

        self.open_commission
            .add_monetary(trade.open_commission)
            .ok_or_else(|| overflow("open_commission"))?;
        self.open_fee
            .add_monetary(trade.open_fee)
            .ok_or_else(|| overflow("open_fee"))?;
        self.open_cost
            .add_monetary(trade.open_cost)
            .ok_or_else(|| overflow("open_cost"))?;

        match trade.r_multiple {
            RMultiple::Calculated(r) => {
                let r_rat = SignedRational::from_decimal(r).ok_or_else(|| overflow("total_r"))?;
                self.r_sum = self
                    .r_sum
                    .checked_add(&r_rat)
                    .ok_or_else(|| overflow("total_r"))?;
                self.r_calculated_trade_count = self
                    .r_calculated_trade_count
                    .checked_add(1)
                    .ok_or_else(|| overflow("r_calculated_trade_count"))?;
            }
            RMultiple::Unknown => {
                self.r_unknown_trade_count = self
                    .r_unknown_trade_count
                    .checked_add(1)
                    .ok_or_else(|| overflow("r_unknown_trade_count"))?;
            }
            RMultiple::NotCalculable => {
                self.r_not_calculable_trade_count = self
                    .r_not_calculable_trade_count
                    .checked_add(1)
                    .ok_or_else(|| overflow("r_not_calculable_trade_count"))?;
            }
        }

        if trade.effective_has_missing_cost() {
            self.missing_cost_trade_count = self
                .missing_cost_trade_count
                .checked_add(1)
                .ok_or_else(|| overflow("missing_cost_trade_count"))?;
        }
        if trade.effective_has_missing_fee() {
            self.missing_fee_trade_count = self
                .missing_fee_trade_count
                .checked_add(1)
                .ok_or_else(|| overflow("missing_fee_trade_count"))?;
        }
        if trade.has_missing_realized_cost() {
            self.missing_realized_cost_trade_count = self
                .missing_realized_cost_trade_count
                .checked_add(1)
                .ok_or_else(|| overflow("missing_realized_cost_trade_count"))?;
        }
        if trade.has_missing_open_cost() {
            self.missing_open_cost_trade_count = self
                .missing_open_cost_trade_count
                .checked_add(1)
                .ok_or_else(|| overflow("missing_open_cost_trade_count"))?;
        }

        Ok(())
    }

    fn finish(self, context_currency: &str) -> Result<ReportMetrics, LedgerError> {
        let overflow = |field: &'static str| LedgerError::ArithmeticOverflow {
            account_id: String::new(),
            contract: context_currency.to_string(),
            fill_id: "report".to_string(),
            field,
        };

        let trade_count = self
            .closed_trade_count
            .checked_add(self.open_trade_count)
            .ok_or_else(|| overflow("trade_count"))?;

        let win_rate = if self.closed_trade_count == 0 {
            WinRate::NotCalculable
        } else if self.unknown_outcome_trade_count > 0 {
            WinRate::Unknown
        } else {
            let numerator = ExactRational::from_u64(self.winning_trade_count)
                .checked_mul(&ExactRational::from_u64(100))
                .ok_or_else(|| overflow("win_rate"))?;
            let denominator = ExactRational::from_u64(self.closed_trade_count);
            let pct = numerator
                .checked_div(&denominator)
                .and_then(|val| val.to_rounded_decimal())
                .ok_or_else(|| overflow("win_rate"))?;
            WinRate::Calculated(pct)
        };

        let realized_gross_pnl = self
            .realized_gross_pnl
            .to_rounded_decimal()
            .ok_or_else(|| overflow("realized_gross_pnl"))?;
        let realized_commission = self
            .realized_commission
            .to_monetary_amount()
            .ok_or_else(|| overflow("realized_commission"))?;
        let realized_fee = self
            .realized_fee
            .to_monetary_amount()
            .ok_or_else(|| overflow("realized_fee"))?;
        let realized_cost = self
            .realized_cost
            .to_monetary_amount()
            .ok_or_else(|| overflow("realized_cost"))?;
        let realized_net_pnl = self
            .realized_net_pnl
            .to_monetary_amount()
            .ok_or_else(|| overflow("realized_net_pnl"))?;

        let open_commission = self
            .open_commission
            .to_monetary_amount()
            .ok_or_else(|| overflow("open_commission"))?;
        let open_fee = self
            .open_fee
            .to_monetary_amount()
            .ok_or_else(|| overflow("open_fee"))?;
        let open_cost = self
            .open_cost
            .to_monetary_amount()
            .ok_or_else(|| overflow("open_cost"))?;

        let (total_r, average_r) = if self.r_unknown_trade_count > 0 {
            (RMultiple::Unknown, RMultiple::Unknown)
        } else if self.r_calculated_trade_count == 0 {
            (RMultiple::NotCalculable, RMultiple::NotCalculable)
        } else {
            let total_r_dec = self
                .r_sum
                .to_rounded_decimal()
                .ok_or_else(|| overflow("total_r"))?;
            let count_rat = ExactRational::from_u64(self.r_calculated_trade_count);
            let avg_r_dec = self
                .r_sum
                .checked_div_non_negative(&count_rat)
                .and_then(|val| val.to_rounded_decimal())
                .ok_or_else(|| overflow("average_r"))?;
            (
                RMultiple::Calculated(total_r_dec),
                RMultiple::Calculated(avg_r_dec),
            )
        };

        Ok(ReportMetrics {
            trade_count,
            closed_trade_count: self.closed_trade_count,
            open_trade_count: self.open_trade_count,
            winning_trade_count: self.winning_trade_count,
            losing_trade_count: self.losing_trade_count,
            breakeven_trade_count: self.breakeven_trade_count,
            unknown_outcome_trade_count: self.unknown_outcome_trade_count,
            win_rate,
            realized_gross_pnl,
            realized_commission,
            realized_fee,
            realized_cost,
            realized_net_pnl,
            open_commission,
            open_fee,
            open_cost,
            r_calculated_trade_count: self.r_calculated_trade_count,
            r_unknown_trade_count: self.r_unknown_trade_count,
            r_not_calculable_trade_count: self.r_not_calculable_trade_count,
            total_r,
            average_r,
            missing_cost_trade_count: self.missing_cost_trade_count,
            missing_fee_trade_count: self.missing_fee_trade_count,
            missing_realized_cost_trade_count: self.missing_realized_cost_trade_count,
            missing_open_cost_trade_count: self.missing_open_cost_trade_count,
        })
    }
}

/// Derives per-exit-execution [`ReportRealizedEvent`] slices from a trade's
/// chronological legs using exact rational entry-cost pool allocation matching
/// `filljournal-calc`'s core position engine.
///
/// If per-leg `Decimal` rounding of repeating fractions produces a residual
/// relative to the trade's exact rational totals, the residual is reconciled on
/// the final exit slice so summing across events matches the trade totals
/// exactly without rewriting historical days.
#[allow(clippy::too_many_arguments)]
pub fn extract_realized_events_from_legs(
    account_id: &str,
    contract: &str,
    trade_id: &str,
    legs: &[ReportLegInput],
    trade_realized_gross: Decimal,
    trade_realized_commission: MonetaryAmount,
    trade_realized_fee: MonetaryAmount,
    trade_realized_cost: MonetaryAmount,
    trade_realized_net: MonetaryAmount,
) -> Result<Vec<ReportRealizedEvent>, LedgerError> {
    let overflow = |fill_id: &str, field: &'static str| LedgerError::ArithmeticOverflow {
        account_id: account_id.to_string(),
        contract: contract.to_string(),
        fill_id: fill_id.to_string(),
        field,
    };

    let mut open_qty = ExactRational::zero();
    let mut open_comm = ExactCostSum::zero();
    let mut open_fee = ExactCostSum::zero();
    let mut events = Vec::new();

    for leg in legs {
        let leg_qty = ExactRational::from_non_negative_decimal(leg.quantity)
            .ok_or_else(|| overflow(&leg.fill_id, "leg_quantity"))?;
        if leg.role.is_entry() {
            open_qty = open_qty
                .checked_add(&leg_qty)
                .ok_or_else(|| overflow(&leg.fill_id, "open_quantity"))?;
            open_comm
                .add_monetary(leg.allocated_commission)
                .ok_or_else(|| overflow(&leg.fill_id, "open_commission"))?;
            open_fee
                .add_monetary(leg.allocated_fee)
                .ok_or_else(|| overflow(&leg.fill_id, "open_fee"))?;
        } else if leg.role.is_exit() {
            let is_full_close = matches!(leg.role, LegRole::Close | LegRole::ReversalClose)
                || open_qty.is_zero()
                || leg_qty >= open_qty;
            let (matched_comm, rem_comm, matched_fee, rem_fee) = if is_full_close {
                open_qty = ExactRational::zero();
                (
                    open_comm.clone(),
                    ExactCostSum::zero(),
                    open_fee.clone(),
                    ExactCostSum::zero(),
                )
            } else {
                let share = leg_qty
                    .checked_div(&open_qty)
                    .ok_or_else(|| overflow(&leg.fill_id, "exit_share"))?;
                let (mc, rc) = open_comm
                    .checked_split(&share)
                    .ok_or_else(|| overflow(&leg.fill_id, "matched_commission"))?;
                let (mf, rf) = open_fee
                    .checked_split(&share)
                    .ok_or_else(|| overflow(&leg.fill_id, "matched_fee"))?;
                open_qty = open_qty
                    .checked_sub(&leg_qty)
                    .ok_or_else(|| overflow(&leg.fill_id, "open_quantity"))?;
                (mc, rc, mf, rf)
            };
            open_comm = rem_comm;
            open_fee = rem_fee;

            let mut exit_comm_pool = ExactCostSum::zero();
            exit_comm_pool
                .add_monetary(leg.allocated_commission)
                .ok_or_else(|| overflow(&leg.fill_id, "allocated_commission"))?;
            let mut exit_fee_pool = ExactCostSum::zero();
            exit_fee_pool
                .add_monetary(leg.allocated_fee)
                .ok_or_else(|| overflow(&leg.fill_id, "allocated_fee"))?;

            let realized_comm_pool = matched_comm
                .checked_add_pool(&exit_comm_pool)
                .ok_or_else(|| overflow(&leg.fill_id, "realized_commission"))?;
            let realized_fee_pool = matched_fee
                .checked_add_pool(&exit_fee_pool)
                .ok_or_else(|| overflow(&leg.fill_id, "realized_fee"))?;

            let realized_commission = realized_comm_pool
                .to_monetary_amount()
                .ok_or_else(|| overflow(&leg.fill_id, "realized_commission"))?;
            let realized_fee = realized_fee_pool
                .to_monetary_amount()
                .ok_or_else(|| overflow(&leg.fill_id, "realized_fee"))?;

            let realized_cost = match leg.realized_cost {
                Some(stored) => normalize_monetary(stored),
                None => realized_comm_pool
                    .checked_add_pool(&realized_fee_pool)
                    .and_then(|pool| pool.to_monetary_amount())
                    .ok_or_else(|| overflow(&leg.fill_id, "realized_cost"))?,
            };
            let realized_gross_pnl = normalize_decimal(leg.realized_gross_pnl.unwrap_or_default());
            let realized_net_pnl = match leg.realized_net_pnl {
                Some(stored) => normalize_monetary(stored),
                None => match realized_cost {
                    MonetaryAmount::Known(cost) => {
                        let gross_rat = SignedRational::from_decimal(realized_gross_pnl)
                            .ok_or_else(|| overflow(&leg.fill_id, "realized_net_pnl"))?;
                        let cost_rat = ExactRational::from_non_negative_decimal(cost)
                            .ok_or_else(|| overflow(&leg.fill_id, "realized_net_pnl"))?;
                        let net_dec = gross_rat
                            .checked_sub_non_negative(&cost_rat)
                            .and_then(|r| r.to_rounded_decimal())
                            .ok_or_else(|| overflow(&leg.fill_id, "realized_net_pnl"))?;
                        MonetaryAmount::Known(net_dec)
                    }
                    MonetaryAmount::Unknown => MonetaryAmount::Unknown,
                },
            };

            let has_missing_fee = realized_fee.is_unknown();
            let has_missing_cost = realized_cost.is_unknown()
                || realized_commission.is_unknown()
                || realized_fee.is_unknown()
                || realized_net_pnl.is_unknown();

            events.push(ReportRealizedEvent {
                fill_id: leg.fill_id.clone(),
                sequence: leg.sequence,
                leg_index: leg.leg_index,
                timestamp_utc: leg.timestamp_utc,
                realized_gross_pnl,
                realized_commission,
                realized_fee,
                realized_cost,
                realized_net_pnl,
                has_missing_fee,
                has_missing_cost,
            });
        }
    }

    // Reconcile any tiny per-leg rounding residual (e.g., 1/3 repeating decimals)
    // on the final exit slice so summing across events equals trade totals exactly.
    if !events.is_empty() {
        let mut gross_sum = SignedRational::zero();
        let mut comm_sum = ExactCostSum::zero();
        let mut fee_sum = ExactCostSum::zero();
        let mut cost_sum = ExactCostSum::zero();
        let mut net_sum = ExactSignedSum::zero();
        for ev in &events {
            let g = SignedRational::from_decimal(ev.realized_gross_pnl)
                .ok_or_else(|| overflow(trade_id, "realized_gross_pnl"))?;
            gross_sum = gross_sum
                .checked_add(&g)
                .ok_or_else(|| overflow(trade_id, "realized_gross_pnl"))?;
            comm_sum
                .add_monetary(ev.realized_commission)
                .ok_or_else(|| overflow(trade_id, "realized_commission"))?;
            fee_sum
                .add_monetary(ev.realized_fee)
                .ok_or_else(|| overflow(trade_id, "realized_fee"))?;
            cost_sum
                .add_monetary(ev.realized_cost)
                .ok_or_else(|| overflow(trade_id, "realized_cost"))?;
            net_sum
                .add_monetary(ev.realized_net_pnl)
                .ok_or_else(|| overflow(trade_id, "realized_net_pnl"))?;
        }

        if let Some(last) = events.last_mut() {
            if let Some(target_gross) = SignedRational::from_decimal(trade_realized_gross) {
                if gross_sum != target_gross {
                    if let Some(delta) = target_gross.checked_sub(&gross_sum) {
                        if let Some(last_g) = SignedRational::from_decimal(last.realized_gross_pnl)
                        {
                            if let Some(adj) = last_g
                                .checked_add(&delta)
                                .and_then(|v| v.to_rounded_decimal())
                            {
                                last.realized_gross_pnl = adj;
                            }
                        }
                    }
                }
            }

            reconcile_non_negative_monetary(
                &mut last.realized_commission,
                &comm_sum,
                trade_realized_commission,
            );
            reconcile_non_negative_monetary(&mut last.realized_fee, &fee_sum, trade_realized_fee);
            reconcile_non_negative_monetary(
                &mut last.realized_cost,
                &cost_sum,
                trade_realized_cost,
            );

            if let (
                MonetaryAmount::Known(target_net),
                ExactSignedSum::Known(actual_net),
                MonetaryAmount::Known(last_net),
            ) = (trade_realized_net, &net_sum, last.realized_net_pnl)
            {
                if let Some(target_rat) = SignedRational::from_decimal(target_net) {
                    if *actual_net != target_rat {
                        if let Some(delta) = target_rat.checked_sub(actual_net) {
                            if let Some(last_rat) = SignedRational::from_decimal(last_net) {
                                if let Some(adj) = last_rat
                                    .checked_add(&delta)
                                    .and_then(|v| v.to_rounded_decimal())
                                {
                                    last.realized_net_pnl = MonetaryAmount::Known(adj);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(events)
}

fn reconcile_non_negative_monetary(
    last_slot: &mut MonetaryAmount,
    actual_sum: &ExactCostSum,
    target: MonetaryAmount,
) {
    if let (
        MonetaryAmount::Known(target_dec),
        ExactCostSum::Known(actual_rat),
        MonetaryAmount::Known(last_dec),
    ) = (target, actual_sum, *last_slot)
    {
        if let (Some(target_rat), Some(last_rat)) = (
            ExactRational::from_non_negative_decimal(target_dec),
            ExactRational::from_non_negative_decimal(last_dec),
        ) {
            if *actual_rat != target_rat {
                let target_signed = SignedRational::from_non_negative(target_rat);
                let actual_signed = SignedRational::from_non_negative(actual_rat.clone());
                let last_signed = SignedRational::from_non_negative(last_rat);
                if let Some(delta) = target_signed.checked_sub(&actual_signed) {
                    if let Some(adjusted) = last_signed
                        .checked_add(&delta)
                        .and_then(|v| v.to_rounded_decimal())
                    {
                        if !adjusted.is_sign_negative() {
                            *last_slot = MonetaryAmount::Known(adjusted);
                        }
                    }
                }
            }
        }
    }
}

/// Calculates a complete, deterministic, currency-separated trade report from
/// pre-filtered [`ReportTradeInput`] rows using exact base-10 arithmetic.
pub fn calculate_trade_report(
    trades: &[ReportTradeInput],
    options: &ReportOptions,
) -> Result<TradeReport, LedgerError> {
    for trade in trades {
        validate_report_trade_input(trade)?;
    }

    if trades.is_empty() {
        return Ok(TradeReport {
            separate_simulation_accounts: options.separate_simulation_accounts,
            is_empty: true,
            total_trade_count: 0,
            live_trade_count: 0,
            simulation_trade_count: 0,
            missing_cost_trade_count: 0,
            missing_fee_trade_count: 0,
            currencies: Vec::new(),
            sections: Vec::new(),
        });
    }

    let mut total_trade_count: u64 = 0;
    let mut live_trade_count: u64 = 0;
    let mut simulation_trade_count: u64 = 0;
    let mut missing_cost_trade_count: u64 = 0;
    let mut missing_fee_trade_count: u64 = 0;
    let mut all_currencies: BTreeSet<String> = BTreeSet::new();
    let mut scoped_trades: BTreeMap<ReportAccountScope, Vec<&ReportTradeInput>> = BTreeMap::new();

    for trade in trades {
        total_trade_count =
            total_trade_count
                .checked_add(1)
                .ok_or_else(|| LedgerError::ArithmeticOverflow {
                    account_id: trade.account_id.clone(),
                    contract: trade.contract.clone(),
                    fill_id: trade.trade_id.clone(),
                    field: "total_trade_count",
                })?;

        if trade.account_kind.is_simulation() {
            simulation_trade_count = simulation_trade_count.checked_add(1).ok_or_else(|| {
                LedgerError::ArithmeticOverflow {
                    account_id: trade.account_id.clone(),
                    contract: trade.contract.clone(),
                    fill_id: trade.trade_id.clone(),
                    field: "simulation_trade_count",
                }
            })?;
        } else {
            live_trade_count =
                live_trade_count
                    .checked_add(1)
                    .ok_or_else(|| LedgerError::ArithmeticOverflow {
                        account_id: trade.account_id.clone(),
                        contract: trade.contract.clone(),
                        fill_id: trade.trade_id.clone(),
                        field: "live_trade_count",
                    })?;
        }

        if trade.effective_has_missing_cost() {
            missing_cost_trade_count =
                missing_cost_trade_count.checked_add(1).ok_or_else(|| {
                    LedgerError::ArithmeticOverflow {
                        account_id: trade.account_id.clone(),
                        contract: trade.contract.clone(),
                        fill_id: trade.trade_id.clone(),
                        field: "missing_cost_trade_count",
                    }
                })?;
        }
        if trade.effective_has_missing_fee() {
            missing_fee_trade_count = missing_fee_trade_count.checked_add(1).ok_or_else(|| {
                LedgerError::ArithmeticOverflow {
                    account_id: trade.account_id.clone(),
                    contract: trade.contract.clone(),
                    fill_id: trade.trade_id.clone(),
                    field: "missing_fee_trade_count",
                }
            })?;
        }

        all_currencies.insert(trade.currency.clone());

        let scope = if options.separate_simulation_accounts {
            if trade.account_kind.is_simulation() {
                ReportAccountScope::Simulation
            } else {
                ReportAccountScope::Live
            }
        } else {
            ReportAccountScope::Combined
        };
        scoped_trades.entry(scope).or_default().push(trade);
    }

    let mut sections = Vec::with_capacity(scoped_trades.len());
    for (scope, section_trades) in scoped_trades {
        sections.push(build_section(scope, &section_trades)?);
    }

    Ok(TradeReport {
        separate_simulation_accounts: options.separate_simulation_accounts,
        is_empty: false,
        total_trade_count,
        live_trade_count,
        simulation_trade_count,
        missing_cost_trade_count,
        missing_fee_trade_count,
        currencies: all_currencies.into_iter().collect(),
        sections,
    })
}

fn validate_report_trade_input(trade: &ReportTradeInput) -> Result<(), LedgerError> {
    if trade.trade_id.trim().is_empty() {
        return Err(LedgerError::EmptyField {
            context: "report_trade",
            field: "trade_id",
        });
    }
    if trade.account_id.trim().is_empty() {
        return Err(LedgerError::EmptyField {
            context: "report_trade",
            field: "account_id",
        });
    }
    if trade.contract.trim().is_empty() {
        return Err(LedgerError::EmptyField {
            context: "report_trade",
            field: "contract",
        });
    }
    if trade.instrument.trim().is_empty() {
        return Err(LedgerError::EmptyField {
            context: "report_trade",
            field: "instrument",
        });
    }
    validate_currency("report_trade", &trade.trade_id, &trade.currency)?;

    if trade.exit_quantity.is_sign_negative() {
        return Err(LedgerError::NonPositiveQuantity {
            fill_id: trade.trade_id.clone(),
            quantity: trade.exit_quantity,
        });
    }

    if let MonetaryAmount::Known(val) = trade.realized_commission {
        if val.is_sign_negative() {
            return Err(LedgerError::NegativeCommission {
                fill_id: trade.trade_id.clone(),
                commission: val,
            });
        }
    }
    if let MonetaryAmount::Known(val) = trade.realized_fee {
        if val.is_sign_negative() {
            return Err(LedgerError::NegativeFee {
                fill_id: trade.trade_id.clone(),
                fee: val,
            });
        }
    }
    if let MonetaryAmount::Known(val) = trade.realized_cost {
        if val.is_sign_negative() {
            return Err(LedgerError::NegativeCommission {
                fill_id: trade.trade_id.clone(),
                commission: val,
            });
        }
    }
    if let MonetaryAmount::Known(val) = trade.open_commission {
        if val.is_sign_negative() {
            return Err(LedgerError::NegativeCommission {
                fill_id: trade.trade_id.clone(),
                commission: val,
            });
        }
    }
    if let MonetaryAmount::Known(val) = trade.open_fee {
        if val.is_sign_negative() {
            return Err(LedgerError::NegativeFee {
                fill_id: trade.trade_id.clone(),
                fee: val,
            });
        }
    }
    if let MonetaryAmount::Known(val) = trade.open_cost {
        if val.is_sign_negative() {
            return Err(LedgerError::NegativeCommission {
                fill_id: trade.trade_id.clone(),
                commission: val,
            });
        }
    }

    for event in &trade.realized_events {
        if let MonetaryAmount::Known(val) = event.realized_commission {
            if val.is_sign_negative() {
                return Err(LedgerError::NegativeCommission {
                    fill_id: event.fill_id.clone(),
                    commission: val,
                });
            }
        }
        if let MonetaryAmount::Known(val) = event.realized_fee {
            if val.is_sign_negative() {
                return Err(LedgerError::NegativeFee {
                    fill_id: event.fill_id.clone(),
                    fee: val,
                });
            }
        }
        if let MonetaryAmount::Known(val) = event.realized_cost {
            if val.is_sign_negative() {
                return Err(LedgerError::NegativeCommission {
                    fill_id: event.fill_id.clone(),
                    commission: val,
                });
            }
        }
    }

    Ok(())
}

fn build_section(
    scope: ReportAccountScope,
    trades: &[&ReportTradeInput],
) -> Result<ReportSection, LedgerError> {
    let mut by_currency: BTreeMap<String, Vec<&ReportTradeInput>> = BTreeMap::new();
    let mut account_ids: BTreeSet<String> = BTreeSet::new();
    let mut missing_cost_trade_count: u64 = 0;
    let mut missing_fee_trade_count: u64 = 0;

    for &trade in trades {
        account_ids.insert(trade.account_id.clone());
        if trade.effective_has_missing_cost() {
            missing_cost_trade_count = missing_cost_trade_count.saturating_add(1);
        }
        if trade.effective_has_missing_fee() {
            missing_fee_trade_count = missing_fee_trade_count.saturating_add(1);
        }
        by_currency
            .entry(trade.currency.clone())
            .or_default()
            .push(trade);
    }

    let mut currencies = Vec::with_capacity(by_currency.len());
    for (currency, currency_trades) in by_currency {
        currencies.push(build_currency_report(&currency, &currency_trades)?);
    }

    let (label, is_simulation) = match scope {
        ReportAccountScope::Live => ("Live / Non-Simulation Accounts".to_string(), false),
        ReportAccountScope::Simulation => ("Simulation Accounts".to_string(), true),
        ReportAccountScope::Combined => (
            "All Accounts (Live + Simulation Combined)".to_string(),
            false,
        ),
    };

    Ok(ReportSection {
        scope,
        label,
        is_simulation,
        trade_count: u64::try_from(trades.len()).unwrap_or(u64::MAX),
        missing_cost_trade_count,
        missing_fee_trade_count,
        account_ids: account_ids.into_iter().collect(),
        currencies,
    })
}

struct DayMetricsAccumulator {
    seen_trade_ids: BTreeSet<String>,
    missing_cost_trade_ids: BTreeSet<String>,
    missing_fee_trade_ids: BTreeSet<String>,
    missing_realized_cost_trade_ids: BTreeSet<String>,
    missing_open_cost_trade_ids: BTreeSet<String>,
    closed_trade_count: u64,
    open_trade_count: u64,
    winning_trade_count: u64,
    losing_trade_count: u64,
    breakeven_trade_count: u64,
    unknown_outcome_trade_count: u64,
    realized_gross_pnl: SignedRational,
    realized_commission: ExactCostSum,
    realized_fee: ExactCostSum,
    realized_cost: ExactCostSum,
    realized_net_pnl: ExactSignedSum,
    open_commission: ExactCostSum,
    open_fee: ExactCostSum,
    open_cost: ExactCostSum,
    r_sum: SignedRational,
    r_calculated_trade_count: u64,
    r_unknown_trade_count: u64,
    r_not_calculable_trade_count: u64,
}

impl DayMetricsAccumulator {
    fn new() -> Self {
        Self {
            seen_trade_ids: BTreeSet::new(),
            missing_cost_trade_ids: BTreeSet::new(),
            missing_fee_trade_ids: BTreeSet::new(),
            missing_realized_cost_trade_ids: BTreeSet::new(),
            missing_open_cost_trade_ids: BTreeSet::new(),
            closed_trade_count: 0,
            open_trade_count: 0,
            winning_trade_count: 0,
            losing_trade_count: 0,
            breakeven_trade_count: 0,
            unknown_outcome_trade_count: 0,
            realized_gross_pnl: SignedRational::zero(),
            realized_commission: ExactCostSum::zero(),
            realized_fee: ExactCostSum::zero(),
            realized_cost: ExactCostSum::zero(),
            realized_net_pnl: ExactSignedSum::zero(),
            open_commission: ExactCostSum::zero(),
            open_fee: ExactCostSum::zero(),
            open_cost: ExactCostSum::zero(),
            r_sum: SignedRational::zero(),
            r_calculated_trade_count: 0,
            r_unknown_trade_count: 0,
            r_not_calculable_trade_count: 0,
        }
    }

    fn push_realized_event(
        &mut self,
        trade: &ReportTradeInput,
        event: &ReportRealizedEvent,
    ) -> Result<(), LedgerError> {
        let overflow = |field: &'static str| LedgerError::ArithmeticOverflow {
            account_id: trade.account_id.clone(),
            contract: trade.contract.clone(),
            fill_id: event.fill_id.clone(),
            field,
        };

        self.seen_trade_ids.insert(trade.trade_id.clone());

        let gross_rat = SignedRational::from_decimal(event.realized_gross_pnl)
            .ok_or_else(|| overflow("realized_gross_pnl"))?;
        self.realized_gross_pnl = self
            .realized_gross_pnl
            .checked_add(&gross_rat)
            .ok_or_else(|| overflow("realized_gross_pnl"))?;

        self.realized_commission
            .add_monetary(event.realized_commission)
            .ok_or_else(|| overflow("realized_commission"))?;
        self.realized_fee
            .add_monetary(event.realized_fee)
            .ok_or_else(|| overflow("realized_fee"))?;
        self.realized_cost
            .add_monetary(event.realized_cost)
            .ok_or_else(|| overflow("realized_cost"))?;
        self.realized_net_pnl
            .add_monetary(event.realized_net_pnl)
            .ok_or_else(|| overflow("realized_net_pnl"))?;

        let event_missing_fee = event.has_missing_fee || event.realized_fee.is_unknown();
        let event_missing_realized = event.has_missing_cost
            || event.realized_commission.is_unknown()
            || event.realized_fee.is_unknown()
            || event.realized_cost.is_unknown()
            || event.realized_net_pnl.is_unknown();
        if event_missing_fee {
            self.missing_fee_trade_ids.insert(trade.trade_id.clone());
        }
        if event_missing_realized {
            self.missing_cost_trade_ids.insert(trade.trade_id.clone());
            self.missing_realized_cost_trade_ids
                .insert(trade.trade_id.clone());
        }

        Ok(())
    }

    fn push_trade_lifecycle(
        &mut self,
        trade: &ReportTradeInput,
        has_realized_events: bool,
    ) -> Result<(), LedgerError> {
        let overflow = |field: &'static str| LedgerError::ArithmeticOverflow {
            account_id: trade.account_id.clone(),
            contract: trade.contract.clone(),
            fill_id: trade.trade_id.clone(),
            field,
        };

        self.seen_trade_ids.insert(trade.trade_id.clone());

        match trade.status {
            TradeStatus::Closed => {
                self.closed_trade_count = self
                    .closed_trade_count
                    .checked_add(1)
                    .ok_or_else(|| overflow("closed_trade_count"))?;
                match trade.realized_net_pnl {
                    MonetaryAmount::Known(net) => {
                        if net > Decimal::ZERO {
                            self.winning_trade_count = self
                                .winning_trade_count
                                .checked_add(1)
                                .ok_or_else(|| overflow("winning_trade_count"))?;
                        } else if net < Decimal::ZERO {
                            self.losing_trade_count = self
                                .losing_trade_count
                                .checked_add(1)
                                .ok_or_else(|| overflow("losing_trade_count"))?;
                        } else {
                            self.breakeven_trade_count = self
                                .breakeven_trade_count
                                .checked_add(1)
                                .ok_or_else(|| overflow("breakeven_trade_count"))?;
                        }
                    }
                    MonetaryAmount::Unknown => {
                        self.unknown_outcome_trade_count = self
                            .unknown_outcome_trade_count
                            .checked_add(1)
                            .ok_or_else(|| overflow("unknown_outcome_trade_count"))?;
                    }
                }
            }
            TradeStatus::Open => {
                self.open_trade_count = self
                    .open_trade_count
                    .checked_add(1)
                    .ok_or_else(|| overflow("open_trade_count"))?;
            }
        }

        self.open_commission
            .add_monetary(trade.open_commission)
            .ok_or_else(|| overflow("open_commission"))?;
        self.open_fee
            .add_monetary(trade.open_fee)
            .ok_or_else(|| overflow("open_fee"))?;
        self.open_cost
            .add_monetary(trade.open_cost)
            .ok_or_else(|| overflow("open_cost"))?;

        match trade.r_multiple {
            RMultiple::Calculated(r) => {
                let r_rat = SignedRational::from_decimal(r).ok_or_else(|| overflow("total_r"))?;
                self.r_sum = self
                    .r_sum
                    .checked_add(&r_rat)
                    .ok_or_else(|| overflow("total_r"))?;
                self.r_calculated_trade_count = self
                    .r_calculated_trade_count
                    .checked_add(1)
                    .ok_or_else(|| overflow("r_calculated_trade_count"))?;
            }
            RMultiple::Unknown => {
                self.r_unknown_trade_count = self
                    .r_unknown_trade_count
                    .checked_add(1)
                    .ok_or_else(|| overflow("r_unknown_trade_count"))?;
            }
            RMultiple::NotCalculable => {
                self.r_not_calculable_trade_count = self
                    .r_not_calculable_trade_count
                    .checked_add(1)
                    .ok_or_else(|| overflow("r_not_calculable_trade_count"))?;
            }
        }

        if trade.has_missing_open_cost() {
            self.missing_open_cost_trade_ids
                .insert(trade.trade_id.clone());
            self.missing_cost_trade_ids.insert(trade.trade_id.clone());
        }
        if trade.open_fee.is_unknown() {
            self.missing_fee_trade_ids.insert(trade.trade_id.clone());
        }
        if !has_realized_events {
            if trade.effective_has_missing_cost() {
                self.missing_cost_trade_ids.insert(trade.trade_id.clone());
            }
            if trade.effective_has_missing_fee() {
                self.missing_fee_trade_ids.insert(trade.trade_id.clone());
            }
        }

        Ok(())
    }

    fn finish(self, context_currency: &str) -> Result<ReportMetrics, LedgerError> {
        let overflow = |field: &'static str| LedgerError::ArithmeticOverflow {
            account_id: String::new(),
            contract: context_currency.to_string(),
            fill_id: "report".to_string(),
            field,
        };

        let trade_count = u64::try_from(self.seen_trade_ids.len()).unwrap_or(u64::MAX);
        let win_rate = if self.closed_trade_count == 0 {
            WinRate::NotCalculable
        } else if self.unknown_outcome_trade_count > 0 {
            WinRate::Unknown
        } else {
            let numerator = ExactRational::from_u64(self.winning_trade_count)
                .checked_mul(&ExactRational::from_u64(100))
                .ok_or_else(|| overflow("win_rate"))?;
            let denominator = ExactRational::from_u64(self.closed_trade_count);
            let pct = numerator
                .checked_div(&denominator)
                .and_then(|val| val.to_rounded_decimal())
                .ok_or_else(|| overflow("win_rate"))?;
            WinRate::Calculated(pct)
        };

        let realized_gross_pnl = self
            .realized_gross_pnl
            .to_rounded_decimal()
            .ok_or_else(|| overflow("realized_gross_pnl"))?;
        let realized_commission = self
            .realized_commission
            .to_monetary_amount()
            .ok_or_else(|| overflow("realized_commission"))?;
        let realized_fee = self
            .realized_fee
            .to_monetary_amount()
            .ok_or_else(|| overflow("realized_fee"))?;
        let realized_cost = self
            .realized_cost
            .to_monetary_amount()
            .ok_or_else(|| overflow("realized_cost"))?;
        let realized_net_pnl = self
            .realized_net_pnl
            .to_monetary_amount()
            .ok_or_else(|| overflow("realized_net_pnl"))?;

        let open_commission = self
            .open_commission
            .to_monetary_amount()
            .ok_or_else(|| overflow("open_commission"))?;
        let open_fee = self
            .open_fee
            .to_monetary_amount()
            .ok_or_else(|| overflow("open_fee"))?;
        let open_cost = self
            .open_cost
            .to_monetary_amount()
            .ok_or_else(|| overflow("open_cost"))?;

        let (total_r, average_r) = if self.r_unknown_trade_count > 0 {
            (RMultiple::Unknown, RMultiple::Unknown)
        } else if self.r_calculated_trade_count == 0 {
            (RMultiple::NotCalculable, RMultiple::NotCalculable)
        } else {
            let total_r_dec = self
                .r_sum
                .to_rounded_decimal()
                .ok_or_else(|| overflow("total_r"))?;
            let count_rat = ExactRational::from_u64(self.r_calculated_trade_count);
            let avg_r_dec = self
                .r_sum
                .checked_div_non_negative(&count_rat)
                .and_then(|val| val.to_rounded_decimal())
                .ok_or_else(|| overflow("average_r"))?;
            (
                RMultiple::Calculated(total_r_dec),
                RMultiple::Calculated(avg_r_dec),
            )
        };

        Ok(ReportMetrics {
            trade_count,
            closed_trade_count: self.closed_trade_count,
            open_trade_count: self.open_trade_count,
            winning_trade_count: self.winning_trade_count,
            losing_trade_count: self.losing_trade_count,
            breakeven_trade_count: self.breakeven_trade_count,
            unknown_outcome_trade_count: self.unknown_outcome_trade_count,
            win_rate,
            realized_gross_pnl,
            realized_commission,
            realized_fee,
            realized_cost,
            realized_net_pnl,
            open_commission,
            open_fee,
            open_cost,
            r_calculated_trade_count: self.r_calculated_trade_count,
            r_unknown_trade_count: self.r_unknown_trade_count,
            r_not_calculable_trade_count: self.r_not_calculable_trade_count,
            total_r,
            average_r,
            missing_cost_trade_count: u64::try_from(self.missing_cost_trade_ids.len())
                .unwrap_or(u64::MAX),
            missing_fee_trade_count: u64::try_from(self.missing_fee_trade_ids.len())
                .unwrap_or(u64::MAX),
            missing_realized_cost_trade_count: u64::try_from(
                self.missing_realized_cost_trade_ids.len(),
            )
            .unwrap_or(u64::MAX),
            missing_open_cost_trade_count: u64::try_from(self.missing_open_cost_trade_ids.len())
                .unwrap_or(u64::MAX),
        })
    }
}

fn effective_realized_events(trade: &ReportTradeInput) -> Vec<ReportRealizedEvent> {
    if !trade.realized_events.is_empty() {
        return trade.realized_events.clone();
    }
    let has_realized_activity = !trade.exit_quantity.is_zero()
        || !trade.realized_gross_pnl.is_zero()
        || trade.realized_cost != MonetaryAmount::Known(Decimal::ZERO)
        || trade.realized_net_pnl != MonetaryAmount::Known(Decimal::ZERO);
    if !has_realized_activity {
        return Vec::new();
    }
    vec![ReportRealizedEvent {
        fill_id: trade.trade_id.clone(),
        sequence: None,
        leg_index: 0,
        timestamp_utc: trade.realization_timestamp(),
        realized_gross_pnl: normalize_decimal(trade.realized_gross_pnl),
        realized_commission: normalize_monetary(trade.realized_commission),
        realized_fee: normalize_monetary(trade.realized_fee),
        realized_cost: normalize_monetary(trade.realized_cost),
        realized_net_pnl: normalize_monetary(trade.realized_net_pnl),
        has_missing_fee: trade.realized_fee.is_unknown(),
        has_missing_cost: trade.has_missing_realized_cost(),
    }]
}

fn build_currency_report(
    currency: &str,
    trades: &[&ReportTradeInput],
) -> Result<CurrencyReport, LedgerError> {
    let mut summary_acc = MetricsAccumulator::new();
    let mut instrument_groups: BTreeMap<String, (BTreeSet<String>, MetricsAccumulator)> =
        BTreeMap::new();
    let mut tag_groups: BTreeMap<i64, (String, MetricsAccumulator)> = BTreeMap::new();
    let mut untagged_acc: Option<MetricsAccumulator> = None;
    let mut account_groups: BTreeMap<String, (String, ReportAccountKind, MetricsAccumulator)> =
        BTreeMap::new();
    let mut day_groups: BTreeMap<String, DayMetricsAccumulator> = BTreeMap::new();
    let mut has_multi_tag_overlap = false;
    let mut has_multi_day_trade_overlap = false;

    for &trade in trades {
        summary_acc.push(trade)?;

        // Instrument grouping
        let (contracts, inst_acc) = instrument_groups
            .entry(trade.instrument.clone())
            .or_insert_with(|| (BTreeSet::new(), MetricsAccumulator::new()));
        contracts.insert(trade.contract.clone());
        inst_acc.push(trade)?;

        // Tag grouping (deduplicated per trade)
        let mut dedup_tags: BTreeMap<i64, &str> = BTreeMap::new();
        for tag in &trade.tags {
            dedup_tags.entry(tag.tag_id).or_insert(tag.name.as_str());
        }
        if dedup_tags.len() > 1 {
            has_multi_tag_overlap = true;
        }
        if dedup_tags.is_empty() {
            untagged_acc
                .get_or_insert_with(MetricsAccumulator::new)
                .push(trade)?;
        } else {
            for (tag_id, tag_name) in dedup_tags {
                let (_, tag_acc) = tag_groups
                    .entry(tag_id)
                    .or_insert_with(|| (tag_name.to_string(), MetricsAccumulator::new()));
                tag_acc.push(trade)?;
            }
        }

        // Account grouping
        let display_name = if trade.account_display_name.trim().is_empty() {
            trade.account_id.clone()
        } else {
            trade.account_display_name.clone()
        };
        let (_, _, acc_group) = account_groups
            .entry(trade.account_id.clone())
            .or_insert_with(|| (display_name, trade.account_kind, MetricsAccumulator::new()));
        acc_group.push(trade)?;

        // UTC day grouping: realized P&L and costs are attributed to the exact
        // UTC day each exit execution realized them so multi-day partial exits
        // never rewrite earlier days when a trade closes.
        let events = effective_realized_events(trade);
        let mut touched_days = BTreeSet::new();
        let mut last_event_ts: Option<UtcTimestamp> = None;
        for event in &events {
            let event_day = event.timestamp_utc.utc_date_string();
            touched_days.insert(event_day.clone());
            last_event_ts = Some(match last_event_ts {
                Some(prev) if prev > event.timestamp_utc => prev,
                _ => event.timestamp_utc,
            });
            day_groups
                .entry(event_day)
                .or_insert_with(DayMetricsAccumulator::new)
                .push_realized_event(trade, event)?;
        }

        let lifecycle_day = match trade.status {
            TradeStatus::Closed => trade
                .closed_at
                .or(last_event_ts)
                .unwrap_or(trade.opened_at)
                .utc_date_string(),
            TradeStatus::Open => last_event_ts.unwrap_or(trade.opened_at).utc_date_string(),
        };
        touched_days.insert(lifecycle_day.clone());
        if touched_days.len() > 1 {
            has_multi_day_trade_overlap = true;
        }
        day_groups
            .entry(lifecycle_day)
            .or_insert_with(DayMetricsAccumulator::new)
            .push_trade_lifecycle(trade, !events.is_empty())?;
    }

    let summary = summary_acc.finish(currency)?;
    let realized_curve = build_realized_curve(currency, trades)?;

    let mut raw_instruments = Vec::with_capacity(instrument_groups.len());
    for (instrument, (contracts, acc)) in instrument_groups {
        raw_instruments.push((
            instrument,
            contracts.into_iter().collect::<Vec<_>>(),
            acc.finish(currency)?,
        ));
    }
    let inst_bars = compute_group_bars(
        raw_instruments.iter().map(|(_, _, m)| m),
        currency,
        "by_instrument_chart",
    )?;
    let by_instrument = raw_instruments
        .into_iter()
        .zip(inst_bars)
        .map(
            |((instrument, contracts, metrics), chart)| InstrumentReportRow {
                instrument,
                contracts,
                metrics,
                chart,
            },
        )
        .collect();

    let mut named_tags: Vec<(i64, String, ReportMetrics)> = Vec::with_capacity(tag_groups.len());
    for (tag_id, (tag_name, acc)) in tag_groups {
        named_tags.push((tag_id, tag_name, acc.finish(currency)?));
    }
    named_tags.sort_by(|lhs, rhs| {
        lhs.1
            .to_lowercase()
            .cmp(&rhs.1.to_lowercase())
            .then_with(|| lhs.0.cmp(&rhs.0))
    });
    let mut raw_tags: Vec<(Option<i64>, String, bool, ReportMetrics)> = named_tags
        .into_iter()
        .map(|(id, name, metrics)| (Some(id), name, false, metrics))
        .collect();
    if let Some(acc) = untagged_acc {
        raw_tags.push((None, "Untagged".to_string(), true, acc.finish(currency)?));
    }
    let tag_bars = compute_group_bars(
        raw_tags.iter().map(|(_, _, _, m)| m),
        currency,
        "by_tag_chart",
    )?;
    let by_tag = raw_tags
        .into_iter()
        .zip(tag_bars)
        .map(
            |((tag_id, tag_name, is_untagged, metrics), chart)| TagReportRow {
                tag_id,
                tag_name,
                is_untagged,
                metrics,
                chart,
            },
        )
        .collect();

    let mut raw_accounts = Vec::with_capacity(account_groups.len());
    for (account_id, (display_name, account_kind, acc)) in account_groups {
        raw_accounts.push((
            account_id,
            display_name,
            account_kind,
            acc.finish(currency)?,
        ));
    }
    let account_bars = compute_group_bars(
        raw_accounts.iter().map(|(_, _, _, m)| m),
        currency,
        "by_account_chart",
    )?;
    let by_account = raw_accounts
        .into_iter()
        .zip(account_bars)
        .map(
            |((account_id, display_name, account_kind, metrics), chart)| AccountReportRow {
                account_id,
                display_name,
                account_kind,
                is_simulation: account_kind.is_simulation(),
                metrics,
                chart,
            },
        )
        .collect();

    let mut raw_days = Vec::with_capacity(day_groups.len());
    for (day_utc, acc) in day_groups {
        raw_days.push((day_utc, acc.finish(currency)?));
    }
    let day_bars = compute_group_bars(raw_days.iter().map(|(_, m)| m), currency, "by_day_chart")?;
    let by_day = raw_days
        .into_iter()
        .zip(day_bars)
        .map(|((day_utc, metrics), chart)| DayReportRow {
            day_utc,
            metrics,
            chart,
        })
        .collect();

    Ok(CurrencyReport {
        currency: currency.to_string(),
        summary,
        realized_curve,
        by_instrument,
        by_tag,
        by_account,
        by_day,
        has_multi_tag_overlap,
        has_multi_day_trade_overlap,
    })
}

fn compare_opt_sequence(lhs: Option<u64>, rhs: Option<u64>) -> std::cmp::Ordering {
    match (lhs, rhs) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

fn build_realized_curve(
    currency: &str,
    trades: &[&ReportTradeInput],
) -> Result<RealizedResultCurve, LedgerError> {
    let mut realized_events: Vec<(&ReportTradeInput, ReportRealizedEvent)> = Vec::new();
    for &trade in trades {
        for event in effective_realized_events(trade) {
            realized_events.push((trade, event));
        }
    }

    if realized_events.is_empty() {
        return Ok(RealizedResultCurve {
            points: Vec::new(),
            min_value: Decimal::ZERO,
            max_value: Decimal::ZERO,
            zero_y_permille: 500,
            has_unknown_net_segment: false,
        });
    }

    realized_events.sort_by(|(lhs_trade, lhs_ev), (rhs_trade, rhs_ev)| {
        lhs_ev
            .timestamp_utc
            .cmp(&rhs_ev.timestamp_utc)
            .then_with(|| compare_opt_sequence(lhs_ev.sequence, rhs_ev.sequence))
            .then_with(|| lhs_ev.fill_id.cmp(&rhs_ev.fill_id))
            .then_with(|| lhs_trade.account_id.cmp(&rhs_trade.account_id))
            .then_with(|| lhs_trade.contract.cmp(&rhs_trade.contract))
            .then_with(|| lhs_trade.trade_id.cmp(&rhs_trade.trade_id))
            .then_with(|| lhs_ev.leg_index.cmp(&rhs_ev.leg_index))
    });

    struct PendingPoint<'a> {
        trade: &'a ReportTradeInput,
        event: ReportRealizedEvent,
        cum_gross: SignedRational,
        cum_cost: MonetaryAmount,
        cum_net: Option<SignedRational>,
        cum_gross_dec: Decimal,
        cum_net_amount: MonetaryAmount,
    }

    let mut cum_gross = SignedRational::zero();
    let mut cum_cost = ExactCostSum::zero();
    let mut cum_net = ExactSignedSum::zero();
    let mut min_val = SignedRational::zero();
    let mut max_val = SignedRational::zero();
    let mut has_unknown_net_segment = false;
    let mut pending = Vec::with_capacity(realized_events.len());

    for (trade, event) in realized_events {
        let overflow = |field: &'static str| LedgerError::ArithmeticOverflow {
            account_id: trade.account_id.clone(),
            contract: trade.contract.clone(),
            fill_id: event.fill_id.clone(),
            field,
        };

        let gross_rat = SignedRational::from_decimal(event.realized_gross_pnl)
            .ok_or_else(|| overflow("curve_realized_gross_pnl"))?;
        cum_gross = cum_gross
            .checked_add(&gross_rat)
            .ok_or_else(|| overflow("curve_cumulative_gross_pnl"))?;
        let cum_gross_dec = cum_gross
            .to_rounded_decimal()
            .ok_or_else(|| overflow("curve_cumulative_gross_pnl"))?;

        cum_cost
            .add_monetary(event.realized_cost)
            .ok_or_else(|| overflow("curve_cumulative_cost"))?;
        let cum_cost_amount = cum_cost
            .to_monetary_amount()
            .ok_or_else(|| overflow("curve_cumulative_cost"))?;

        cum_net
            .add_monetary(event.realized_net_pnl)
            .ok_or_else(|| overflow("curve_cumulative_net_pnl"))?;
        let cum_net_amount = cum_net
            .to_monetary_amount()
            .ok_or_else(|| overflow("curve_cumulative_net_pnl"))?;

        if cum_gross < min_val {
            min_val = cum_gross.clone();
        }
        if cum_gross > max_val {
            max_val = cum_gross.clone();
        }

        let cum_net_rat = match &cum_net {
            ExactSignedSum::Known(net_rat) => {
                if *net_rat < min_val {
                    min_val = net_rat.clone();
                }
                if *net_rat > max_val {
                    max_val = net_rat.clone();
                }
                Some(net_rat.clone())
            }
            ExactSignedSum::Unknown => {
                has_unknown_net_segment = true;
                None
            }
        };

        pending.push(PendingPoint {
            trade,
            event,
            cum_gross: cum_gross.clone(),
            cum_cost: cum_cost_amount,
            cum_net: cum_net_rat,
            cum_gross_dec,
            cum_net_amount,
        });
    }

    let curve_overflow = |field: &'static str| LedgerError::ArithmeticOverflow {
        account_id: String::new(),
        contract: currency.to_string(),
        fill_id: "realized_curve".to_string(),
        field,
    };

    let min_value = min_val
        .to_rounded_decimal()
        .ok_or_else(|| curve_overflow("curve_min_value"))?;
    let max_value = max_val
        .to_rounded_decimal()
        .ok_or_else(|| curve_overflow("curve_max_value"))?;
    let zero_y_permille = scale_y_permille(&SignedRational::zero(), &min_val, &max_val)
        .ok_or_else(|| curve_overflow("curve_zero_y_permille"))?;

    let total_points = u64::try_from(pending.len()).unwrap_or(u64::MAX);
    let mut points = Vec::with_capacity(pending.len());
    for (idx, item) in pending.into_iter().enumerate() {
        let point_index = u64::try_from(idx + 1).unwrap_or(u64::MAX);
        let x_permille = scale_index_permille(point_index, total_points)
            .ok_or_else(|| curve_overflow("curve_x_permille"))?;
        let gross_y_permille = scale_y_permille(&item.cum_gross, &min_val, &max_val)
            .ok_or_else(|| curve_overflow("curve_gross_y_permille"))?;
        let net_y_permille = match &item.cum_net {
            Some(net_rat) => Some(
                scale_y_permille(net_rat, &min_val, &max_val)
                    .ok_or_else(|| curve_overflow("curve_net_y_permille"))?,
            ),
            None => None,
        };

        points.push(RealizedCurvePoint {
            point_index,
            trade_id: item.trade.trade_id.clone(),
            fill_id: item.event.fill_id.clone(),
            account_id: item.trade.account_id.clone(),
            contract: item.trade.contract.clone(),
            instrument: item.trade.instrument.clone(),
            timestamp_utc: item.event.timestamp_utc,
            day_utc: item.event.timestamp_utc.utc_date_string(),
            trade_realized_gross_pnl: normalize_decimal(item.event.realized_gross_pnl),
            trade_realized_cost: normalize_monetary(item.event.realized_cost),
            trade_realized_net_pnl: normalize_monetary(item.event.realized_net_pnl),
            cumulative_realized_gross_pnl: item.cum_gross_dec,
            cumulative_realized_cost: item.cum_cost,
            cumulative_realized_net_pnl: item.cum_net_amount,
            has_missing_cost: item.event.has_missing_cost,
            x_permille,
            gross_y_permille,
            net_y_permille,
        });
    }

    Ok(RealizedResultCurve {
        points,
        min_value,
        max_value,
        zero_y_permille,
        has_unknown_net_segment,
    })
}

fn compute_group_bars<'a>(
    metrics_iter: impl Iterator<Item = &'a ReportMetrics> + Clone,
    currency: &str,
    field: &'static str,
) -> Result<Vec<GroupBarGeometry>, LedgerError> {
    let overflow = || LedgerError::ArithmeticOverflow {
        account_id: String::new(),
        contract: currency.to_string(),
        fill_id: "report".to_string(),
        field,
    };

    let mut max_abs = ExactRational::zero();
    for metrics in metrics_iter.clone() {
        let gross_abs = ExactRational::from_non_negative_decimal(metrics.realized_gross_pnl.abs())
            .ok_or_else(overflow)?;
        if gross_abs > max_abs {
            max_abs = gross_abs;
        }
        if let MonetaryAmount::Known(net) = metrics.realized_net_pnl {
            let net_abs =
                ExactRational::from_non_negative_decimal(net.abs()).ok_or_else(overflow)?;
            if net_abs > max_abs {
                max_abs = net_abs;
            }
        }
    }

    let mut bars = Vec::new();
    for metrics in metrics_iter {
        let gross_abs = ExactRational::from_non_negative_decimal(metrics.realized_gross_pnl.abs())
            .ok_or_else(overflow)?;
        let gross_magnitude_permille =
            scale_magnitude_permille(&gross_abs, &max_abs).ok_or_else(overflow)?;
        let net_magnitude_permille = match metrics.realized_net_pnl {
            MonetaryAmount::Known(net) => {
                let net_abs =
                    ExactRational::from_non_negative_decimal(net.abs()).ok_or_else(overflow)?;
                Some(scale_magnitude_permille(&net_abs, &max_abs).ok_or_else(overflow)?)
            }
            MonetaryAmount::Unknown => None,
        };
        bars.push(GroupBarGeometry {
            gross_magnitude_permille,
            net_magnitude_permille,
        });
    }
    Ok(bars)
}

fn scale_index_permille(point_index: u64, total_points: u64) -> Option<u32> {
    if total_points == 0 {
        return Some(0);
    }
    let num = ExactRational::from_u64(point_index)
        .checked_mul(&ExactRational::from_u64(PERMILLE_SCALE))?;
    let den = ExactRational::from_u64(total_points);
    let rounded = num.checked_div(&den)?.to_rounded_u32()?;
    Some(rounded.min(PERMILLE_SCALE as u32))
}

fn scale_y_permille(
    value: &SignedRational,
    min_val: &SignedRational,
    max_val: &SignedRational,
) -> Option<u32> {
    let span = max_val.checked_sub(min_val)?;
    if span.is_zero() {
        return Some((PERMILLE_SCALE / 2) as u32);
    }
    let dist_from_top = max_val.checked_sub(value)?;
    let scaled = dist_from_top
        .abs_magnitude()
        .checked_mul(&ExactRational::from_u64(PERMILLE_SCALE))?;
    let rounded = scaled.checked_div(span.abs_magnitude())?.to_rounded_u32()?;
    Some(rounded.min(PERMILLE_SCALE as u32))
}

fn scale_magnitude_permille(magnitude: &ExactRational, max_abs: &ExactRational) -> Option<u32> {
    if max_abs.is_zero() || magnitude.is_zero() {
        return Some(0);
    }
    let scaled = magnitude.checked_mul(&ExactRational::from_u64(PERMILLE_SCALE))?;
    let rounded = scaled.checked_div(max_abs)?.to_rounded_u32()?;
    Some(rounded.min(PERMILLE_SCALE as u32))
}

fn normalize_decimal(mut value: Decimal) -> Decimal {
    value = value.normalize();
    if value.is_zero() {
        value.set_sign_positive(true);
    }
    value
}

fn normalize_monetary(amount: MonetaryAmount) -> MonetaryAmount {
    match amount {
        MonetaryAmount::Known(v) => MonetaryAmount::Known(normalize_decimal(v)),
        MonetaryAmount::Unknown => MonetaryAmount::Unknown,
    }
}
