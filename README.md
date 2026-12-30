# FillJournal

FillJournal is an early scaffold of a local-first desktop trading journal.

## Status

This repository currently contains only the initial v0.1 application scaffold:

- **Target platform (v0.1):** Windows desktop only.
- **Backend:** Rust workspace with a dedicated calculation crate placeholder (`crates/filljournal-calc`) and a Tauri 2 desktop shell (`src-tauri`).
- **Frontend:** React + TypeScript application bundled with Vite (`src/`).
- **Transport:** Direct Tauri IPC (`@tauri-apps/api/core`) between the UI and Rust commands—no local HTTP server.

## Repository Structure

```text
.
├── crates/
│   └── filljournal-calc/   # Calculation crate placeholder and unit tests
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

## License

Licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
