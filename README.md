# FillJournal

FillJournal is an early scaffold of a local-first desktop trading journal.

## Status

FillJournal is an early local-first desktop trading journal:

- **Target platform (v0.1):** Windows desktop only.
- **Backend:** Rust workspace with an isolated pure calculation crate (`crates/filljournal-calc`), a common importer and CSV preview crate (`crates/filljournal-import`), a local SQLite storage and account management crate (`crates/filljournal-storage`), a deterministic synthetic demo data generator (`crates/filljournal-demo`), and a Tauri 2 desktop shell (`src-tauri`).
- **Frontend:** React + TypeScript application bundled with Vite (`src/`).
- **Transport:** Versioned direct Tauri IPC (`v1_*` commands over `@tauri-apps/api/core`) between the UI and Rust commands—no local HTTP server.

## Repository Structure

```text
.
├── crates/
│   ├── filljournal-calc/    # Pure position, trade, P&L, cost, and R calculation crate
│   ├── filljournal-import/  # Common importer trait, declarative JSON mappings, and read-only CSV preview
│   ├── filljournal-storage/ # Reduced local SQLite WAL storage, migrations, accounts, mappings, and recalculation
│   └── filljournal-demo/    # Seeded deterministic synthetic demo data generator
├── src-tauri/               # Tauri 2 desktop application and versioned v1 IPC commands
├── src/                     # React + TypeScript UI and Vitest tests
└── .github/workflows/       # Windows CI workflow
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

# Run frontend lint checks (forbidding raw HTML sinks)
npm run lint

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

## Local SQLite Storage & Account Management

The `filljournal-storage` workspace crate provides local SQLite persistence for accounts, instruments, execution fills, trade initial risks, and recalculated trades/positions:

- **Dedicated OS app-data database:** On first launch, the Tauri desktop app initializes an empty `filljournal.sqlite3` database strictly inside the operating system's application data directory (`app.path().app_data_dir()`). FillJournal never opens, reads, or writes external or unrelated databases.
- **WAL, foreign keys, & `STRICT` schema:** Every connection enables and verifies `PRAGMA journal_mode = WAL`, `PRAGMA foreign_keys = ON`, and `PRAGMA synchronous = FULL` over `STRICT` tables (`schema_migrations`, `accounts`, `instruments`, `fills`, `trade_risks`, `trades`, `trade_legs`, `positions`, `import_mappings`, `import_batches`, `import_batch_accounts`, `tags`, `trade_tags`, `trade_notes`).
- **Exact `TEXT` decimal storage:** Every quantity, price, multiplier, tick size, commission, fee, P&L, initial risk, and R-multiple is stored as an exact base-10 string in a `TEXT` column—never `REAL`. Missing commissions and fees remain SQL `NULL` and propagate as `MonetaryAmount::Unknown`.
- **Safe, idempotent, versioned migrations:** Forward-only migrations run atomically inside `BEGIN IMMEDIATE` transactions with SHA-256 checksums and `PRAGMA user_version` tracking. Failed migrations roll back completely without corrupting the database. Existing files are inspected strictly in `SQLITE_OPEN_READ_ONLY` mode before opening read-write so databases with a newer schema version or unrelated SQLite files are never modified or overwritten.
- **Account separation & calculation delegation:** Accounts remain strictly separated (`accounts`, per-account recalculation, and `UNIQUE (account_id, contract, fill_id)`). All trade, position, P&L, cost allocation, R-multiple, and summary recalculations delegate exclusively to `filljournal-calc` with no parallel calculation in the UI.
- **Versioned Tauri IPC (`v1_*`):** `src-tauri` exposes versioned `v1_*` commands returning `{ apiVersion, schemaVersion, data }` envelopes and structured `{ apiVersion, code, message }` errors.

```bash
# Run migration and temporary-database integration tests
cargo test -p filljournal-storage
```

## CSV Parsing, Import Preview, Confirmation, & Undo

The `filljournal-import` and `filljournal-storage` workspace crates implement a common Rust `Importer` trait, declarative JSON column mapping profiles, strictly read-only CSV import preview, and atomic import confirmation and undo:

- **Declarative JSON column mappings:** Built-in presets (`generic-executions-iso`, `generic-executions-eu`, `generic-completed-trades`) ship as declarative `.json` profiles alongside user-saved JSON mappings stored in SQLite's `import_mappings` table (schema v2).
- **Execution & completed trade rows:** Supports both direct execution-fill rows and completed round-trip trade rows converted into deterministic opening and closing execution fills with exact base-10 cost conservation.
- **Delimiters, decimals, dates, & time zones:** Configurable delimiters (`,`, `;`, `\t`, etc.), dot or comma decimal separators with strict thousands grouping, exact `filljournal-calc` base-10 parsing (never `REAL`/`f64`), separate or combined date/time columns, and IANA time zones.
- **Interactive timezone & DST prompts:** Missing time zones on naive timestamps, ambiguous timezone abbreviations (`CST`, `EST`, `IST`, etc.), DST fall-back folds, and DST spring-forward gaps are never guessed silently—preview surfaces structured questions with exact line numbers and UTC candidates for user resolution.
- **Per-account duplicate detection & file size limit:** Duplicates are detected strictly per `(account_id, contract, fill_id)` against both existing database fills and earlier rows in the same CSV; the same identifier on two different accounts is never treated as a duplicate. File size limits (default `10 MiB`) are enforced with bounded reads before allocating input buffers.
- **Strictly read-only preview:** Preview enforces `PRAGMA query_only = ON` inside a consistent read snapshot in SQLite (and supports strictly read-only database opens gated by Phase 7 `PRAGMA application_id` identification), reports every invalid row with its exact 1-based physical CSV line number, delegates optional post-import P&L simulation exclusively to `filljournal-calc`, and never writes to the database.
- **Atomic import confirmation (schema v3):** Confirmation re-runs the exact same Phase 8 preview decision logic inside a single `BEGIN IMMEDIATE` transaction, verifies via deterministic SHA-256 fingerprints that neither the database state nor the CSV input/decision changed between preview and confirmation, and saves the `import_batches` record, executions, and `filljournal-calc` recalculation together atomically. Re-importing the same file adds zero executions, and any failure rolls back completely with zero partial rows.
- **Batch-scoped undo:** Undoing a committed import batch runs in one `BEGIN IMMEDIATE` transaction that removes only that batch's executions, preserves manual fills and fills from all other batches, recalculates affected accounts via `filljournal-calc` to restore the previous calculation state, and marks the batch `undone`.

```bash
# Run synthetic CSV preview, confirmation, and undo tests
cargo test -p filljournal-import
cargo test -p filljournal-storage --test csv_import_preview_contract
cargo test -p filljournal-storage --test import_confirmation_and_undo
```

## Trade Log, Trade Detail, & Management UI

The React + TypeScript UI (`src/`) connects directly to Rust over versioned Tauri IPC (`v1_*` commands) with zero parallel P&L, cost, or R calculations in the browser:

- **Paginated trade log (`v1_query_trades`):** Queries persisted recalculated trades in strictly read-only SQLite snapshots with server-side pagination, exact base-10 `Decimal` sorting (never `REAL` or string lexicographical sorting, placing `Unknown` and `NotCalculable` entries last), and filtering by account, instrument/contract (matching both exact contract symbol and root instrument), trade status, and inclusive UTC date bounds. Trades from different accounts always appear as separate rows and are never merged.
- **Trade detail view (`v1_get_trade_by_identity` / `v1_get_trade_by_anchor` / `v1_get_trade`):** Binds the inspected trade, its unsaved risk draft, and Rust-side risk saves/clears (`v1_set_trade_risk`, `v1_delete_trade_risk`) to the canonical `TradeIdentity` (`accountId`, `contract`, `openingFillId`, `openingSide`, `openingRole`, `openingQuantity`, `currency`)—the exact same identity used by stored-risk matching during recalculation. Positional renumbering or material opening changes (such as a reversal open changing into a regular open after batch undo) are enforced atomically inside SQLite transactions (`TRADE_IDENTITY_MISMATCH`) and invalidate stale UI drafts. Displays the trade's complete execution legs, realized gross/net P&L, proportionally allocated commissions and fees, open carrying costs, missing-cost `Unknown` states, and R-multiple verbatim from `filljournal-calc`, with atomic Rust recalculation when setting or clearing initial risk.
- **Account & instrument management:** Supports creating, editing, archiving/unarchiving, and deleting accounts alongside creating, editing, and deleting instrument specifications with exact base-10 `TEXT` decimal multipliers and tick sizes. Any instrument update changing calculation inputs (`multiplier`, `currency`, or `root_symbol`) atomically recalculates affected accounts inside the same SQLite transaction.

## CSV Import UI

The guided CSV Import workflow (`src/components/CsvImportSection.tsx`, `src/components/CsvColumnMappingEditor.tsx`, and `src/components/ImportHistorySection.tsx`) enables importing a CSV file entirely through the UI on top of the Phase 8 read-only preview, Phase 9 atomic confirmation and undo, and Phase 10 trade log:

- **File selection & bounded column inspection (`v1_inspect_csv_source`):** Supports file picker and drag-and-drop selection with upfront size checks (`10 MiB` default), raw invalid UTF-8 byte preservation (never replacing bytes with `U+FFFD`), and strictly read-only Rust header/sample inspection that rejects arbitrary filesystem paths (`CsvPreviewSource` inline text/bytes only) and suggests delimiter switches when needed.
- **Target account & visual column mapping builder:** Lets the user select a target fallback account (and optional default contract), visually map execution or completed-trade columns (including separate date/time columns, headerless index columns, delimiters, decimal/thousands separators, timestamp formats, and timezone policies) synced two-way with declarative JSON, and save/delete reusable mappings in SQLite (`v1_save_import_mapping`, `v1_delete_import_mapping`).
- **Read-only preview with errors, duplicates, & timezone/DST prompts:** Displays Rust-computed row/execution counters, warnings, missing account/instrument prerequisites, interactive timezone and DST prompts, per-account impact cards, filterable invalid rows (with exact physical line numbers) and preview executions (highlighting `New`, `Duplicate (in database)`, `Duplicate (line N)`, and `Unknown` missing fees/commissions), and in-memory `filljournal-calc` post-import simulation without touching SQLite.
- **Explicit confirmation, discard, & import history with undo:** Unconfirmed or discarded previews never write to SQLite. Confirming atomically commits via `v1_confirm_csv_import` with preview SHA-256 fingerprints and refreshes the Trade Log immediately; Import History (`v1_list_import_batches`) displays committed and undone batches with per-account execution counts and one-click batch undo (`v1_undo_import_batch`) that restores previous trades and recalculates via `filljournal-calc`.

## Tags, Trade Notes, & XSS Hardening

Phase 12 adds reusable tags and trade notes bound to each trade's stable opening-fill identity (schema v4) together with strict XSS defenses:

- **Tag lifecycle & filtering (`v1_list_tags`, `v1_create_tag`, `v1_rename_tag`, `v1_delete_tag`, `v1_attach_trade_tag`, `v1_detach_trade_tag`):** Supports creating, renaming (case-insensitively unique), and deleting reusable tags with active trade usage counts, attaching/detaching tags on trades verified by canonical `TradeIdentity`, and filtering the paginated Trade Log by one or multiple tags (`all` or `any` matching) strictly in Rust read-only snapshots.
- **Trade notes (`v1_get_trade_annotations`, `v1_set_trade_note`, `v1_delete_trade_note`):** Stores notes in SQLite `STRICT` tables anchored to `(account_id, contract, opening_fill_id)` (referencing `fills` with `ON DELETE CASCADE`, never mutable positional `trades.trade_id`). Tags and notes survive full recalculation, batch undo renumbering, and instrument updates (`multiplier`, `root_symbol`, and `currency`) without leaking across accounts or deleted trades.
- **Safe note rendering:** Trade notes render as React-escaped plain text by default, with an optional pure-React Safe Markdown view (`src/safeMarkdown.tsx`) that never parses raw HTML, never emits `<img>`/`<script>`/`<svg>`/`<iframe>`, and restricts links strictly to `http://` and `https://` URLs.
- **Strict CSP & raw-HTML lint enforcement:** `src-tauri/tauri.conf.json` enforces a strict Content Security Policy (`default-src 'none'; script-src 'self'; style-src 'self'; ...` with zero `'unsafe-inline'` or `'unsafe-eval'`), and `eslint.config.js` (`npm run lint`) forbids `innerHTML`, `outerHTML`, `dangerouslySetInnerHTML`, `insertAdjacentHTML`, `setHTMLUnsafe`, and `document.write`/`document.writeln`.

## Reports & Charts

Phase 13 adds Rust-calculated performance reports (`v1_query_report`, `filljournal_calc::calculate_trade_report`, `JournalStore::query_report`) and summary/chart visualizations (`src/components/ReportsSection.tsx`) synchronized directly with the active Trade Log filters:

- **Pure Rust report calculation (`filljournal-calc`):** Computes trade counts, closed-trade net win rate, realized gross P&L, commissions, fees, realized and open costs, realized net P&L, total and average R, realized result curves, and normalized chart plot coordinates using exact arbitrary-precision rational intermediates and `Decimal` strings—never parallel browser math or `REAL`/floating-point monetary storage.
- **Four grouping dimensions:** Breaks down results by root instrument (listing constituent contracts), trade tag (including an explicit `Untagged` bucket when applicable), account, and UTC realization day (`YYYY-MM-DD`).
- **Default simulation separation & strict currency isolation:** Separates simulation accounts (`sim`, `demo`, `paper`) from live / non-simulation accounts (`live`, `other`) by default (`separateSimulationAccounts: true`, with an opt-in toggle to combine), and never sums different currencies together without FX conversion.
- **Trade log parity & missing-cost visibility:** Shares the exact same read-only SQLite snapshot filter validation and SQL predicate as `v1_query_trades` so report totals match trade log totals for the same filter, renders a clear empty state when no trades match, and explicitly reports missing costs while propagating `Unknown` to affected costs, net P&L, win rate, average R, and cumulative net curves.
- **CSP-safe UI charts:** Summary cards, realized result curve SVG charts, and grouped horizontal P&L SVG bar charts render Rust-supplied values and geometry with zero inline CSS styles (`style-src 'self'`) and zero raw HTML sinks.

```bash
# Run pure report golden tests and storage/trade-log parity tests
cargo test -p filljournal-calc --test golden_reports
cargo test -p filljournal-storage --test reports
```

## Backup, Restore, & Safe CSV Export

Phase 14 adds WAL-compatible SQLite backup, integrity- and schema-checked restore, automatic safety backups, bounded import sizes, and spreadsheet-safe CSV export:

- **WAL-compatible SQLite backups with schema version (`v1_create_backup`, `v1_list_backups`, `v1_download_backup`):** Uses SQLite's Online Backup API (`sqlite3_backup`) to snapshot all committed pages—including active uncheckpointed `-wal` frames—into a self-contained single-file SQLite database (`PRAGMA journal_mode = DELETE`, compacted via `VACUUM`) that preserves `PRAGMA application_id`, `PRAGMA user_version` (schema version), `schema_migrations`, accounts, instruments, fills, trade risks, trades, positions, import mappings, import batches, tags, and trade notes. Managed backups are stored strictly inside the backend-owned `backups/` directory next to the journal database; the renderer cannot request arbitrary filesystem paths for reads or writes.
- **Automatic safety backups:** Before any schema upgrade (`v1`/`v2`/`v3` -> current or future migrations) and before any restore operation, FillJournal automatically writes a verified WAL-compatible backup of the current database into `backups/`.
- **Integrity- and schema-checked restore (`v1_inspect_backup`, `v1_restore_backup`):** Enforces bounded file size limits on user-imported files (`100 MiB` for imported backup files and `10 MiB` default for CSV imports) before decoding or loading bytes while allowing existing valid journals and app-managed backups (including automatic pre-upgrade and pre-restore backups) to open, upgrade, list, download, and restore cleanly regardless of size. Checks the SQLite 3 magic header, verifies Phase 7 `PRAGMA application_id` identification strictly in read-only immutable mode (`?mode=ro&immutable=1` so foreign SQLite databases are never modified), verifies `PRAGMA integrity_check`, `PRAGMA foreign_key_check`, `schema_migrations` SHA-256 checksums, full migration-derived schema equivalence (tables, `STRICT` status, exact column types, indexes, `UNIQUE`/`PRIMARY KEY` constraints, foreign keys, `CHECK` constraints, and zero triggers/views), timestamp consistency between RFC 3339 UTC strings and split integer columns, and absence of floating-point `REAL` values. Staging copies into a writable temporary file without altering read-only source files, finishes all upgrades and checks before replacing the live database, and keeps an already-open rollback snapshot independent of `backups/` so any post-replacement failure automatically restores the original journal; corrupted, wrong-type, foreign, newer-schema, tampered, or oversized imported files are rejected without modifying the current database.
- **Formula-safe CSV export (`v1_export_csv`):** Exports filtered Trades (with tags and notes) or Execution Fills in a strictly read-only SQLite snapshot using exact base-10 `TEXT` decimals and OWASP CSV formula-injection neutralization (prefixing `'` on text cells starting with `=`, `+`, `-`, `@`, `\t`, `\r`, `\n`, or leading whitespace/BOM before formula triggers) so Excel, Calc, and Sheets never execute exported cells as formulas.

```bash
# Run temporary-database backup, restore, rejection, and CSV export tests
cargo test -p filljournal-storage --test backup_restore_export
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
