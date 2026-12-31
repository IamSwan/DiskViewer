# Disk Viewer

A barebones app that shows how full each of your disks is, and what is taking the storage.

**Status:** version 2.0.0, for Windows 10 and 11. A native app: the screen is written in Blood with blood-ui-kit, and the engine is Rust.

![Screen with invented data: disks on the left, largest folders on the right](docs/screenshot.png)

## Build and test

You need:

- [Blood 0.0.24](https://github.com/anomalyco/blood/releases/tag/v0.0.24), exactly this version. The build stops with any other.
- Rust, stable, with the MSVC toolchain.
- The C++ build tools of Visual Studio.
- LLVM's Clang for `x86_64-pc-windows-msvc`. The Clang of MSYS2 does not link.
- Inno Setup 6, only for the installer.

From the root of the repository:

```powershell
.\build.ps1            # out\disk-viewer.exe, for development
.\build.ps1 -Release   # out\disk-viewer.exe, to give to people
.\build.ps1 -Setup     # out\setup\Disk-Viewer-Setup-2.0.0.exe
blood test app
```

From `engine\`:

```powershell
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

The pictures of every state, with invented data, come from `app\shots.blood`. Run `.\build.ps1` first, then, from the root:

```powershell
blood build diskviewer.shots.main -o out\shots.exe
out\shots.exe <folder>
```

## Install and update

The installer puts the app in `%LOCALAPPDATA%\Disk Viewer`. It installs over version 1.0.0, keeps its saved scans, and removes what 1.0.0 left in the registry and its web cache. Close the app before you install. The command line below is ended if it runs, so an AI model connected to it has to reconnect afterwards.

Uninstalling asks whether to keep the saved scans.

The app only reads your disks. It saves the last scan of each in `%LOCALAPPDATA%\DiskViewer`, so a disk that is unplugged can still be browsed. The window keeps its font files in `%LOCALAPPDATA%\blood-ui-kit\fonts`.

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

Connecting it shows the model your folder and file names. A connected client keeps the program running: an update ends it, but close the client before uninstalling.

## Licences

The screen is built with blood-ui-kit, copied into `vendor\blood-ui-kit` (see [VENDORED.md](vendor/blood-ui-kit/VENDORED.md)). The kit is under [LICENSE-MIT](vendor/blood-ui-kit/LICENSE-MIT) or [LICENSE-APACHE](vendor/blood-ui-kit/LICENSE-APACHE). Its fonts are under [OFL.txt](vendor/blood-ui-kit/kit/fonts/OFL.txt).

- [docs/spec.md](docs/spec.md): what the app does and the decisions behind it.
- [AGENTS.md](AGENTS.md): start here if you are an agent working on the app.
