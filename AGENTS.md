# Agent instructions

Disk Viewer shows how full each disk is and what is taking the storage. It is a Tauri 2 app for Windows: the engine is Rust in `src-tauri/`, the screen is plain HTML, CSS and JavaScript in `ui/`.

## Before you write code

1. Read `docs/spec.md`.
2. Open `design/mock.html` in a browser and click through it. It is the visual reference.

## Rules

- Keep it barebones: one screen that answers "how full is each disk?" and "what is taking the storage?". History, growth comparisons, alerts, watched folders and a block map were in an earlier mock and were dropped on purpose. Don't add them back unless the owner asks.
- The app only reads disks. It must not delete, move or change the user's files. The only place it writes is `%LOCALAPPDATA%\DiskViewer` (plus what WebView2 keeps for itself).
- `design/mock.html` is a reference, not app code. Its disks, folders and sizes are invented; never ship them as real data.
- If the design changes, update the mock, `design/mock.png` and the spec together.
- No package.json, bundler or Tauri plugins.

## Run, test, build

Needs Rust (stable, MSVC), WebView2 and Node (only for the Tauri CLI through `npx`).

From the repo root:

- Run: `npx @tauri-apps/cli@2 dev`
- Build the installer, which also holds `disk-viewer-cli.exe`: `npx @tauri-apps/cli@2 build` (output in `src-tauri/target/release/bundle/nsis/`)
- Test the screen's formatting: `node --test ui-tests/format.test.mjs`
- See every screen state with invented data: `python -m http.server 8000`, then open `/design/preview.html?state=main` (states are listed in `design/preview.js`)

From `src-tauri/`:

- Run the command line: `cargo run --bin disk-viewer-cli -- folder C:\`
- Test: `cargo test`
- Lint: `cargo clippy --all-targets -- -D warnings`
- Format check: `cargo fmt --check`
- Measure on real disks (reads them only; run after changing the scan): `$env:DV_DRIVES = "CD"; cargo test --release real_disks -- --ignored --nocapture`

## Engine layout (`src-tauri/src/`)

| File | Holds |
| --- | --- |
| `main.rs` | Tauri setup and the screen's four commands |
| `lib.rs` | What the app and the command line share, and the data folder |
| `bin/disk-viewer-cli.rs` | Entry point of the command line |
| `headless/cli.rs` | Its arguments and output |
| `headless/mcp.rs` | The MCP server |
| `headless/query.rs` | The answers of `disks` and `folder`, for both |
| `headless/location.rs` | Reading a typed path |
| `engine.rs` | Known disks: when to scan, publish, save and load |
| `disks.rs` | Volumes Windows has right now |
| `listing.rs` | Reading one directory |
| `scan.rs` | The worker pool and the live tree |
| `tree.rs` | A scanned folder and the view sent to the screen |
| `snapshot.rs` | The saved copy of a scan |
