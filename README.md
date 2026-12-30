# FillJournal

FillJournal is an early scaffold of a local-first desktop trading journal.

## Status

This repository currently contains only the initial v0.1 application scaffold:

- **Target platform (v0.1):** Windows desktop only.
- **Backend:** Rust workspace with a dedicated calculation crate placeholder (`crates/filljournal-calc`), a deterministic synthetic demo data generator (`crates/filljournal-demo`), and a Tauri 2 desktop shell (`src-tauri`).
- **Frontend:** React + TypeScript application bundled with Vite (`src/`).
- **Transport:** Direct Tauri IPC (`@tauri-apps/api/core`) between the UI and Rust commands—no local HTTP server.

## Repository Structure

```text
.
├── crates/
│   ├── filljournal-calc/   # Calculation crate placeholder and unit tests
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
