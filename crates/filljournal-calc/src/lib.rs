//! Pure position, trade, realized P&L, cost, and R calculation crate for FillJournal.
//!
//! This crate reconstructs open positions, trades, realized gross/net P&L,
//! proportionally allocated execution costs, R-multiples, and currency-separated
//! summaries from UTC execution fills using the weighted average price method
//! with base-10 [`Decimal`] values and exact arbitrary-precision rational
//! intermediates. It has no Tauri, database, network, or system-clock dependencies.
//!
//! # Intake Bounds and Capacity
//!
//! To prevent decimal overflow in realistic trading workloads while keeping
//! checked arithmetic as a strict backstop:
//! - Fractional scale: at most [`MAX_INPUT_SCALE`] (`10`) decimal places on all
//!   input quantities, prices, multipliers, commissions, fees, and initial risks
//! - Fill quantity: `0 < quantity <=` [`MAX_FILL_QUANTITY`] (`1e9`)
//! - Fill price: `0 < price <=` [`MAX_FILL_PRICE`] (`1e9`)
//! - Contract multiplier: [`MIN_CONTRACT_MULTIPLIER`] (`1e-6`) `<= multiplier <=`
//!   [`MAX_CONTRACT_MULTIPLIER`] (`1e5`)
//! - Optional commission, fee, and initial monetary risk: `0 <= value <=`
//!   [`MAX_FILL_COST`] / [`MAX_INITIAL_RISK`] (`1e12`)
//!
//! Worst-case single-fill notional is `1e9 * 1e9 * 1e5 = 1e23`. Because
//! `Decimal::MAX = 79_228_162_514_264_337_593_543_950_335` (`~7.9228e28`),
//! up to [`MAX_WORST_CASE_FILLS_BEFORE_NOTIONAL_OVERFLOW`] (`792_281`)
//! consecutive maximum-notional fills fit before reaching `Decimal::MAX`, and
//! up to `7_922_816_251` maximum-quantity fills with 10 fractional digits fit
//! losslessly in exact `Decimal` quantities.

mod engine;
mod rational;
mod report;
mod timestamp;
mod types;

use std::fmt;

use serde::{Deserialize, Serialize};

pub use engine::{calculate_positions_and_trades, calculate_positions_and_trades_with_risks};
pub use report::{
    calculate_trade_report, extract_realized_events_from_legs, AccountReportRow, CurrencyReport,
    DayReportRow, GroupBarGeometry, InstrumentReportRow, RealizedCurvePoint, RealizedResultCurve,
    ReportAccountKind, ReportAccountScope, ReportLegInput, ReportMetrics, ReportOptions,
    ReportRealizedEvent, ReportSection, ReportTag, ReportTradeInput, TagReportRow, TradeReport,
    WinRate,
};
pub use rust_decimal::Decimal;
pub use timestamp::{TimestampError, UtcTimestamp};
pub use types::{
    parse_contract_multiplier, parse_exact_input_decimal, parse_fill_cost, parse_fill_price,
    parse_fill_quantity, parse_initial_risk, AccountCurrencySummary, CalculationOutput,
    ContractSpec, CurrencySummary, DecimalParseError, Fill, FillSortKey, LedgerError, LegRole,
    MonetaryAmount, Position, PositionKey, PositionSide, RMultiple, Side, Trade, TradeLeg,
    TradeRisk, TradeStatus, MAX_CONTRACT_MULTIPLIER, MAX_FILL_COST, MAX_FILL_PRICE,
    MAX_FILL_QUANTITY, MAX_INITIAL_RISK, MAX_INPUT_SCALE,
    MAX_WORST_CASE_FILLS_BEFORE_NOTIONAL_OVERFLOW, MIN_CONTRACT_MULTIPLIER,
};

/// Input values in integer minor currency units (for example, cents) for a
/// synthetic fill calculation used to verify workspace wiring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FillInput {
    pub gross_pnl_cents: i64,
    pub commission_cents: i64,
    pub fees_cents: i64,
}

/// Summary produced from a [`FillInput`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FillSummary {
    pub gross_pnl_cents: i64,
    pub total_costs_cents: i64,
    pub net_pnl_cents: i64,
}

/// Errors returned by placeholder calculation helpers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalcError {
    NegativeCost,
    Overflow,
}

impl fmt::Display for CalcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NegativeCost => write!(f, "commission and fees must be non-negative"),
            Self::Overflow => write!(f, "integer overflow during calculation"),
        }
    }
}

impl std::error::Error for CalcError {}

/// Returns a short readiness string for the calculation crate placeholder.
pub fn engine_status() -> &'static str {
    "filljournal-calc placeholder ready"
}

/// Computes total execution costs and net P&L in integer minor currency units.
pub fn summarize_fill(input: FillInput) -> Result<FillSummary, CalcError> {
    if input.commission_cents < 0 || input.fees_cents < 0 {
        return Err(CalcError::NegativeCost);
    }

    let total_costs_cents = input
        .commission_cents
        .checked_add(input.fees_cents)
        .ok_or(CalcError::Overflow)?;

    let net_pnl_cents = input
        .gross_pnl_cents
        .checked_sub(total_costs_cents)
        .ok_or(CalcError::Overflow)?;

    Ok(FillSummary {
        gross_pnl_cents: input.gross_pnl_cents,
        total_costs_cents,
        net_pnl_cents,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarizes_profitable_fill() {
        let summary = summarize_fill(FillInput {
            gross_pnl_cents: 12_500,
            commission_cents: 450,
            fees_cents: 125,
        })
        .expect("calculation should succeed");

        assert_eq!(
            summary,
            FillSummary {
                gross_pnl_cents: 12_500,
                total_costs_cents: 575,
                net_pnl_cents: 11_925,
            }
        );
    }

    #[test]
    fn summarizes_losing_fill() {
        let summary = summarize_fill(FillInput {
            gross_pnl_cents: -5_000,
            commission_cents: 200,
            fees_cents: 50,
        })
        .expect("calculation should succeed");

        assert_eq!(summary.total_costs_cents, 250);
        assert_eq!(summary.net_pnl_cents, -5_250);
    }

    #[test]
    fn rejects_negative_costs() {
        let err = summarize_fill(FillInput {
            gross_pnl_cents: 1_000,
            commission_cents: -1,
            fees_cents: 0,
        })
        .expect_err("negative commission must be rejected");

        assert_eq!(err, CalcError::NegativeCost);
    }

    #[test]
    fn rejects_integer_overflow() {
        let err = summarize_fill(FillInput {
            gross_pnl_cents: i64::MIN,
            commission_cents: 1,
            fees_cents: 0,
        })
        .expect_err("overflow must be rejected");

        assert_eq!(err, CalcError::Overflow);
    }

    #[test]
    fn reports_engine_status() {
        assert_eq!(engine_status(), "filljournal-calc placeholder ready");
    }
}
