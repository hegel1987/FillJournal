# FillJournal v0.1.0 Release Notes (Draft)

> **Draft Notice:** This document is the prepared release notes draft for `v0.1.0`. No git tag or GitHub Release has been published yet; final publication requires separate explicit approval.

## Overview

FillJournal `v0.1.0` is the initial Windows desktop release of FillJournal, a local-first trading journal built with Rust, SQLite (WAL), Tauri 2, and React + TypeScript.

It ships as native Windows 64-bit installers (NSIS and MSI) that bundle the compiled desktop UI, Rust calculation and storage backend, statically linked SQLite, and static MSVC runtime. **No separate Python or Node.js installation is required to install or run FillJournal.**

## Highlights

- **Self-Contained Windows Installers:** Install via either the per-user NSIS setup executable (`FillJournal_0.1.0_x64-setup.exe`, no Administrator privileges required) or the WiX Windows Installer package (`FillJournal_0.1.0_x64_en-US.msi`).
- **Separate Demo Mode:** Explore FillJournal immediately with deterministic synthetic accounts (`DEMO-A`, `DEMO-B`, `PAPER-A`) and fictional instruments (`SYN-IDX`, `SYN-TEC`, `SYN-MET`, `SYN-EQ`) inside an isolated `<app_data_dir>\demo\` workspace. Removing Demo Data never touches your personal journal or backups.
- **Exact Base-10 Calculation Core:** Weighted-average position lifecycle tracking with strict `(account_id, contract)` separation, single-fill reversals, realized gross and net P&L, proportional commission/fee allocation, explicit missing-cost `Unknown` propagation, R-multiples, and currency-isolated reports—persisted as exact `TEXT` decimals in SQLite `STRICT` tables.
- **Guided CSV Import & Undo:** Built-in ISO, European, and completed-trade mappings, visual column mapping editor, interactive timezone & DST prompts, per-account duplicate detection, read-only import preview (`PRAGMA query_only = ON`), atomic SHA-256-fingerprinted confirmation, and batch-scoped undo.
- **Trade Log, Trade Detail, Tags, Safe Notes & Reports:** Paginated trade log with exact decimal sorting, reusable tags, XSS-hardened plain-text and pure-React Safe Markdown notes under a strict CSP, and CSP-safe SVG charts separating simulation accounts from live accounts by default.
- **WAL-Safe Backup, Checked Restore & Safe CSV Export:** Online SQLite WAL backups (`sqlite3_backup`), automatic pre-upgrade and pre-restore safety snapshots, full read-only restore validation, and OWASP formula-neutralized CSV export.

## Windows Packages & Integrity Verification

The Windows release package build produces:

| File | Installer Format | Install Scope |
| --- | --- | --- |
| `FillJournal_0.1.0_x64-setup.exe` | NSIS Setup Executable (LZMA) | Current user (`%LOCALAPPDATA%\FillJournal`) |
| `FillJournal_0.1.0_x64_en-US.msi` | WiX Windows Installer (MSI) | Machine-wide (`%ProgramFiles%\FillJournal`) |
| `SHA256SUMS.txt` | SHA-256 checksum manifest | Matches both installer files above |

Verify your downloaded installer in Windows PowerShell before running it:

```powershell
Get-FileHash .\FillJournal_0.1.0_x64-setup.exe -Algorithm SHA256
Get-FileHash .\FillJournal_0.1.0_x64_en-US.msi -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

Compare the lowercase SHA-256 hash against the matching line in `SHA256SUMS.txt`.

## System Requirements

- **Operating System:** Windows 10 or Windows 11 (64-bit, `x86_64`)
- **WebView Runtime:** Microsoft Edge WebView2 Runtime (preinstalled on modern Windows 10 and Windows 11; the installer downloads the Evergreen bootstrapper automatically only if WebView2 is absent)
- **Not Required:** Python, Node.js, npm, Rust, and standalone SQLite are **not** required to install or use FillJournal.

## Privacy & Security Guarantees

- **100% Local-First:** Zero cloud accounts, zero telemetry, zero remote sync, and zero local HTTP servers.
- **Database Protection:** FillJournal opens only its dedicated `filljournal.sqlite3` database under `%APPDATA%\app.filljournal.desktop\` and verifies `PRAGMA application_id` (`0x464A524E` / `"FJRN"`), `PRAGMA user_version`, and SHA-256 migration checksums via a read-only immutable preflight before any read-write access.
- **No Arbitrary Renderer Paths:** The UI never passes arbitrary local file paths to the Rust backend; CSV imports and backup restores accept bounded inline payloads or validated managed backup IDs only.
- **Clean Packaging:** Neither installer bundles any user data, sample journal databases, or third-party broker files. Both packages install Apache-2.0 `LICENSE` and `NOTICE` alongside `filljournal.exe`.

## Known Limitations in v0.1.0

- **Unsigned Windows Installers:** The `v0.1.0` installers are not yet Authenticode code-signed, so Windows SmartScreen may display an "Unknown publisher" notice. Always verify the package hash against `SHA256SUMS.txt` before installing.
- **Windows First:** Prebuilt installers in `v0.1.0` target Windows 64-bit (NSIS and MSI) only. Developers can still build and test the workspace and frontend on Linux from source.
- **CSV Import Only:** FillJournal `v0.1.0` imports executions and completed trades from CSV files and does not connect directly to live brokerage APIs or external broker databases.

## Documentation

- [README](../README.md)
- [Installation & Getting Started](installation.md)
- [CSV Import Format & Column Mapping](csv-format.md)
- [Calculation Principles](calculation-principles.md)
- [Privacy, Local Storage & Security Model](privacy.md)
- [CHANGELOG](../CHANGELOG.md)

## Maintainer Publication Boundary

The GitHub Actions workflow `.github/workflows/release-windows.yml` is intentionally **build-only** (`permissions: contents: read`): it builds the Windows installers, generates `SHA256SUMS.txt`, runs the clean-environment installer startup test, and uploads CI artifacts only. Creating the `v0.1.0` git tag and publishing a GitHub Release are separate manual actions requiring explicit approval after reviewing the CI artifacts and verification logs.
