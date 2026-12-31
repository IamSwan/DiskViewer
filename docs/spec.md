# Spec

## Goal

The owner's request: "I want to keep it barebones, I just want to track how much the disk is full, and whats taking the storage", across multiple disks.

"Track" is read as seeing the current level, not a history over time.

## The screen

There is one screen, shown in `design/mock.html`.

### Left: disks

One entry per disk, with:

- a disk icon, its name and the percentage used, with a small spinner while it is being scanned
- a bar filled to that percentage
- a note such as "766 GB free of 2 TB"

At 90% used or more, the bar and note turn orange and the note starts with "Almost full,". A disk that isn't connected shows "Not connected, last seen 12 days ago" instead, with a struck-through icon and a grey bar (still orange from 90%).

Clicking a disk selects it and shows its top level on the right. A disk is already selected when the app opens.

### Right: what is taking the storage

- A path at the top, starting with the disk name. Clicking any part goes back to that level.
- Two small buttons next to the path: Open in Explorer shows the current folder in File Explorer (only while the disk is connected), and Refresh scans the disk again.
- The total used at the current level, in large type.
- A gauge of the whole disk: 50 cells of 2% each, filled for used space and hollow for free space. Inside a folder, the folder's part is bright and the other used space is dimmed. A legend below gives the percentages.
- A line that moves while the disk is being scanned.
- One row per folder or file, largest first, with an icon, its name, a bar, its share of the current level and its size. The largest row's bar is full width and the others are relative to it.
- Folders have a chevron and a teal icon and bar, and clicking one opens it. Files are grey and can't be clicked.

### Layout and style

Dark only. The disks sit on the window's dark base; the contents are a raised, rounded panel beside them. The panes stack when the window is narrower than 800 px, with the disks in two columns, and each row's bar moves under its name when the panel is narrow. The mock uses the app's own `ui/style.css`, which holds the exact values. The main ones:

| Use | Value |
| --- | --- |
| Font | Hanken Grotesk, then Helvetica Neue, Arial; numbers are tabular |
| Window base (also the native window background), panel | `#0e1213`, `#151a1c` |
| Selected disk and hover, its border | `#1f2628`, `#6b7a7e` |
| Lines | `#2b3437` |
| Text, secondary, tertiary | `#eef2f2`, `#a9b5b8`, `#8c9a9d` |
| Accent: gauge, hover, focus, scan line | `#56dcc6` |
| Disk and folder bars | `#36b8a4` |
| Almost full: bar and gauge, note | `#ff8f45`, `#ffa86e` |
| Files, grouped rest and disconnected disks | `#8b9a9e` |
| Other used space in the gauge: normal, almost full | `#3b7a72`, `#a05f30` |

Motion is short: bars and cells fill when they first appear, and rows slide in when a folder opens. Updates during a scan don't replay it, and it is off when Windows asks for reduced motion.
## Decisions

- **Operating system:** Windows 10 and 11. Chosen by the owner.
- **Tech stack:** Tauri 2. Rust lists and scans the disks; the screen is plain HTML, CSS and JavaScript in `ui/`, with no framework or bundler.

The mock uses fixed sample data. The app settles what it leaves open like this:

| Question | v1 |
| --- | --- |
| Which disks are listed? | Fixed and removable volumes with a drive letter and a disk in them. No network or optical drives. |
| What is a disk called? | As in File Explorer: `OS (C:)`, or `Local Disk (C:)` when it has no label. |
| Which units? | As in File Explorer: 1 GB is 1024³ bytes. |
| What shows while a disk is being scanned? | Disk fullness at once, with the folder sizes of the last saved scan until the new ones are complete. A disk that was never scanned fills in as sizes arrive. |
| How does the user refresh the numbers? | Every connected disk is scanned on open. One small Refresh button rescans the selected disk. |
| What about folders the app can't read? | The app never asks for administrator rights. It skips them, keeps scanning, and says that some space couldn't be read. |
| Folder sizes won't add up to the disk's used space. | Disk fullness and the total at the top level come from Windows, never from adding up folders. |
| How are links counted? | Symbolic links, junctions and mount points are not followed. Hard-linked files count once. |
| Which size counts for a file? | Space used on disk, not length. Cloud-only files (OneDrive) count as what they use locally, and are never downloaded. |
| Where do sizes for a disconnected disk come from? | The last completed scan, saved with its date in `%LOCALAPPDATA%\DiskViewer`. |
| What if a folder holds thousands of items? | The 100 largest get a row; one last row groups the rest. |

## Screen and engine

The screen calls four Tauri commands and gets no events. It polls while a scan runs. All sizes are bytes, all times are Unix milliseconds. The engine starts the scans on launch by itself.

```ts
list_disks(): Disk[]            // connected first, by drive letter; the system disk leads
open_folder({ disk: string, path: string[] }): Folder   // [] is the top level
start_scan({ disk: string }): void                      // no effect if already scanning
open_in_explorer({ disk: string, path: string[] }): void   // only a scanned folder on a connected disk

type Disk = {
  id: string            // stable across launches and drive letter changes
  name: string
  connected: boolean
  scanning: boolean
  total: number
  free: number
  lastSeen: number | null   // set when not connected
}
type Folder = {
  items: { name: string, size: number, folder: boolean }[]  // largest first, at most 100
  rest: { count: number, size: number } | null              // everything past those
  total: number         // used at this level; at the top level, what Windows reports
  unread: number        // folders at or below this level that couldn't be read
  missing: number       // top level only, once scanned: used space the scan couldn't account for; else 0
  complete: boolean     // false while these numbers are still growing
}
```

`open_folder` rejects with a string when the disk or path is unknown, for example after a rescan. The screen then goes up one level. Paths are looked up in the scan result, never on the disk.

## Command line and MCP

The owner asked for a way to let an AI model fetch the same information without the window. `disk-viewer-cli.exe` is a console program installed next to the app. It uses the same engine and the same saved scans, and never starts WebView2. Like the app, it only reads disks.

```
disk-viewer-cli disks
disk-viewer-cli folder <path> [--limit N] [--refresh]
disk-viewer-cli mcp
```

- `disks` and `folder` print one JSON document to stdout and exit. Errors go to stderr with exit code 1, wrong usage with exit code 2.
- `mcp` is an MCP server over stdio with two read-only tools: `list_disks` and `open_folder({ path, limit?, refresh? })`. They return the same JSON as the commands.

```ts
disks:  { name: string, path: string, connected: boolean, total: number, free: number,
          scannedAt: number | null }[]   // date of the saved scan; path is "C:\\"
folder: { path: string, scannedAt: number | null, ...Folder }   // Folder as above; null while a first scan runs
```

- `path` is a normal Windows path such as `C:\Users`, matched without regard to case. It is looked up in the scan, never on the disk. For a disk that isn't connected, use the `path` that `disks` gives.
- `limit` is the number of rows, 20 by default and 100 at most. The others are added to `rest`.
- A saved scan answers at once, whatever its age: `scannedAt` tells the model how old it is, and `refresh` scans the disk again first. A disk without a saved scan is scanned first.
- The commands wait for a scan to end. An MCP call waits 20 seconds at most, then returns what is known with `complete: false` while the scan goes on; calling again without `refresh` gets the rest.
- `disks` never starts a scan.

## Done when

- Every connected disk is listed, and its fullness matches what the operating system reports.
- Opening folders leads to the largest items, sorted by size, and the path leads back.
- The 90% state, a disconnected disk and an unreadable folder all display correctly.
- The window stays responsive during a scan.
- Nothing on the scanned disks is changed.
- Everything works with the keyboard alone.
