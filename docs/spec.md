# Spec

## Goal

The owner's request: "I want to keep it barebones, I just want to track how much the disk is full, and whats taking the storage", across multiple disks.

"Track" is read as seeing the current level, not a history over time.

## The screen

There is one screen, shown in `design/mock.html`.

### Left: disks

One entry per disk, with:

- its name and the percentage used
- a bar filled to that percentage
- a note such as "766 GB free of 2 TB"

At 90% used or more, the bar and note turn orange and the note starts with "Almost full,". A disk that isn't connected shows "Not connected, last seen 12 days ago" instead.

Clicking a disk selects it and shows its top level on the right. A disk is already selected when the app opens.

### Right: what is taking the storage

- A path at the top, starting with the disk name. Clicking any part goes back to that level.
- The total used at the current level.
- One row per folder or file, largest first, with its name, its size and a bar. The largest row's bar is full width and the others are relative to it.
- Folders have a chevron, and clicking one opens it. Files can't be clicked.

### Layout and style

The two panes sit side by side, and stack when the window is narrow. Take exact colors and sizes from the mock. The main ones:

| Use | Value |
| --- | --- |
| Font | Hanken Grotesk, then Helvetica Neue, Arial |
| Text, secondary text | `#14191c`, `#465057` |
| Disk pane, selected disk | `#f1f4f5`, `#ffffff` |
| Bar track and row lines | `#d3dade` |
| Disk bar | `#465057` |
| Almost full: bar, note | `#c74600`, `#a83a00` |
| Folder bar | `#257de0` |

## Open decisions

The owner decides:

- **Operating system.** Asked, not answered yet. It affects disk detection, permissions, window style and which folders appear.

Decide after that:

- **Tech stack.** It should suit the operating system, and be able to list disks and scan large folder trees without freezing the window.

## Not covered by the mock

The mock uses fixed sample data, so these need an answer during implementation. The suggestions are starting points, not owner requirements.

| Question | Suggestion |
| --- | --- |
| What shows while a disk is being scanned? | Show disk fullness at once, and fill in folder sizes as they arrive. |
| How does the user refresh the numbers? | Scan on open, with one small refresh control. |
| What about folders the app can't read? | Skip them, keep scanning, and say that some space couldn't be read. |
| Folder sizes won't add up to the disk's used space. | Take disk fullness from the operating system, never from adding up folders. |
| How are links and hard links counted? | Don't follow symbolic links or cross into other disks. Count hard-linked files once. |
| Which size counts for a file? | Space used on disk, not the file's length. |
| Where do sizes for a disconnected disk come from? | Save the last scan locally, with its date. |
| What if a folder holds thousands of items? | Show the largest and group the rest in one row. |

## Done when

- Every connected disk is listed, and its fullness matches what the operating system reports.
- Opening folders leads to the largest items, sorted by size, and the path leads back.
- The 90% state, a disconnected disk and an unreadable folder all display correctly.
- The window stays responsive during a scan.
- Nothing on the scanned disks is changed.
- Everything works with the keyboard alone.
