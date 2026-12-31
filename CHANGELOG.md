# Changelog

All notable changes to FillJournal are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - Pending Release

> **Release status:** Prepared for `v0.1.0` publication. No git tag or GitHub Release has been created yet; publication requires separate explicit approval.

### Added

- **Pure Rust Calculation Core (`filljournal-calc`):**
  - Exact base-10 `Decimal` and exact rational weighted-average position lifecycle engine with strict `(account_id, contract)` separation, partial fills, and single-fill reversals (`reversalClose` + `reversalOpen`).
  - Exact realized gross P&L, proportional commission/fee/cost allocation across partial exits and reversals, explicit `Unknown` propagation whenever any contributing cost leg is missing, and exact R-multiple calculation from optional initial monetary risk.
  - Currency-isolated trade performance reports, realized result curves, and grouped P&L summaries by instrument, tag, account, and UTC day.
- **Local SQLite WAL Storage (`filljournal-storage`):**
  - Local-first SQLite database (`filljournal.sqlite3`) inside the OS application data directory using `STRICT` tables, exact `TEXT` decimals (never floating-point `REAL`), foreign keys, and WAL mode.
  - Forward-only, transactional, SHA-256-checksummed schema migrations (Schema v1 through v4) with automatic pre-upgrade backup snapshots.
  - Account, instrument, fill, trade risk, tag, note, import mapping, and import batch persistence plus paginated Trade Log and Report queries.
- **Guided CSV Import (`filljournal-import`):**
  - Common `Importer` trait with declarative JSON column mappings and built-in presets for ISO executions, European-formatted executions, and completed trades.
  - Visual column mapping editor, interactive timezone and DST ambiguity/non-existent-local-time resolution, per-account duplicate detection, strictly read-only preview (`PRAGMA query_only = ON`), atomic SHA-256-fingerprinted confirmation, and batch-scoped undo.
- **Desktop UI (`src/`, `src-tauri/`):**
  - Tauri 2 desktop shell exposing versioned `v1_*` IPC commands over `@tauri-apps/api/core` with workspace-epoch write fencing.
  - Trade Log with exact base-10 decimal sorting and filtering, Trade Detail view with stable opening-fill `TradeIdentity` anchoring for initial risks, reusable tags, and XSS-hardened trade notes (React-escaped plain text default plus pure-React Safe Markdown).
  - Performance Reports with CSP-safe SVG charts separating simulation accounts (`sim`, `demo`, `paper`) from live accounts by default and matching Trade Log filters.
- **WAL-Safe Backup, Checked Restore & Safe CSV Export:**
  - Online SQLite WAL backups (`sqlite3_backup`), automatic pre-upgrade and pre-restore safety snapshots, full read-only restore validation, and OWASP formula-neutralized CSV export.
- **Isolated Demo Mode & Synthetic Data Generator (`filljournal-demo`):**
  - Deterministic seeded synthetic data generator (`seed 20260105`, synthetic accounts `DEMO-A`, `DEMO-B`, `PAPER-A` and fictional instruments `SYN-IDX`, `SYN-TEC`, `SYN-MET`, `SYN-EQ`).
  - Physically isolated Demo Mode (`<app_data_dir>/demo/filljournal-demo.sqlite3` and `<app_data_dir>/demo/backups/`) with symlink/alias isolation checks and safe Demo Data removal that never touches personal journal data.
- **Windows Desktop Packaging & Release Verification:**
  - Tauri 2 Windows 64-bit installers for NSIS (`FillJournal_0.1.0_x64-setup.exe`, per-user install) and WiX MSI (`FillJournal_0.1.0_x64_en-US.msi`, pinned upgrade code), bundling statically linked SQLite, static MSVC runtime, and Apache-2.0 `LICENSE` and `NOTICE` files with no separate Python or Node.js installation required.
  - Build-only Windows CI package workflow (`.github/workflows/release-windows.yml`) producing installer packages, `SHA256SUMS.txt`, and clean-environment installer startup logs as CI artifacts without auto-tagging or publishing releases.
  - Automated clean-environment Windows installer and startup verifier (`scripts/verify-windows-installers.ps1`) testing both NSIS and MSI packages with Python, Node.js, and Rust stripped from `PATH`.
- **Documentation & Demo Screenshots:**
  - English user and developer guides (`README.md`, `docs/installation.md`, `docs/csv-format.md`, `docs/calculation-principles.md`, `docs/privacy.md`, `docs/release-notes-v0.1.0.md`) and metadata-stripped synthetic Demo Mode screenshots.

### Security

- Dedicated database guard requiring FillJournal's `PRAGMA application_id` (`0x464A524E`, ASCII `"FJRN"`), `PRAGMA user_version`, and SHA-256 migration checksums via strictly read-only immutable preflight (`?mode=ro&immutable=1`) before opening any existing database read-write.
- Renderer filesystem boundary preventing the UI from passing arbitrary local filesystem paths to Rust IPC (`deny_unknown_fields`, bounded inline CSV/backup payloads, and `dragDropEnabled: false`).
- Strict Content Security Policy (`default-src 'none'`, no `'unsafe-inline'`, no `'unsafe-eval'`) and ESLint prohibitions on raw HTML sinks (`innerHTML`, `outerHTML`, `dangerouslySetInnerHTML`, `insertAdjacentHTML`, `setHTMLUnsafe`, `document.write`, `document.writeln`).
- Full-history `gitleaks` secret scanning in CI.
