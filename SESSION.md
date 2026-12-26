# Session notes

Last updated: 2026-12-27

## State

Version 0.1.0 has every feature of the original brief, plus a desktop program
(`diskscope-gui.exe`), which is the main interface. The code is at
https://github.com/bbendivar/diskscope. To publish a version, set it in
`Cargo.toml` and push a tag such as `v0.1.0`; GitHub tests, builds and uploads the zip.

## Verified on Windows 11

- 95 automated tests, clippy with warnings denied, and rustfmt.
- File and byte totals equal `robocopy /L /XJ` on `C:\Program Files (x86)` and
  `C:\Windows\System32`.
- The release executable in a real pseudo-terminal: scan of C:, cancel, all
  screens, search, export, duplicates, resize, and quit with terminal restored.
- The desktop program in a real window: scan of C:, cancel, all pages, folder map,
  duplicates and the report menu.
- Moving a file and a folder to the real Recycle Bin from the desktop program, with
  self-made test files: both arrived there and the totals were updated.
- Ctrl+C in command mode: partial results, exit code 130.

## Not verified

- A drive that is disconnected during a scan
- The desktop program's file dialogs and "Show in Explorer", and display scaling
  other than 100%
- Items too big for the Recycle Bin (Windows should ask first), and removing files
  that are in use
- Network drives, online-only cloud files, file systems other than NTFS
- A full disk while exporting
- The non-Windows code, which has never been compiled

## Decisions

- `read_dir` with Rayon instead of WalkDir; see ARCHITECTURE.md.
- `windows-sys` was added for drive information, file identity, race-free rename
  and Ctrl+C. It was already an indirect dependency.
- The desktop program uses `eframe`/egui (OpenGL) because it is pure Rust and fits in
  one executable, `rfd` for Windows file dialogs and `winresource` for the icon.
- Settings use JSON because `serde_json` is needed anyway.
- `docs/` from the suggested layout is not used; documents are in the root folder.
