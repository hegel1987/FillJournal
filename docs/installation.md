# Installation & Getting Started

This guide explains how to install FillJournal on Windows using the prebuilt installers, verify package checksums, or build and test FillJournal from source as a developer.

## Supported Platform

- **Desktop target (v0.1):** Windows 10/11 (64-bit) with Microsoft Edge WebView2 Runtime.
- **No Python or Node.js required for end users:** The packaged Windows application bundles the compiled UI, Rust backend, statically linked SQLite, and static MSVC runtime into a native desktop executable.
- **Development and testing:** The Rust workspace (`crates/*` and `src-tauri` tests) and React/TypeScript frontend (`npm run lint`, `npm test`, `npm run build`) run on both Windows and Linux.

## Installing on Windows (NSIS or MSI)

Two Windows 64-bit installer formats are built for FillJournal:

- **`FillJournal_0.1.0_x64-setup.exe` (NSIS, recommended for most users):** Installs per-user into `%LOCALAPPDATA%\FillJournal` without requiring Administrator privileges.
- **`FillJournal_0.1.0_x64_en-US.msi` (WiX MSI):** Standard Windows Installer package installing machine-wide into `%ProgramFiles%\FillJournal` (with directory selection available in the interactive installer).

Both packages install `filljournal.exe` together with the Apache-2.0 `LICENSE` and `NOTICE` files and contain zero user data.

### Verify SHA-256 Checksums Before Installing

Compare the installer hash against `SHA256SUMS.txt` in Windows PowerShell:

```powershell
Get-FileHash .\FillJournal_0.1.0_x64-setup.exe -Algorithm SHA256
Get-FileHash .\FillJournal_0.1.0_x64_en-US.msi -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

> **Note for v0.1.0:** Installers are not yet Authenticode code-signed, so Windows SmartScreen may show an "Unknown publisher" warning. Always verify the SHA-256 hash against `SHA256SUMS.txt`.

## Prerequisites (Building from Source)

Install the following tools before building FillJournal from source:

1. **Git**
2. **Rust toolchain (stable)** via [rustup](https://rustup.rs/) (`cargo`, `rustc`, `rustfmt`, `clippy`)
3. **Node.js 22+ and npm** (Windows CI runs Node.js 24)
4. **Windows desktop build prerequisites** (when running or building the Tauri desktop app on Windows):
   - **Microsoft Visual Studio Build Tools** with the *Desktop development with C++* workload
   - **Microsoft Edge WebView2 Runtime** (preinstalled on modern Windows 10 and Windows 11)

Verify your toolchain versions:

```bash
rustc --version
cargo --version
node --version
npm --version
```

## Build and Run from Source

1. Clone the repository and move into the project directory:

   ```bash
   git clone https://github.com/hegel1987/FillJournal.git
   cd FillJournal
   ```

2. Install frontend dependencies from the lockfile:

   ```bash
   npm ci
   ```

3. Start the desktop application in development mode:

   ```bash
   npm run tauri dev
   ```

   This compiles the Rust backend (including bundled SQLite via `rusqlite`), builds the React + TypeScript frontend with Vite, and opens the FillJournal desktop window.

## First Launch & Demo Mode

On first launch, FillJournal creates an empty local SQLite journal database inside your operating system's application data directory. No external files or broker databases are opened.

### Trying Demo Mode First

If you want to explore FillJournal before importing your own CSV files:

1. Open the **Demo Mode** bar near the top of the window and click **Enter Demo Mode**.
2. FillJournal creates and seeds a separate demo database inside `<app_data_dir>/demo/filljournal-demo.sqlite3` using deterministic synthetic data (`seed 20260105`):
   - Synthetic accounts: `DEMO-A`, `DEMO-B`, and `PAPER-A`
   - Fictional instruments: `SYN-IDX`, `SYN-TEC`, `SYN-MET`, and `SYN-EQ`
   - Sample trades covering partial fills, position reversals, missing fees (`Unknown` costs), reusable tags, initial monetary risks, trade notes, performance reports, and an audited CSV import batch
3. Experiment freely with filters, trade details, tags, notes, reports, CSV previews, backups, and exports.
4. Click **Exit Demo Mode** to return to your own journal, **Reset Demo Data** to re-seed the demo workspace, or **Remove Demo Data** to delete only the isolated demo database and demo backups. Removing demo data never deletes or modifies your personal journal database or backups.

### Starting Your Own Journal

When you are ready to record your own trades (with Demo Mode exited):

1. Add one or more trading accounts in **Accounts** (marking simulation/paper accounts appropriately so reports separate them from live accounts by default).
2. Add your instrument/contract specifications in **Instruments** with exact base-10 multipliers and tick sizes.
3. Import executions or completed trades in **CSV Import** following the [CSV Import Format & Column Mapping Guide](csv-format.md).
4. Inspect trades in **Trade Log** and **Trade Detail**, attach tags and notes, set optional initial monetary risk for R-multiples, review **Reports**, and create periodic snapshots in **Backup, Restore & Export**.

## Local Data Directory Layout

FillJournal stores all application data inside the OS application data directory resolved by Tauri (`app.path().app_data_dir()`, for example `%APPDATA%\app.filljournal.desktop\` on Windows):

```text
<app_data_dir>/
├── filljournal.sqlite3           # Your personal SQLite WAL journal database
├── backups/                      # Your manual and automatic pre-upgrade/pre-restore backups
└── demo/                         # Created only when Demo Mode is used; safely removable
    ├── filljournal-demo.sqlite3  # Isolated synthetic demo SQLite WAL database
    └── backups/                  # Isolated backups created while inside Demo Mode
```

## Developer Verification Commands

Run the full verification suite locally before opening a pull request:

```bash
# Rust formatting and lint checks
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings

# Rust workspace unit, integration, and full-chain end-to-end tests
cargo test --workspace

# Run only the full-chain end-to-end test (import -> trade log -> tag -> note -> report -> backup/restore -> demo isolation)
cargo test -p filljournal --test full_chain_e2e -- --nocapture

# Frontend ESLint checks (including raw HTML sink prohibitions)
npm run lint

# Frontend Vitest unit and UI workflow tests
npm test

# TypeScript type-check and production Vite bundle
npm run build
```

## Building and Verifying Windows Installers

On Windows 10/11 (with Visual Studio C++ Build Tools, Rust stable, and Node.js 22+ installed), build both NSIS (`.exe`) and WiX (`.msi`) installers with:

```powershell
npx tauri build --bundles msi,nsis
```

### Local Installer Verification Prerequisites

Before running `scripts/verify-windows-installers.ps1` locally, ensure the verification environment satisfies all of the following prerequisites:

- **PowerShell 7 (`pwsh`)**
- **Host Python 3 with built-in `sqlite3` support** (used strictly after the application exits for read-only SQLite `PRAGMA` and empty-table verification; both installers and `filljournal.exe` are launched with Python, Node.js, npm, Cargo, and Rust stripped from `PATH`)
- **Installed Microsoft Edge WebView2 Runtime**
- **Administrator / Windows Installer (MSI) privileges** (required for silent per-machine MSI install/uninstall under `%ProgramFiles%\FillJournal`)
- **Clean disposable Windows user profile** (no pre-existing `%APPDATA%\app.filljournal.desktop`, `%LOCALAPPDATA%\app.filljournal.desktop`, `%ProgramFiles%\FillJournal`, `HKCU:\Software\FillJournal`, or `HKLM:\Software\FillJournal` — the verifier refuses to run if any of those already exist and never deletes or overwrites pre-existing files or settings)
- **A new or empty `-OutputDir`** (the verifier refuses any non-empty output directory rather than deleting pre-existing files)

Run the behavioral safety tests and clean-environment installer verifier in PowerShell 7:

```powershell
# Run behavioral safety tests using disposable sentinel directories
./scripts/test-verify-windows-installers.ps1

# Stage installers into a new/empty directory, generate/verify SHA256SUMS.txt,
# audit package contents, and run the clean-environment installer startup test
./scripts/verify-windows-installers.ps1 -OutputDir target/release/release-artifacts
```

In GitHub Actions, `.github/workflows/release-windows.yml` runs both the behavioral safety tests and the full Windows installer build and clean-environment verification on `windows-latest`, uploading the built installers, `SHA256SUMS.txt`, and startup test log as **CI artifacts only** (without creating git tags, creating GitHub Releases, or publishing packages).

## Workspace Architecture

| Path | Responsibility |
| --- | --- |
| `crates/filljournal-calc/` | Pure Rust position, trade, P&L, proportional cost allocation, R-multiple, and report engine (no Tauri, SQLite, network, or system-clock dependencies) |
| `crates/filljournal-import/` | Common `Importer` trait, declarative JSON column mappings, CSV inspection, exact base-10 parsing, timezone/DST prompting, and read-only preview |
| `crates/filljournal-storage/` | Local SQLite WAL storage (`STRICT` tables, exact `TEXT` decimals), versioned transactional migrations, trade log/report queries, WAL backup/restore, formula-safe CSV export, and isolated Demo Mode seeding/removal |
| `crates/filljournal-demo/` | Deterministic seeded synthetic dataset generator CLI and library |
| `src-tauri/` | Tauri 2 desktop shell and versioned `v1_*` IPC command handlers |
| `src/` | React + TypeScript UI, CSP-safe SVG charts, Safe Markdown renderer, and Vitest test suite |
