//! Export tests: every format is written and read back.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use diskscope::analyzer::duplicates::{DuplicateOptions, LiveDuplicates, find};
use diskscope::errors::ErrorKind;
use diskscope::export::{
    ExportFormat, ExportOptions, default_file_name, export_to_path, write_report,
};
use diskscope::models::{DuplicateReport, FileEntry, ScanResult, Status};
use diskscope::scanner::{CancelToken, LiveProgress, ScanOptions, scan};
use tempfile::{TempDir, tempdir};

const ODD: &str = "naïve, 日本 'x'.dat";

fn sample() -> (TempDir, ScanResult, DuplicateReport) {
    let dir = tempdir().unwrap();
    let sub = dir.path().join("sub, dir");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join(ODD), [1; 300]).unwrap();
    fs::write(sub.join("copy.dat"), [1; 300]).unwrap();
    fs::write(dir.path().join("plain"), [2; 400]).unwrap();
    let mut s = scan(
        &ScanOptions::new(dir.path()),
        &CancelToken::new(),
        &LiveProgress::default(),
    )
    .unwrap();
    s.errors
        .record(ErrorKind::AccessDenied, Path::new("secret"), "no".into());
    let options = DuplicateOptions {
        root: dir.path().into(),
        min_size: 0,
        threads: 2,
    };
    let mut d = find(&options, &CancelToken::new(), &LiveDuplicates::default()).unwrap();
    d.errors
        .record(ErrorKind::Locked, Path::new("busy"), "in use".into());
    (dir, s, d)
}

fn render(s: &ScanResult, d: Option<&DuplicateReport>, f: ExportFormat) -> String {
    let mut out = Vec::new();
    write_report(&mut out, s, d, f, &ExportOptions::default()).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn json_round_trip() {
    let (dir, s, d) = sample();
    let v: serde_json::Value =
        serde_json::from_str(&render(&s, Some(&d), ExportFormat::Json)).unwrap();
    let m = &v["metadata"];
    assert_eq!(m["tool"], "DiskScope");
    assert_eq!(m["status"], "completed");
    assert_eq!(m["root"], dir.path().to_str().unwrap());
    assert_eq!((&m["files"], &m["bytes"]), (&3.into(), &1000.into()));
    assert!(m["started"].as_str().unwrap().ends_with('Z'));

    let sub = dir.path().join("sub, dir");
    assert_eq!(v["folders"][0]["path"], sub.to_str().unwrap());
    assert_eq!(v["folders"][0]["size_bytes"], 600);
    assert_eq!(v["folders"][0]["percent"], 60.0);
    assert_eq!(v["largest_files"].as_array().unwrap().len(), 3);
    assert_eq!(v["extensions"][0]["extension"], ".dat");
    assert_eq!(v["errors"]["counts"]["access_denied"], 1);
    assert_eq!(v["errors"]["records"][0]["path"], "secret");
    assert_eq!(v["duplicates"]["summary"]["wasted_bytes"], 300);
    assert_eq!(v["duplicates"]["errors"]["records"][0]["path"], "busy");
    let files = v["duplicates"]["groups"][0]["files"].as_array().unwrap();
    assert_eq!(files[1]["path"], sub.join(ODD).to_str().unwrap());

    let v: serde_json::Value = serde_json::from_str(&render(&s, None, ExportFormat::Json)).unwrap();
    assert!(v.get("duplicates").is_none());
}

#[test]
fn csv_is_one_rectangular_table() {
    let (dir, mut s, d) = sample();
    // Not possible on NTFS, but other filesystems allow it.
    let quoted = PathBuf::from("say \"hi\",\nbye");
    s.largest.push(FileEntry {
        path: quoted.clone(),
        size: 1,
        modified: None,
    });
    let text = render(&s, Some(&d), ExportFormat::Csv);
    // The default reader rejects rows of different length.
    let mut reader = csv::Reader::from_reader(text.as_bytes());
    let header = reader.headers().unwrap().clone();
    let col = |name: &str| header.iter().position(|h| h == name).unwrap();
    let rows: Vec<_> = reader.records().map(|r| r.unwrap()).collect();
    let of = |kind: &str| -> Vec<_> { rows.iter().filter(|r| &r[0] == kind).collect() };

    let sub = dir.path().join("sub, dir");
    assert_eq!(&of("folder")[0][col("path")], sub.to_str().unwrap());
    assert_eq!(&of("folder")[0][col("size_bytes")], "600");
    let files = of("file");
    assert_eq!(files.len(), 4);
    assert!(
        files
            .iter()
            .any(|r| &r[col("path")] == sub.join(ODD).to_str().unwrap())
    );
    assert_eq!(&files[3][col("path")], quoted.to_str().unwrap());
    assert_eq!(&of("extension")[0][col("name")], ".dat");
    assert_eq!(&of("error")[0][col("detail")], "no");
    assert_eq!(&of("error_count")[0][col("detail")], "1");
    let status = of("metadata")
        .into_iter()
        .find(|r| &r[col("name")] == "status")
        .unwrap();
    assert_eq!(&status[col("detail")], "completed");
    assert_eq!(&of("duplicate_error")[0][col("path")], "busy");
    let dups = of("duplicate_file");
    assert_eq!(dups.len(), 2);
    assert_eq!(dups[0][col("group")], dups[1][col("group")]);
}

#[test]
fn txt_is_readable_and_shows_partial_status() {
    let (dir, mut s, d) = sample();
    s.status = Status::Cancelled;
    s.largest[0].path = PathBuf::from("evil\u{1b}[2J");
    let text = render(&s, Some(&d), ExportFormat::Txt);
    for want in [
        "CANCELLED (partial results)",
        "1000 B (1,000 bytes)",
        "LARGEST FOLDERS (1 of 1)",
        ".dat",
        ODD,
        "2 copies of 300 B",
        "Access denied",
        dir.path().to_str().unwrap(),
    ] {
        assert!(text.contains(want), "missing {want:?} in:\n{text}");
    }
    assert!(!text.contains('\u{1b}'));
    let json: serde_json::Value =
        serde_json::from_str(&render(&s, None, ExportFormat::Json)).unwrap();
    assert_eq!(json["metadata"]["status"], "cancelled");
}

#[test]
fn limits_are_respected_and_stated() {
    let (_dir, s, _) = sample();
    let mut out = Vec::new();
    let options = ExportOptions {
        max_folders: Some(0),
        max_files: 2,
    };
    write_report(&mut out, &s, None, ExportFormat::Json, &options).unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["folders"].as_array().unwrap().len(), 0);
    assert_eq!(v["largest_files"].as_array().unwrap().len(), 2);
    assert_eq!(v["metadata"]["files_listed"], 2);
}

#[test]
fn files_are_written_atomically_and_not_overwritten() {
    let (_dir, s, _) = sample();
    let out = tempdir().unwrap();
    let path = out.path().join("r.json");
    let export = |path: &Path, overwrite| {
        export_to_path(
            &s,
            None,
            ExportFormat::Json,
            &ExportOptions::default(),
            path,
            overwrite,
        )
    };
    export(&path, false).unwrap();
    serde_json::from_slice::<serde_json::Value>(&fs::read(&path).unwrap()).unwrap();

    fs::write(&path, "mine").unwrap();
    let error = export(&path, false).unwrap_err().to_string();
    assert!(error.contains("already exists"), "{error}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "mine");
    export(&path, true).unwrap();
    assert_ne!(fs::read_to_string(&path).unwrap(), "mine");

    let error = export(&out.path().join("no/r.json"), false)
        .unwrap_err()
        .to_string();
    assert!(error.contains("does not exist"), "{error}");
    assert!(export(out.path(), true).is_err());
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 1, "leftovers");
}

#[test]
fn default_names_are_valid() {
    let (_dir, mut s, _) = sample();
    s.started = UNIX_EPOCH + Duration::from_secs(951_782_400);
    for (root, want) in [
        (r"C:\", "C"),
        (r"D:\My Games\x", "D-My-Games-x"),
        (r"\\srv\share$\", "srv-share"),
        ("/", "root"),
    ] {
        s.root = root.into();
        assert_eq!(
            default_file_name(&s, ExportFormat::Csv),
            format!("diskscope-{want}-20000229-000000.csv")
        );
    }
}
