# Notes for contributors and coding agents

Read [ARCHITECTURE.md](ARCHITECTURE.md) first. [SESSION.md](SESSION.md) has the
current state, [ROADMAP.md](ROADMAP.md) what is next.

## Commands

```
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo build --release
```

All of them must pass before a change is done.

## Rules

- Only `filesystem::recycle` may change scanned data: one item, after the user
  confirmed it in the desktop program, to the Recycle Bin. Never add permanent,
  automatic or bulk deletion. The command line and terminal only read.
- Tests replace `Gui::recycle`, so they never touch the real Recycle Bin.
- Tests use `tempfile` directories only, never real user files.
- Never show sample or invented numbers as results, and never publish a
  benchmark that was not measured.
- Never follow links during traversal.
- Send every file name through `text::path` or `text::sanitize` before printing
  it: names can contain control characters.
- Convert to `to_verbatim` before file access and `to_display` before showing.
- The desktop program is the main interface. Put new features there first, with
  Turkish and English text through `Lang::t`.
- The UI thread does no blocking filesystem work. Use `scanner::job` or a thread
  with a channel.
- Never hold per-file data for a whole scan. Drives have millions of files.
- One bad entry must not stop a scan: record it in `ErrorLog`.
- Justify every new dependency.
- Keep `unsafe` in `filesystem`, `gui/lang.rs`, `export/mod.rs` and `cli/console.rs`, with a
  `SAFETY` comment.
