# Architecture

DiskScope is a library (`src/lib.rs`) with two thin executables: `src/main.rs`
(command line and terminal) and `src/bin/diskscope-gui.rs` (desktop).

```
cli ──┐            ┌── scanner ──┐
      ├─ analyzer ─┤             ├── filesystem ── errors, models, text
ui  ──┤   export ──┘             │
gui ──┘                          │
                    config ──────┘
```

| Module | Responsibility |
| --- | --- |
| `filesystem` | Verbatim paths, drive list, cloud and hard-link metadata, Recycle Bin. Most `unsafe` Win32 calls are here; the others are in `export` (rename) and `cli/console.rs` (Ctrl+C). |
| `scanner` | `traversal` reads directories and walks in parallel, `engine` aggregates, `job` runs work in the background, `progress` and `cancellation` are shared state. |
| `analyzer` | Extension table, folder and file sorting/searching, duplicate finder, updating results after a removal. |
| `export` | JSON, CSV and TXT writers over one report schema. |
| `gui` | Desktop interface with egui: `mod` has the state, `views` the pages, `treemap` the folder map, `insights` facts computed once per result, `lang` the Turkish and English text. |
| `ui` | Terminal interface with Ratatui. State is separate from drawing. |
| `cli` | Argument parsing and non-interactive commands. |
| `models` | Result types, including `FolderTree`. |
| `config` | Settings in `%APPDATA%\diskscope\config.json`. |

## Scanning

- **Traversal.** `std::fs::read_dir` on a bounded Rayon pool, not WalkDir. On
  Windows each directory entry already has size, times and attributes, so no
  extra system call per file is needed. One task handles one directory. Workers
  take their newest task first, which keeps the queue short.
- **Aggregation.** Each worker has its own extension table and largest-files
  heap; these are merged at the end. Shared locks are taken once per directory.
- **Memory.** Files are not stored. Memory grows with the number of folders and
  distinct extensions, plus a fixed number of largest files per worker.
- **Folder totals.** Parents are always stored before their children, so one
  reverse pass adds every subtree to its parent (`FolderTree::build`).
- **Links.** Symbolic links, junctions and volume mount points are counted but
  never entered. A link given as the scan root is followed.
- **Paths.** Traversal uses `\\?\` paths: no 260 character limit, and names such
  as `nul` work. The prefix is removed before display or export.

## Background jobs

`scanner::job::spawn` runs work on its own thread and returns a `Job` with a
channel and a `CancelToken`. The channel carries about ten progress snapshots per
second (dropped when the receiver is behind) and always ends with `Finished`. A
panic in the worker arrives as an error. Dropping a `Job` cancels it.

Cancellation is checked before each directory, every 256 entries and between
hash chunks. A single blocked system call, for example on a dead network share,
cannot be interrupted, but the UI does not wait for it.

## Errors

`errors::Error` ends an operation. Problems with single entries go to `ErrorLog`,
which counts all of them and keeps details of the first 1000. When an error looks
like a disconnected drive, the root is probed; if that fails too, the scan stops
with status `Disconnected` and partial results.

## Removing items

`filesystem::recycle` is the only code that changes scanned data. It refuses
protected locations, links, paths Windows would misread and drives without a
Recycle Bin. The desktop program asks first, then works on its own thread: check
that the item (and, for a duplicate, another copy) still exists, count a folder's
file types, move it, check that it is gone. `analyzer::removal` then builds the
new result from the old one. Other kept results that overlap it are dropped.

## Duplicates

1. Walk once and count files per size.
2. Walk again and collect paths only for sizes that occur more than once. The
   second walk costs time but avoids holding every path in memory.
3. Collapse hard links, which use no extra space.
4. Hash the first 16 KB with Blake3, then the whole file only where that still
   matches. Files up to 16 KB are read once.

Online-only cloud files are skipped, because reading them would download them.
