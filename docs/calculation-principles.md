# Calculation Principles

Every position, trade, realized P&L, allocated execution cost, R-multiple, and report metric in FillJournal is calculated in a single isolated Rust crate (`crates/filljournal-calc`). The UI never runs parallel financial arithmetic; it renders Rust-calculated strings verbatim.

## Single Source of Truth & Determinism

- **Isolated engine:** `filljournal-calc` has zero dependencies on Tauri, SQLite, network I/O, or the system clock.
- **Strict account & contract separation:** Fills are grouped strictly by `(account_id, contract)`. Separate accounts trading the exact same contract never merge (no copy-trading aggregation across accounts).
- **Deterministic UTC ordering:** Fills within each `(account_id, contract)` stream are ordered by:
  1. `timestamp_utc` ascending (UTC)
  2. Optional `sequence` (`Some(n)` ascending before `None`)
  3. `fill_id` ascending

  Any input permutation of fills with unique sort keys produces identical positions, trades, P&L, costs, and reports.

## Position & Trade Lifecycle (Weighted-Average Method)

FillJournal tracks each `(account_id, contract)` position using the **running weighted-average entry price** method:

- **Open (`open`):** A fill on a flat position opens a new `long` (buy) or `short` (sell) trade.
- **Scale-in (`add`):** A fill in the same direction increases open quantity and updates the weighted-average entry price exactly:
  ```text
  new_avg_entry = (open_qty * old_avg_entry + add_qty * add_price) / (open_qty + add_qty)
  ```
- **Partial close (`partialClose`):** A fill in the opposite direction with quantity smaller than the open position realizes P&L on the matched exit quantity while keeping the remaining open quantity at the exact same running weighted-average entry price.
- **Full close (`close`):** A fill in the opposite direction matching the exact open quantity closes the trade (`status = "closed"`).
- **Single-fill reversal (`reversalClose` + `reversalOpen`):** A fill in the opposite direction whose quantity exceeds the open position is split deterministically into two legs:
  1. `reversalClose` for the exact prior open quantity, closing the existing trade.
  2. `reversalOpen` for the remaining quantity, opening a brand-new trade in the opposite direction at that fill's price.

## Realized P&L & Proportional Cost Allocation

For every closing leg (`partialClose`, `close`, or `reversalClose`) matching `matched_qty` against the running weighted-average entry price `avg_entry` on a contract with multiplier `M`:

- **Long trade:**
  ```text
  realized_gross_pnl = (exit_price - avg_entry) * matched_qty * M
  ```
- **Short trade:**
  ```text
  realized_gross_pnl = (avg_entry - exit_price) * matched_qty * M
  ```
- **Proportional cost allocation:**
  - When an execution is split across a reversal (`reversalClose` + `reversalOpen`), its commission and fee are allocated proportionally by leg quantity (`leg_qty / fill_qty`).
  - When an open position is reduced partially, entry commissions and entry fees carried on the open position are released proportionally (`matched_qty / open_qty_before`), keeping the remaining carrying cost on the open position.
- **Realized net P&L:**
  ```text
  realized_cost    = realized_commission + realized_fee
  realized_net_pnl = realized_gross_pnl - realized_cost
  ```

## Exact Base-10 Arithmetic & Storage

- **No floating-point money:** Calculations use base-10 `Decimal` (`rust_decimal`) and exact arbitrary-precision rational intermediates (preventing intermediate rounding drift across partial closes and multi-fill weighted averages). Final `Decimal` results round to the nearest representable value using round-half-even on exact ties.
- **Exact `TEXT` SQLite storage:** Every quantity, price, multiplier, tick size, commission, fee, P&L, initial risk, and R-multiple is persisted in SQLite `STRICT` tables as an exact base-10 `TEXT` string—never `REAL`.
- **Documented intake bounds & checked arithmetic:**
  - Fill quantity and price: `0 < value <= 1e9`
  - Contract multiplier: `1e-6 <= multiplier <= 1e5`
  - Optional commission, fee, and initial risk: `0 <= value <= 1e12`
  - Maximum input decimal scale: `10` fractional digits
  - All operations use checked arithmetic; any overflow immediately fails with a structured error attributing the offending fill and field rather than saturating or wrapping silently.

## Missing-Cost `Unknown` Propagation

FillJournal never treats missing data as zero:

- If any fill contributing to a trade omits its `commission` or `fee` (`None` / SQL `NULL`), that missing component is represented explicitly as `MonetaryAmount::Unknown` (`"state": "unknown"`).
- `Unknown` propagates deterministically to every derived figure that depends on the missing component:
  - `realizedCommission` / `realizedFee` -> `realizedCost` -> `realizedNetPnl`
  - `openCommission` / `openFee` -> `openCost`
  - Closed-trade `winRate` (a trade with unknown net P&L has an unknown net outcome)
  - Trade and summary `rMultiple` / `averageR` / `totalR`
  - Cumulative net P&L curve segments from the first missing-cost realization onward (while cumulative gross P&L continues plotting cleanly)

## R-Multiple & Stable Trade Identity

When a user supplies an initial monetary risk (`initial_risk`) for a trade:

```text
R = realized_net_pnl / initial_risk
```

R-multiple has three explicit states:

| State | Meaning |
| --- | --- |
| `Calculated(value)` | Trade has realized exits, strictly positive `initial_risk > 0`, and known `realized_net_pnl` |
| `NotCalculable` | No positive initial risk is set, or the trade has no realized exits yet (never coerced to `0R`) |
| `Unknown` | Positive initial risk is set, but missing execution costs make `realized_net_pnl` unknown |

### Trade Identity Anchoring

Stored initial risks, tags, and trade notes are anchored to the trade's opening execution (`(account_id, contract, opening_fill_id)`) and verified against its canonical `TradeIdentity` (`accountId`, `contract`, `openingFillId`, `openingSide`, `openingRole`, `openingQuantity`, `currency`)—never to mutable positional trade numbering.

- Routine recalculations, instrument multiplier updates, and unrelated batch undos preserve all valid risks, tags, and notes automatically.
- If undoing an earlier batch materially changes how a trade opened (for example, turning a `reversalOpen` into a regular `open` with a different opening quantity), stored risk is marked invalidated rather than silently applied to a different trade, and stale UI writes are rejected with `TRADE_IDENTITY_MISMATCH`.

## Reporting Rules

- **Strict currency isolation:** Every contract carries an uppercase ASCII currency code (`USD`, `EUR`, etc.). Summaries, charts, and group tables keep currencies strictly separate and never add different currencies together without FX conversion.
- **Simulation vs. live separation:** Accounts with `accountKind` in `sim`, `demo`, or `paper` are reported in a separate **Simulation Accounts** section from `live` / `other` accounts by default (`separateSimulationAccounts: true`), with an explicit UI toggle when you want a combined view.
- **Trade Log parity:** Reports execute over the exact same SQLite read-only snapshot predicate as `v1_query_trades`, guaranteeing that report counts and totals match the Trade Log for identical filters.
- **Four grouping dimensions:** Results group by root instrument, trade tag (including an explicit `Untagged` bucket when untagged trades match), account, and UTC realization day (`YYYY-MM-DD`, attributing partial exits to each exit's UTC day).
