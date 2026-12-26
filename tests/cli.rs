//! Runs the real executable.

use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use tempfile::{TempDir, tempdir};

/// Runs with a private APPDATA so that the user's settings have no influence.
fn diskscope(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_diskscope"))
        .args(args)
        .current_dir(cwd)
        .env("APPDATA", cwd.join("no-config"))
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn sample() -> TempDir {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("sub")).unwrap();
    fs::write(dir.path().join("sub/big.bin"), vec![1; 5000]).unwrap();
    fs::write(dir.path().join("copy.dat"), vec![1; 5000]).unwrap();
    fs::write(dir.path().join("small.txt"), "hi").unwrap();
    dir
}

#[test]
fn scan_prints_real_totals() {
    let dir = sample();
    let o = diskscope(dir.path(), &["scan", "."]);
    assert!(o.status.success());
    let text = stdout(&o);
    assert!(text.contains("Files:     3"), "{text}");
    assert!(text.contains("COMPLETED"));
    assert!(text.contains("sub"));
}

#[test]
fn largest_respects_top_and_min_size() {
    let dir = sample();
    let text = stdout(&diskscope(dir.path(), &["largest", ".", "--top", "1"]));
    assert_eq!(text.lines().count(), 2, "{text}");
    let text = stdout(&diskscope(
        dir.path(),
        &["largest", ".", "--min-size", "1KB"],
    ));
    assert!(text.contains("big.bin") && !text.contains("small.txt"));
}

#[test]
fn extensions_lists_groups() {
    let dir = sample();
    let text = stdout(&diskscope(dir.path(), &["extensions", "."]));
    assert!(text.contains(".bin") && text.contains(".txt"), "{text}");
}

#[test]
fn duplicates_reports_and_keeps_files() {
    let dir = sample();
    let text = stdout(&diskscope(
        dir.path(),
        &["duplicates", ".", "--min-size", "1KB"],
    ));
    assert!(
        text.starts_with("1 duplicate groups, 4.9 KB wasted"),
        "{text}"
    );
    assert!(text.contains("big.bin") && text.contains("copy.dat"));
    assert!(dir.path().join("copy.dat").exists());
}

#[test]
fn export_writes_once_and_needs_force_to_replace() {
    let dir = sample();
    let args = ["export", "sub", "--format", "json", "-o", "r.json"];
    assert!(diskscope(dir.path(), &args).status.success());
    let file = dir.path().join("r.json");
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert!(json.is_object());

    fs::write(&file, "mine").unwrap();
    assert_eq!(diskscope(dir.path(), &args).status.code(), Some(1));
    assert_eq!(fs::read_to_string(&file).unwrap(), "mine");
    let forced = [&args[..], &["--force"]].concat();
    assert!(diskscope(dir.path(), &forced).status.success());
    assert_ne!(fs::read_to_string(&file).unwrap(), "mine");
}

#[test]
fn failures_have_clear_messages_and_codes() {
    let dir = sample();
    let o = diskscope(dir.path(), &["scan", "missing"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("does not exist"));
    // No terminal: the UI must refuse instead of hanging.
    assert_eq!(diskscope(dir.path(), &[]).status.code(), Some(2));
    assert_eq!(diskscope(dir.path(), &["scan"]).status.code(), Some(2));
}

#[test]
fn version_and_help() {
    let dir = tempdir().unwrap();
    let o = diskscope(dir.path(), &["--version"]);
    assert_eq!(
        stdout(&o).trim(),
        concat!("diskscope ", env!("CARGO_PKG_VERSION"))
    );
    assert!(stdout(&diskscope(dir.path(), &["--help"])).contains("duplicates"));
}
