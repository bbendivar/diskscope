<div align="center">

<img src="assets/diskscope.png" width="96" alt="DiskScope icon">

# DiskScope

**See what fills your disk, and clear it out safely.**

A fast disk space analyzer for Windows, written in Rust.

![Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
![Rust](https://img.shields.io/badge/Rust-2024-B7410E)
[![License: MIT](https://img.shields.io/badge/License-MIT-00A888)](LICENSE)

[Türkçe](README.tr.md)

</div>

![Overview page with a map of C:\Windows](assets/screenshots/overview.png)

## Features

- **Map of your disk.** Bigger boxes use more space. Click a folder to look inside.
- **Large files and folders** with search, sorting and a minimum size.
- **File types**, so you see whether videos, games or archives take the space.
- **Duplicate finder** that compares the content of files, not just names.
- **Safe removal.** Items go to the Recycle Bin, one at a time, after you confirm.
- **Reports** as JSON, CSV or text.
- **Turkish and English** interface.
- **Command line and terminal interface** for scripts and remote sessions.

DiskScope removes nothing on its own, and it sends nothing over the network.

![Folders page](assets/screenshots/folders.png)

## Get started

1. **[Download DiskScope](https://github.com/bbendivar/diskscope/releases/latest/download/diskscope-windows-x64.zip)** (zip, 64-bit Windows).
2. Extract the zip anywhere.
3. Run `diskscope-gui.exe`.

It needs no installer, runtime or administrator rights. The programs are not signed,
so Windows may warn about an unknown publisher.

| File | Use |
| --- | --- |
| `diskscope-gui.exe` | Desktop program with a window. Start here. |
| `diskscope.exe` | Command line and terminal interface. |

The desktop program needs a graphics driver with OpenGL 2.0 or later. Without
administrator rights some system folders cannot be read; they are listed as errors.

<details>
<summary><b>Build it yourself</b></summary>

You need [stable Rust](https://rustup.rs) and the Visual Studio C++ build tools. The
programs end up in `target\release`.

```
git clone https://github.com/bbendivar/diskscope.git
cd diskscope
cargo build --release
```

</details>

## Desktop program

Start `diskscope-gui.exe` and click a drive, or use **Choose folder**. A folder can
also be given as an argument: `diskscope-gui.exe D:\Games`.

- **Overview** shows totals, a map you can click through (bigger boxes use more
  space, one colour per top-level folder), kinds of files, and the folders and files
  most worth a look.
- **Folders** lists folders and their large files, and searches all folder names.
- **Large Files** has search, a minimum size and sorting. Double-click a file to
  show it in Explorer; right-click to copy its path.
- **File Types** shows usage by extension.
- **Duplicates** finds identical files once you start the search.
- **Unreadable** lists what could not be scanned.

To remove something, click the bin next to it, or right-click it, and confirm. It
goes to the Recycle Bin, so the space is free only after you empty that. The
results are updated without a new scan. DiskScope refuses to remove Windows
itself, drive roots, your user folder and links, and items on drives without a
Recycle Bin (network and USB sticks). It also keeps the last copy of a duplicate.

A result stays until you close the program. Clicking a scanned drive shows its
result again; only **Scan again** repeats the scan.

The interface is in Turkish or English. It follows the Windows language, and you
can switch at the bottom left. F5 scans again, Esc cancels, and Backspace goes up
one folder.

## Command line

```
diskscope scan C:
diskscope scan D:\Games --top 50
diskscope largest C:\ --top 50 --min-size 100MB --sort name
diskscope extensions C:
diskscope duplicates D: --min-size 64KB
diskscope export C:\ --format json
diskscope export C:\ --format csv --output report.csv --duplicates --all-folders
```

Common options: `--threads N`, `--verbose` (list every error), `--quiet` (no
progress). `diskscope <command> --help` shows the rest.

Results go to standard output, progress and errors to standard error. Ctrl+C
stops a scan and prints what was found so far; a second Ctrl+C ends the program.

| Exit code | Meaning |
| --- | --- |
| 0 | Completed (some items may have been unreadable) |
| 1 | Failed, or the drive was disconnected |
| 2 | Wrong usage, or no terminal for the interactive interface |
| 130 | Cancelled |

## More details

<details>
<summary><b>Terminal interface and its keys</b></summary>

Run `diskscope` and choose a drive, or `diskscope tui D:\Games` to scan at once.
The terminal must be at least 60x16 characters.

| Key | Action |
| --- | --- |
| F1 | Help |
| F2 | Choose a drive; `P` there types a folder path |
| F3 or `/` | Search files (Files screen) or folder names (elsewhere) |
| F5 | Scan again |
| F6 | Export a report |
| Esc | Cancel the scan, or go back |
| Tab, 1-8 | Switch screen |
| Enter, Backspace | Open folder, go up |
| S | Change sorting (Folders, Files); save (Settings) |
| M | Minimum file size (Files) |
| Q, Ctrl+C | Quit |

On the Duplicates screen, Enter starts the search and opens a group.

</details>

<details>
<summary><b>What reports contain</b></summary>

All formats contain scan metadata, folders, largest files, extensions and errors,
plus duplicates if you searched for them. Times are UTC.

- **JSON**: `metadata`, `folders`, `largest_files`, `extensions`, `errors` and
  optionally `duplicates`. Sizes are in bytes.
- **CSV**: one table; `record_type` says what a row describes. It is UTF-8 without
  a byte order mark, so choose UTF-8 when importing it into Excel.
- **TXT**: for reading.

Reports list the 1,000 largest folders unless you use `--all-folders`. Existing
files are not replaced unless you use `--force`.

</details>

<details>
<summary><b>What the numbers mean</b></summary>

- 1 KB is 1024 bytes, as in Windows Explorer.
- Sizes are file lengths, not space on disk. Compressed and sparse files use less
  than shown, and small files slightly more.
- A file with several hard links is counted once per link, so `C:\Windows` looks
  larger than it is. The duplicate finder does recognise hard links.
- Online-only OneDrive files count towards the total and are also shown
  separately. The duplicate finder skips them, to avoid downloading them.
- Symbolic links and junctions are counted but never followed.
- The file list keeps the 5,000 largest files (adjustable in Settings). Its
  search and filters cover only those.
- The duplicate finder ignores files below 1 MB by default. It compares size
  first and then Blake3 hashes of the content.

</details>

<details>
<summary><b>Settings</b></summary>

The Settings screen of the terminal interface stores its values in
`%APPDATA%\diskscope\config.json`. The desktop program uses them too:

| Key | Default | Meaning |
| --- | --- | --- |
| `threads` | 0 | Worker threads; 0 is automatic |
| `top_files` | 5000 | Largest files kept by the interactive interfaces |
| `duplicate_min_size` | 1048576 | Smallest file compared, in bytes |
| `export_dir` | none | Folder for reports from the interactive interfaces |

</details>

## Performance

Measured on one Windows 11 PC with 12 logical processors, scanning a system drive
with 1.68 million files in 300,000 folders:

| Run | Time |
| --- | --- |
| First scan | 25.6 s |
| Repeated scan, folder data cached by Windows | 5.5 s |

Memory peaked at 77 MB while keeping the 5,000 largest files. These are single
runs, not a benchmark; your results will differ.

## Development

```
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

[ARCHITECTURE.md](ARCHITECTURE.md) explains how it works, [AGENTS.md](AGENTS.md) has
the rules for changes and [ROADMAP.md](ROADMAP.md) lists ideas.

## License

[MIT](LICENSE)
