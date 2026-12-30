use std::fmt;

use serde::{Deserialize, Serialize};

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
