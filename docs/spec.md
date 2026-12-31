# Spec

## Goal

The owner's request: "I want to keep it barebones, I just want to track how much the disk is full, and whats taking the storage", across multiple disks.

"Track" is read as seeing the current level, not a history over time.

## The screen

There is one screen. `docs/screenshot.png` shows it with invented data.

### Left: disks

One entry per disk, with:

- a disk icon, its name and the percentage used, with a small spinner while it is being scanned
- a bar filled to that percentage
- a note such as "766 GB free of 2 TB"

At 90% used or more, the bar is drawn in the strong tone. A connected disk's note starts with "Almost full," and has an alert icon. A disk that isn't connected shows "Not connected, last seen 12 days ago" instead, with a disconnected-drive icon and a dimmed bar.

Clicking a disk selects it and shows its top level on the right. A disk is already selected when the app opens.

### Right: what is taking the storage

- A path at the top, starting with the disk name. Clicking any part goes back to that level.
- Two buttons next to the total: Open in Explorer shows the current folder in File Explorer (only while the disk is connected), and Refresh scans the disk again.
- The total used at the current level, in large type.
- A meter of the whole disk, with a legend. Inside a folder, the folder's part is drawn at full strength and the other used space in a softer tone.
- A line that moves while the disk is being scanned.
- One row per folder or file, largest first, with an icon, its name, a bar, its share of the current level and its size. The largest row's bar is full width and the others are relative to it.
- Folders have a chevron, and clicking one opens it. Files have no chevron and can't be opened. The row that groups the rest is dimmed.

### Layout and style

Dark only. The colours, sizes and widgets come from the tokens and widgets of blood-ui-kit (`vendor/blood-ui-kit/kit/tokens.blood`), not from values in the app.

The window opens at 1100 x 720 and is never smaller than 900 x 600. The disks stay on the left at every width: their column is between 262 and 340 px wide, and the folder takes the rest. Below 1000 px wide the kit uses its narrow sizes, such as smaller buttons and gutters.

| Part | Widget |
| --- | --- |
| Title bar | `bar` |
| Disks | `list`, with a `meter` per disk and a `spinner` while it scans |
| Path | `crumbs` |
| Total | `h1`, with the words under it |
| Refresh, Open in Explorer | `button`, with a tip when disabled |
| Gauge of the disk | `meter`, with a legend |
| Rows of the folder | `list`, with `icon`, `meter` and words |
| Nothing to show, folder without items | `empty` |
| Looking for disks | `spinner` and words |

Motion is short and comes from the kit's motion tokens.

## Decisions

- **Operating system:** Windows 10 and 11. Chosen by the owner.
- **Tech stack:** Blood 0.0.24 with blood-ui-kit for the window. Rust for the engine, linked into the app as a static library through a C interface. No WebView2, Tauri or Node.

The app settles what it leaves open like this:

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

The window calls the C functions of `engine/src/ffi.rs` and reads the state as JSON. Nothing in them waits for a disk: the engine's worker thread does the waiting. The window checks `dv_version` on each turn of its loop, and reads `dv_state` again when it has changed. It checks more often while a scan runs. All sizes are bytes, all times are Unix milliseconds. The engine starts the scans on launch by itself.

```c
void*    dv_open(void)                                 // starts the engine; one handle per window
void     dv_close(void* handle)
void     dv_go(void* handle, u8* json, size_t len)     // {"disk": id, "path": [names]}: where the user wants to be
void     dv_scan(void* handle)                         // scans the disk that is shown again
void     dv_explore(void* handle)                      // opens the folder that is shown in File Explorer
void     dv_poke(void* handle)                         // loads again now, e.g. when the window comes to the front
uint64_t dv_version(void* handle)                      // changes when the state does
size_t   dv_state(void* handle, u8* out, size_t cap)   // writes the state if it fits in cap bytes; returns its length
```

The state is one JSON object. `version` is added by the engine, and `disk`, `path`, `folder` and `notice` are the place shown and what it holds:

```ts
type State = {
  version: number
  ready: boolean          // false until the first answer
  disks: Disk[]           // connected first, by drive letter; the system disk leads
  disk: string | null     // id of the disk shown
  path: string[]          // the folder shown; [] is the top level
  folder: Folder | null
  problem: string | null  // e.g. "No disks found."
  notice: { id: number, text: string } | null  // e.g. "This folder is no longer there."
}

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

A path that is no longer in the scan falls back to its nearest parent that is there, and a disk that is not there gives the first disk, from its top. Paths are looked up in the scan result, never on the disk.

## Command line and MCP

The owner asked for a way to let an AI model fetch the same information without the window. `disk-viewer-cli.exe` is a console program installed next to the app. It uses the same engine and the same saved scans, and never opens a window. Like the app, it only reads disks.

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
