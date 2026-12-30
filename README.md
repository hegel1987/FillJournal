# FillJournal

FillJournal is an early scaffold of a local-first desktop trading journal.

## Status

This repository currently contains only the initial v0.1 application scaffold:

- **Target platform (v0.1):** Windows desktop only.
- **Backend:** Rust workspace with an isolated pure calculation crate (`crates/filljournal-calc`), a deterministic synthetic demo data generator (`crates/filljournal-demo`), and a Tauri 2 desktop shell (`src-tauri`).
- **Frontend:** React + TypeScript application bundled with Vite (`src/`).
- **Transport:** Direct Tauri IPC (`@tauri-apps/api/core`) between the UI and Rust commands—no local HTTP server.

## Repository Structure

```text
.
├── crates/
│   ├── filljournal-calc/   # Pure position and trade calculation crate and golden tests
│   └── filljournal-demo/   # Seeded deterministic synthetic demo data generator
├── src-tauri/              # Tauri 2 desktop application and IPC commands
├── src/                    # React + TypeScript UI and Vitest tests
└── .github/workflows/      # Windows CI workflow
```

## Development

### Prerequisites

- Rust toolchain (stable)
- Node.js 22+ and npm
- On Windows: Microsoft Visual Studio C++ Build Tools and WebView2 Runtime (preinstalled on modern Windows)

### Common Commands

```bash
# Install frontend dependencies
npm ci

# Run frontend unit tests
npm test

# Type-check and build the frontend bundle
npm run build

# Run Rust workspace unit tests
cargo test --workspace

# Launch the Tauri 2 desktop window in development mode
npm run tauri dev
```

## Calculation Crate

The `filljournal-calc` crate turns UTC execution fills into open positions, trades, realized gross/net P&L, proportionally allocated costs, R-multiples, and currency-separated summaries using the weighted average price method with base-10 `Decimal` arithmetic (`rust_decimal`), exact rational intermediates, and no Tauri, database, network, or system-clock dependencies:

- **Account + contract grouping:** Fills are grouped strictly by `(account_id, contract)`. Separate accounts trading the same instrument always remain separate (no copy-trading merge).
- **Lifecycle coverage:** Handles long and short positions, scale-in additions, partial closes, full closes, single-fill reversals (long to short and short to long), multiple instruments, and contract multipliers.
- **Realized P&L & cost allocation:** Computes realized gross P&L from exact running weighted-average entry prices and contract multipliers, allocates execution costs proportionally to matched quantities (including across partial closes and single-fill reversals), and computes realized net P&L (`realized_gross_pnl - realized_cost`) inside the same calculation core (never duplicated in the UI).
- **Missing-cost `"unknown"` state:** Omitted cost components (`commission: None` or `fee: None`) are never coerced to zero. They remain explicitly visible as `MonetaryAmount::Unknown` (`"state": "unknown"`) on affected legs, trades, positions, and summaries, propagating to any realized cost, realized net P&L, and R that depend on them.
- **R-multiple calculation:** Computes `R = realized_net_pnl / initial_risk` only when a strictly positive initial monetary risk is provided for a trade with realized exits. Missing or zero risk produces `RMultiple::NotCalculable` (`"state": "notCalculable"`), never zero and never an error; missing cost with positive risk produces `RMultiple::Unknown`.
- **Strict currency separation:** Every contract and trade risk carries a canonical uppercase ASCII currency code, and `currency_summaries` / `account_currency_summaries` keep all realized P&L, cost, and R totals strictly separate by currency.
- **Deterministic UTC ordering:** Timestamps are parsed and stored in UTC. Fills sharing the same timestamp are ordered by optional `sequence` (`Some(n)` ascending before `None`), then `fill_id` ascending. Permutations of fills with unique sort keys produce identical results.
- **Documented intake bounds, exact parsing, & checked arithmetic:** Input quantities and prices must satisfy `0 < value <= 1e9` (`MAX_FILL_QUANTITY`, `MAX_FILL_PRICE`), contract multipliers must satisfy `1e-6 <= multiplier <= 1e5` (`MIN_CONTRACT_MULTIPLIER`..=`MAX_CONTRACT_MULTIPLIER`), optional commissions, fees, and initial monetary risks must satisfy `0 <= value <= 1e12` (`MAX_FILL_COST`, `MAX_INITIAL_RISK`), and all inputs have scale `<= 10` decimal places (`MAX_INPUT_SCALE`). Worst-case single-fill notional is `1e9 * 1e9 * 1e5 = 1e23`, so up to `792,281` consecutive max-notional fills fit before `Decimal::MAX` (`~7.9228e28`). String parsing and JSON deserialization use `Decimal::from_str_exact` and reject over-scale or out-of-bounds values before rounding; exact rational intermediates round to the nearest representable `Decimal` (round-half-even on ties), and checked arithmetic attributes any overflow immediately to the offending fill and field without saturation.

```bash
# Run unit and hand-calculated golden tests for the calculation crate
cargo test -p filljournal-calc

# Inspect the pure calculation crate dependency tree
cargo tree -p filljournal-calc
```

## Synthetic Demo Data

The `filljournal-demo` workspace crate generates completely invented, reproducible synthetic demo datasets for accounts `DEMO-A`, `DEMO-B`, and `PAPER-A` across fictional instruments (`SYN-IDX`, `SYN-TEC`, `SYN-MET`, `SYN-EQ`). Every generated dataset covers partial fills, position reversals, and missing fees using a fixed UTC starting timestamp (`2026-01-05T14:30:00Z`), deterministic ordering, and LF line endings so the same seed always produces byte-identical output across platforms (including Windows).

```bash
# Generate pretty-printed JSON to stdout using the default seed (20260105)
cargo run -p filljournal-demo

# Generate with a custom seed and write to a file
cargo run -p filljournal-demo -- --seed 42 --output demo.json

# Generate flat CSV output with a custom seed
cargo run -p filljournal-demo -- --seed 42 --format csv --output demo.csv
```

## License

Licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
