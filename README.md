# Disk Viewer

A barebones app that shows how full each of your disks is, and what is taking the storage.

**Status:** version 1.0.0, for Windows 10 and 11. Built with Tauri 2.

![Mock of the single screen: disks on the left, largest folders on the right](design/mock.png)

## Run, test and build

You need Rust (stable, MSVC), the WebView2 runtime and Node.

```powershell
npx @tauri-apps/cli@2 dev      # run
npx @tauri-apps/cli@2 build    # installer, in src-tauri/target/release/bundle/nsis/
node --test ui-tests/format.test.mjs
cd src-tauri
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

The app only reads your disks. It saves the last scan of each in `%LOCALAPPDATA%\DiskViewer`, so a disk that is unplugged can still be browsed.

## Command line and AI models

The installer also puts `disk-viewer-cli.exe` next to the app, in `%LOCALAPPDATA%\Disk Viewer`. It uses the same saved scans, only reads your disks and prints JSON:

```powershell
$cli = "$env:LOCALAPPDATA\Disk Viewer\disk-viewer-cli.exe"
& $cli disks                                          # how full each disk is
& $cli folder C:\Users [--limit 20] [--refresh]       # what takes the space in a folder
& $cli mcp                                            # MCP server over stdio
```

To let an AI model ask for the same, connect the MCP server. In Claude Code:

```powershell
claude mcp add disk-viewer -- "$env:LOCALAPPDATA\Disk Viewer\disk-viewer-cli.exe" mcp
```

Other clients usually take this, with your user name in the path:

```json
{
  "mcpServers": {
    "disk-viewer": {
      "command": "C:\\Users\\YOU\\AppData\\Local\\Disk Viewer\\disk-viewer-cli.exe",
      "args": ["mcp"]
    }
  }
}
```

Connecting it shows the model your folder and file names. A connected client keeps the program running, so close it before updating or uninstalling.

- [design/mock.html](design/mock.html): clickable mock with sample data. Open it in a browser.
- [docs/spec.md](docs/spec.md): what the app does and the decisions behind it.
- [AGENTS.md](AGENTS.md): start here if you are an agent working on the app.
