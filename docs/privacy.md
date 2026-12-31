# Privacy, Local Storage & Security Model

FillJournal is designed from the ground up as a local-first desktop trading journal with strict data isolation and defensive handling of untrusted CSVs, notes, and backup files.

## Local-First, Zero Telemetry

- **No cloud accounts or remote sync:** All trading data stays on your local machine inside SQLite.
- **No telemetry or analytics:** FillJournal sends zero usage analytics, crash pings, or trade metrics over the network.
- **No local HTTP server:** The UI communicates with the Rust backend exclusively through versioned direct Tauri IPC (`v1_*` commands over `@tauri-apps/api/core`).

## Dedicated Database & `application_id` Guard

- On launch, FillJournal opens only its dedicated `filljournal.sqlite3` database inside the operating system's application data directory (`app.path().app_data_dir()`).
- FillJournal **never** scans for, opens, reads, or writes external or third-party databases.
- Every FillJournal SQLite database carries FillJournal's unique `PRAGMA application_id` (`0x464A524E`, ASCII `"FJRN"`), `PRAGMA user_version`, and SHA-256 checksummed `schema_migrations` records.
- Before opening any existing non-empty file read-write, FillJournal inspects it through a strictly read-only immutable SQLite URI (`?mode=ro&immutable=1`). Unrelated SQLite files or databases created by a newer schema version are rejected immediately without modifying a single byte or creating `-wal`/`-shm` sidecars.

## Separate Demo Mode Isolation

- Demo Mode runs in a physically separate SQLite database and backup directory:
  - Personal journal: `<app_data_dir>/filljournal.sqlite3` and `<app_data_dir>/backups/`
  - Demo workspace: `<app_data_dir>/demo/filljournal-demo.sqlite3` and `<app_data_dir>/demo/backups/`
- Demo data is 100% synthetic (`DEMO-A`, `DEMO-B`, `PAPER-A`, fictional instruments `SYN-IDX`, `SYN-TEC`, `SYN-MET`, `SYN-EQ`).
- Removing Demo Data closes any open demo database handle first, verifies `PRAGMA application_id` and non-symlink safety checks, deletes only verified demo database files and demo backups, and leaves your personal journal database, sidecars, and backups completely untouched.

## Renderer Security Boundary

- **No arbitrary filesystem paths from the UI:** The frontend renderer cannot pass arbitrary local file paths to Rust IPC for reading, importing, backing up, restoring, or exporting:
  - CSV inspection, preview, and confirmation accept bounded inline text/bytes read from the user-selected file in the UI (`10 MiB` default ceiling).
  - External backup inspection and restore accept bounded inline bytes (`100 MiB` ceiling) or validated plain managed backup filenames (`backupId`) strictly inside the backend-managed `backups/` folder.
  - Demo Mode commands accept no path arguments at all.
- **Strict Content Security Policy (CSP):** `src-tauri/tauri.conf.json` enforces:
  ```text
  default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self';
  font-src 'self'; connect-src 'self' ipc: http://ipc.localhost; object-src 'none';
  base-uri 'none'; form-action 'none'; frame-src 'none'; frame-ancestors 'none';
  child-src 'none'; worker-src 'none'; media-src 'none'; manifest-src 'self'
  ```
  with zero `'unsafe-inline'` and zero `'unsafe-eval'`.
- **XSS-safe trade notes & lint enforcement:**
  - Trade notes render as React-escaped plain text by default.
  - Optional **Safe Markdown** (`src/safeMarkdown.tsx`) parses a safe Markdown subset directly into React elements without ever parsing raw HTML, without emitting `<img>`, `<script>`, `<svg>`, or `<iframe>`, and restricting links strictly to `http://` and `https://` URLs.
  - ESLint (`npm run lint`) explicitly forbids `innerHTML`, `outerHTML`, `dangerouslySetInnerHTML`, `insertAdjacentHTML`, `setHTMLUnsafe`, `document.write`, and `document.writeln`.

## Backup, Restore & Safe CSV Export

- **WAL-safe backups:** Backups use SQLite's Online Backup API (`sqlite3_backup`) so active uncheckpointed `-wal` frames are captured cleanly into a standalone, compacted SQLite file preserving `application_id` and schema version.
- **Automatic safety snapshots:** FillJournal automatically creates a verified backup in `backups/` before every schema upgrade and before every restore.
- **Read-only restore verification:** Before touching the active database, restore verifies SQLite header magic, `PRAGMA application_id`, `PRAGMA integrity_check`, `PRAGMA foreign_key_check`, `schema_migrations` checksums, exact migration-derived schema equivalence, timestamp consistency, and absence of floating-point `REAL` values. Corrupted, wrong-type, foreign, tampered, newer-schema, or oversized files are rejected without modifying your journal.
- **Spreadsheet formula-safe CSV export:** Exported CSVs preserve exact base-10 decimal text and neutralize OWASP CSV formula triggers (`=`, `+`, `-`, `@`, `\t`, `\r`, `\n`, including leading whitespace/BOM) on text cells by prefixing `'`, preventing spreadsheet applications from executing exported notes or tags as formulas.

## Sharing Screenshots or Bug Reports Safely

- Never attach your live `filljournal.sqlite3`, backup `.sqlite3` files, or real broker CSV exports to public issues or pull requests.
- Use **Demo Mode** (which contains only synthetic accounts and fictional instruments) when reproducing UI issues or taking screenshots to share publicly.
- Strip image metadata before sharing screenshots publicly.
