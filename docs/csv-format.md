# CSV Import Format & Column Mapping Guide

FillJournal imports trade history from standard UTF-8 CSV files using declarative JSON column mapping profiles. Imports always go through a strictly read-only preview before any data is written to SQLite.

## Supported Row Modes

FillJournal supports two CSV layouts:

1. **Execution rows (`"rowMode": "execution"`):** Each row represents a single buy or sell execution fill. FillJournal reconstructs positions, partial fills, scale-ins, partial exits, and position reversals using `filljournal-calc`.
2. **Completed trade rows (`"rowMode": "completedTrade"`):** Each row represents a completed round-trip trade (entry and exit timestamps/prices). FillJournal converts each row deterministically into one opening execution fill and one closing execution fill while conserving exact base-10 costs.

## Built-In Mapping Presets

Three built-in declarative JSON presets are always available and cannot be overwritten directly (you can save customized copies under a new `mappingId` in SQLite):

| Mapping ID | Row Mode | Delimiter | Decimal / Thousands | Default Timestamp Formats |
| --- | --- | --- | --- | --- |
| `generic-executions-iso` | `execution` | `,` | `.` / none | RFC 3339 (`2026-01-05T14:30:00Z`), `YYYY-MM-DD HH:MM:SS` |
| `generic-executions-eu` | `execution` | `;` | `,` / `.` | `DD.MM.YYYY HH:MM:SS`, `DD.MM.YYYY HH:MM` |
| `generic-completed-trades` | `completedTrade` | `,` | `.` / none | RFC 3339, `YYYY-MM-DD HH:MM:SS` |

### Example 1: `generic-executions-iso`

Expected headers (optional columns may be omitted or left blank):

- Required: `side`, `quantity`, `price`, timestamp (`timestamp` or separate `date` + `time`), and `account_id` + `contract` (either from CSV columns or selected as fallback defaults in the UI).
- Optional: `fill_id`, `order_id`, `sequence`, `timezone`, `commission`, `fee`.

```csv
fill_id,order_id,sequence,timestamp,timezone,account_id,contract,side,quantity,price,commission,fee
EXEC-001,ORD-001,1,2026-01-05T14:30:00Z,,DEMO-A,SYN-IDX,buy,2,4200.25,1.30,0.56
EXEC-002,ORD-002,2,2026-01-05T14:38:00Z,,DEMO-A,SYN-IDX,sell,2,4204.50,1.30,0.56
EXEC-003,ORD-003,3,2026-01-05T14:45:00Z,,DEMO-B,SYN-MET,buy,1,2450.10,0.75,
```

Notice row `EXEC-003` leaves the `fee` cell blank. FillJournal stores it as SQL `NULL` and keeps affected costs and realized net P&L explicitly `Unknown` instead of silently assuming `0`.

### Example 2: `generic-executions-eu`

Supports semicolon delimiters, comma decimal separators, optional dot thousands grouping, currency symbols (`€`, `EUR`), and European `DD.MM.YYYY HH:MM:SS` timestamps:

```csv
execution_id;order_id;sequence;timestamp;timezone;account;instrument;side;quantity;price;commission;fee
EU-001;O-10;1;05.01.2026 16:30:00;Europe/Helsinki;DEMO-A;SYN-IDX;buy;2;4.200,50;1,30 €;0,56 €
EU-002;O-11;2;05.01.2026 16:36:00;Europe/Helsinki;DEMO-A;SYN-IDX;sell;2;4.205,00;1,30 €;0,56 €
```

### Example 3: `generic-completed-trades`

Converts round-trip trades into deterministic opening and closing executions (`costAllocation` supports `"splitEvenly"`, `"entryOnly"`, or `"exitOnly"`):

```csv
trade_id,account_id,contract,direction,quantity,entry_time,exit_time,timezone,entry_price,exit_price,commission,fee
TRD-001,DEMO-A,SYN-IDX,long,2,2026-01-05T14:30:00Z,2026-01-05T14:40:00Z,,4200.00,4205.00,2.60,1.12
TRD-002,DEMO-B,SYN-MET,short,1,2026-01-05T15:00:00Z,2026-01-05T15:12:00Z,,2452.00,2449.50,1.50,
```

## Numbers, Exact Decimals, and Missing Costs

- All quantities, prices, commissions, and fees are parsed as exact base-10 decimals (`rust_decimal`) with up to 10 fractional digits—never binary floating-point (`f64` / `REAL`).
- Valid intake bounds:
  - Quantity and price: `0 < value <= 1,000,000,000`
  - Commission and fee (when present): `0 <= value <= 1,000,000,000,000`
- Cost sign conventions configurable in `numberFormat.costSignConvention`:
  - `"nonNegative"` (default): costs must be `>= 0`
  - `"negativeAsCost"`: broker exports representing costs as negative numbers (for example `-1.30`) are negated to positive cost magnitudes
  - `"absolute"`: takes the absolute magnitude of signed cost cells
- Empty `commission` or `fee` cells are preserved as missing (`None` / `NULL`), never coerced to `0`.

## Timestamps, Time Zones, and DST Transitions

All fills are normalized and stored in canonical RFC 3339 **UTC** (`YYYY-MM-DDTHH:MM:SSZ`, preserving sub-second precision when present).

FillJournal **never guesses** ambiguous timestamps:

- **Explicit UTC or numeric offsets** (for example `2026-01-05T14:30:00Z` or `2026-01-05T09:30:00-05:00`) parse unambiguously.
- **Naive timestamps** without a configured IANA time zone or per-row `timezone` column trigger an interactive prompt in the preview step asking you to supply an IANA time zone (such as `America/New_York`, `Europe/Helsinki`, `Asia/Kolkata`) or fixed UTC offset (`+05:30`).
- **Ambiguous abbreviations** (such as `CST`, `EST`, `IST`, `PST`) trigger an interactive prompt so you can confirm the exact meaning.
- **Daylight-saving transitions (DST):**
  - Fall-back *folds* (a local clock time that occurred twice) prompt you to choose the earlier or later UTC candidate.
  - Spring-forward *gaps* (a nonexistent local clock time) prompt you with exact line numbers and resolution options.

## Duplicate Detection & File Size Limits

- Duplicates are detected strictly per `(account_id, contract, fill_id)` against both:
  1. Fills already committed in SQLite (`Duplicate (in database)`), and
  2. Earlier rows within the same CSV file (`Duplicate (line N)`).
- The same `fill_id` appearing on **two different accounts** is never treated as a duplicate because accounts remain strictly separated.
- Re-importing an already-committed CSV adds zero new rows (`NoNewExecutions`).
- CSV files are bounded to `10 MiB` (`10,485,760` bytes) by default and checked before decoding.

## Guided Import Workflow

1. **Select file & inspect columns:** Choose or drag-and-drop a CSV file (or paste synthetic CSV text). File bytes are read in memory and validated by Rust; arbitrary filesystem paths are never sent over IPC.
2. **Choose target account & mapping:** Select a built-in preset, customize columns with the visual **Column Mapping Editor** (or edit the declarative JSON directly), and optionally save the custom profile in SQLite.
3. **Run read-only preview:** Preview executes inside a strictly read-only SQLite snapshot (`PRAGMA query_only = ON`) and displays row/execution counters, exact 1-based physical line numbers for any invalid rows, missing account/instrument prerequisites, timezone/DST prompts, duplicate flags, and an in-memory `filljournal-calc` simulation. Zero rows are written during preview.
4. **Confirm or discard:** Discarding leaves the database untouched. Confirming re-runs the exact preview decision inside a single `BEGIN IMMEDIATE` transaction, verifies deterministic SHA-256 fingerprints (`expectedDatabaseStateFingerprint`, `expectedSourceSha256`, `expectedDecisionFingerprint`), commits the `import_batches` record, new executions, and recalculated trades together atomically, and updates the Trade Log and Reports immediately.
5. **Undo if needed:** Any committed batch can be reversed from **Import Batches** in one atomic transaction that deletes only that batch's executions, preserves manual fills and other batches, and recalculates affected accounts via `filljournal-calc`.

## Generating Synthetic Sample CSV Files

You can generate deterministic synthetic datasets with the `filljournal-demo` CLI for testing custom mappings:

```bash
# Write a deterministic synthetic CSV using seed 42
cargo run -p filljournal-demo -- --seed 42 --format csv --output synthetic-demo.csv

# Write pretty-printed JSON using the default seed (20260105)
cargo run -p filljournal-demo -- --output synthetic-demo.json
```

Note that `filljournal-demo`'s standalone CLI CSV format exports prices and costs in integer cents (`price_cents`, `commission_cents`, `fee_cents`) for cross-platform byte-identity testing, while FillJournal's in-app **Demo Mode** imports decimal-formatted synthetic executions directly through `generic-executions-iso`.
