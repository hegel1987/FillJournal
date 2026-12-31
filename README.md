# FillJournal

FillJournal is a local-first desktop trading journal built with Rust, SQLite (WAL), Tauri 2, and React + TypeScript. It turns execution fills or completed trade CSVs into exact weighted-average positions, trades, realized gross/net P&L, proportionally allocated costs, R-multiples, annotated trade reviews, performance reports, and verified backups—all strictly on your local machine.

> **Target platform (v0.1):** Windows desktop (64-bit). All Rust workspace and frontend checks also run on Linux for development.

## Key Features

- **Separate Demo Mode:** Try FillJournal immediately with deterministic synthetic trades (`DEMO-A`, `DEMO-B`, `PAPER-A` and fictional instruments `SYN-IDX`, `SYN-TEC`, `SYN-MET`, `SYN-EQ`) inside an isolated `<app_data_dir>/demo/` database. Exiting, resetting, or removing Demo Data never deletes or modifies your personal journal or backups.
- **Exact Rust Calculation Core (`filljournal-calc`):** Pure base-10 `Decimal` + exact rational calculation engine with strict `(account_id, contract)` separation, single-fill reversals, proportional cost allocation, explicit missing-cost `Unknown` propagation, and currency isolation—never duplicated in the UI.
- **Guided CSV Import (`filljournal-import`):** Built-in ISO, European, and completed-trade declarative JSON mappings, visual column mapping editor, interactive timezone & DST prompts, per-account duplicate detection, strictly read-only preview (`PRAGMA query_only = ON`), atomic SHA-256-fingerprinted confirmation, and batch-scoped undo.
- **Trade Log, Trade Detail, Tags & Safe Notes:** Paginated trade log with exact base-10 decimal sorting, stable opening-fill `TradeIdentity` anchoring for initial risks, reusable tags, and XSS-hardened trade notes (React-escaped plain text default plus pure-React Safe Markdown under a strict CSP).
- **Performance Reports & Charts:** Rust-calculated summary metrics, realized result curves, and grouped P&L bar charts by instrument, tag, account, and UTC day, separating simulation accounts (`sim`, `demo`, `paper`) from live accounts by default and matching Trade Log filters verbatim.
- **WAL-Safe Backup, Checked Restore & Safe CSV Export:** Online SQLite WAL backups with schema version preservation, automatic pre-upgrade and pre-restore safety snapshots, full integrity/schema/`application_id` verification before restore, and OWASP formula-neutralized CSV export.

## Screenshots (Synthetic Demo Data Only)

All screenshots below were captured from FillJournal's isolated **Demo Mode** (`seed 20260105`, synthetic accounts `DEMO-A`, `DEMO-B`, `PAPER-A` and fictional instruments only) with image metadata stripped.

### Demo Mode & Trade Log

![FillJournal Demo Mode banner and Trade Log showing synthetic accounts DEMO-A, DEMO-B, and PAPER-A](docs/screenshots/demo-trade-log.png)

### Trade Detail, Tags & Safe Markdown Note

![FillJournal Trade Detail view from Demo Mode showing exact Rust P&L, allocated costs, initial risk, R-multiple, tags, safe Markdown note, and execution legs](docs/screenshots/demo-trade-detail.png)

### Performance Reports & Charts

![FillJournal Performance Reports from Demo Mode showing Simulation Accounts summary, Realized Result Curve, and Instrument Realized Result bar chart](docs/screenshots/demo-reports.png)

### Read-Only CSV Import Preview

![FillJournal CSV Import read-only preview in Demo Mode showing duplicate detection, missing-fee Unknown preservation, and simulated post-import impact](docs/screenshots/demo-csv-import.png)

### Backup, Restore & Safe CSV Export

![FillJournal Backup, Restore, and Safe CSV Export section in Demo Mode showing a managed Schema v4 WAL backup and safe CSV export summary](docs/screenshots/demo-backup-export.png)

## Documentation

- [Installation & Getting Started](docs/installation.md) — Windows installers (NSIS/MSI), SHA-256 verification, building from source, Demo Mode walkthrough, and local directory layout
- [CSV Import Format & Column Mapping](docs/csv-format.md) — built-in presets, execution vs. completed-trade CSV examples, exact decimal parsing, time zones & DST prompts, duplicate detection, and undo
- [Calculation Principles](docs/calculation-principles.md) — weighted-average position lifecycle, P&L & cost allocation formulas, exact `TEXT` decimal storage, missing-cost `Unknown` propagation, R-multiples, and report rules
- [Privacy, Local Storage & Security Model](docs/privacy.md) — offline local-first architecture, `PRAGMA application_id` database protection, Demo Mode isolation, strict CSP, XSS-safe notes, and backup/export safeguards
- [CHANGELOG](CHANGELOG.md) — version history and `v0.1.0` summary
- [v0.1.0 Release Notes Draft](docs/release-notes-v0.1.0.md) — Windows package summary, verification steps, and known limitations for `v0.1.0`

## Quick Start for Developers

### Prerequisites

- Rust toolchain (stable: `cargo`, `rustc`, `rustfmt`, `clippy`)
- Node.js 22+ and `npm`
- On Windows: Microsoft Visual Studio C++ Build Tools and WebView2 Runtime

### Common Commands

```bash
# Install frontend dependencies
npm ci

# Launch the Tauri 2 desktop app in development mode
npm run tauri dev

# Run frontend lint checks (including raw HTML sink prohibitions)
npm run lint

# Run frontend unit and UI workflow tests
npm test

# Type-check and build the frontend bundle
npm run build

# Run Rust formatting, clippy, and all workspace tests
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Run the full-chain end-to-end test (import -> trade log -> tag -> note -> report -> backup/restore -> demo isolation)
cargo test -p filljournal --test full_chain_e2e -- --nocapture
```

## Repository Structure

```text
.
├── crates/
│   ├── filljournal-calc/    # Pure position, trade, P&L, cost, R, and report calculation crate
│   ├── filljournal-import/  # Common importer trait, declarative JSON mappings, and read-only CSV preview
│   ├── filljournal-storage/ # Local SQLite WAL storage, migrations, queries, backups, export, and Demo Mode
│   └── filljournal-demo/    # Deterministic seeded synthetic demo dataset generator
├── docs/                    # English user & developer guides, v0.1.0 release notes draft, and metadata-free demo screenshots
├── scripts/                 # Windows installer checksum and clean-environment startup verifier
├── src-tauri/               # Tauri 2 desktop shell, Windows installer config, versioned v1 IPC commands, and full-chain E2E test
├── src/                     # React + TypeScript UI and Vitest test suite
├── CHANGELOG.md             # Project changelog
└── .github/workflows/       # Windows CI verification, gitleaks secret scan, and build-only Windows package workflow
```

## License

Licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
