# Agent instructions

Disk Viewer shows how full each disk is and what is taking the storage. It is a native Windows app (version 2.0.0). The screen is written in Blood with blood-ui-kit, vendored in `vendor/blood-ui-kit`. The engine is Rust in `engine/`, linked into the app as a static library through the C interface in `engine/src/ffi.rs`.

## Before you write code

1. Read `docs/spec.md`.
2. Look at `docs/screenshot.png` (invented data). Build the pictures of every state (see below) to see the rest.

## Rules

- Keep it barebones: one screen that answers "how full is each disk?" and "what is taking the storage?". History, growth comparisons, alerts, watched folders and a block map were in an earlier mock and were dropped on purpose. Don't add them back unless the owner asks.
- The app only reads disks. It must not delete, move or change the user's files. The only place it writes is `%LOCALAPPDATA%\DiskViewer`. The kit also writes its font files to `%LOCALAPPDATA%\blood-ui-kit\fonts` (`font_files` and `font_root` in `vendor/blood-ui-kit/kit/fonts.blood`).
- Always dark. `app/main.blood` opens the window dark. Don't add a light theme.
- The kit's design rules win for the look: `docs/DESIGN.md` in the kit's repository, <https://github.com/NoxLoveYa/blood-ui-kit>. Use its tokens and widgets. Don't hard-code colours or sizes in the app.
- Never edit `vendor/blood-ui-kit`. Change the kit in its own repository, then refresh the copy as `vendor/blood-ui-kit/VENDORED.md` says.
- Pictures and tests use invented data only (`app/demo.blood`). Never put real disk or folder names in them, or in the docs. The real-disk test reads your disks: never copy its output into a file.
- If the design changes, replace `docs/screenshot.png` with a new picture from the pictures program, and update `docs/spec.md` in the same change.
- No Tauri, WebView2, Node, npm packages or bundler. The app has no dependency outside Blood, the kit and the Rust crates in `engine/Cargo.toml`.

## Build, test, run

Needs Blood 0.0.24 exactly, Rust (stable, MSVC), the C++ build tools of Visual Studio, LLVM's Clang for `x86_64-pc-windows-msvc` (the MSYS2 one does not link), and Inno Setup 6 for the installer.

`build.ps1` sets `BLOOD_TOOLCHAIN=local` for its own run and stops if `blood` is not 0.0.24. When you run `blood` by hand, set `BLOOD_TOOLCHAIN=local` first, and use the same 0.0.24 binary.

From the repo root:

- Build for development: `.\build.ps1`, which makes `out\disk-viewer.exe`. Run that file.
- Build to give to people: `.\build.ps1 -Release`
- Build the installer, which also holds `disk-viewer-cli.exe`: `.\build.ps1 -Setup` (output in `out\setup\`)
- Test the window: `blood test app`
- Pictures of every state with invented data: run `.\build.ps1` first, then `blood build diskviewer.shots.main -o out\shots.exe` and `out\shots.exe <folder>`. The pictures use the sizes 1100 x 720 and 900 x 600.

From `engine/`:

- Run the command line: `cargo run --bin disk-viewer-cli -- folder C:\`
- Test: `cargo test`
- Lint: `cargo clippy --all-targets -- -D warnings`
- Format check: `cargo fmt --check`
- Measure on real disks (reads them only; run after changing the scan): `$env:DV_DRIVES = "CD"; cargo test --release real_disks -- --ignored --nocapture`

## App layout (`app/`)

| File | Holds |
| --- | --- |
| `main.blood` | The entry point: opens the engine and the window, 1100 x 720, dark |
| `screen.blood` | The one screen: the disks at the left, the open folder at the right |
| `engine.blood` | Calls the engine's C functions, reads its state and turns it into the app's state |
| `state.blood` | The types of the state and what each action does |
| `words.blood` | Sizes, shares and sentences, as people read them |
| `package.blood` | The Blood package: the engine's library and the Windows libraries it links |
| `demo.blood` | An engine with invented disks, for the pictures and the tests |
| `shots.blood` | The pictures program |
| `screen_tests.blood`, `words_tests.blood` | Tests of the window and of the words |
| `icon.ico`, `icon.svg` | The app icon |

`build.ps1` copies `engine/target/release/disk_viewer.lib` to `app/native/lib`.

## Engine layout (`engine/src/`)

| File | Holds |
| --- | --- |
| `lib.rs` | What the app and the command line share, and the data folder |
| `ffi.rs` | The C interface the app calls |
| `screen.rs` | What the window shows and how it gets there: one worker thread that does all the waiting |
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
| `test_dir.rs`, `real_run.rs` | A temporary folder for the tests; the test on real disks |

## Installer (`installer/`)

`app.iss` holds what the installer knows about the app, including `AppId`. Never change `AppId`: a new one installs beside the old version. `setup.iss` installs the files and removes what version 1.0.0 left. Keep its checks for 1.0.0 as they are until nobody has 1.0.0 any more.
