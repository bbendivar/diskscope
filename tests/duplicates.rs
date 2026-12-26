//! Duplicate finder tests against generated files.

use std::fs;
use std::path::{Path, PathBuf};

use diskscope::analyzer::duplicates::{DuplicateOptions, LiveDuplicates, find, spawn_duplicates};
use diskscope::models::{DuplicateReport, Status};
use diskscope::scanner::{CancelToken, JobEvent};
use tempfile::tempdir;

fn write(root: &Path, name: &str, data: &[u8]) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, data).unwrap();
    path
}

fn options(root: &Path) -> DuplicateOptions {
    DuplicateOptions {
        root: root.to_path_buf(),
        min_size: 0,
        threads: 4,
    }
}

fn run(root: &Path) -> DuplicateReport {
    find(
        &options(root),
        &CancelToken::new(),
        &LiveDuplicates::default(),
    )
    .unwrap()
}

fn names(r: &DuplicateReport) -> Vec<Vec<String>> {
    r.groups
        .iter()
        .map(|g| {
            g.files
                .iter()
                .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        })
        .collect()
}

#[test]
fn finds_groups_and_wasted_space() {
    let dir = tempdir().unwrap();
    for name in ["a/1", "b/2", "c/3"] {
        write(dir.path(), name, &[1; 100]);
    }
    write(dir.path(), "big1", &[7; 40_000]);
    write(dir.path(), "x/big2", &[7; 40_000]);
    write(dir.path(), "same-size", &[2; 100]);
    write(dir.path(), "unique", &[1; 55]);
    let live = LiveDuplicates::default();
    let r = find(&options(dir.path()), &CancelToken::new(), &live).unwrap();
    assert_eq!(r.status, Status::Completed);
    assert_eq!(names(&r), [vec!["big1", "big2"], vec!["1", "2", "3"]]);
    assert_eq!(r.wasted(), 40_000 + 200);
    assert_eq!(
        r.groups[0].hash,
        blake3::hash(&[7; 40_000]).to_hex().as_str()
    );
    assert_eq!(r.groups[1].hash, blake3::hash(&[1; 100]).to_hex().as_str());
    assert_eq!((r.files_seen, r.files_hashed), (7, 6));
    // Small files are read once; large ones once plus their 16 KB prefix.
    assert_eq!(r.bytes_hashed, 4 * 100 + 2 * (40_000 + 16_384));
    let p = live.snapshot();
    assert_eq!((p.bytes_done, p.candidates), (p.bytes_total, 6));
}

#[test]
fn compares_content_beyond_the_prefix() {
    let dir = tempdir().unwrap();
    let mut data = vec![5; 50_000];
    write(dir.path(), "a", &data);
    write(dir.path(), "b", &data);
    *data.last_mut().unwrap() = 6;
    write(dir.path(), "tail", &data);
    data[0] = 9;
    write(dir.path(), "head", &data);
    let live = LiveDuplicates::default();
    let r = find(&options(dir.path()), &CancelToken::new(), &live).unwrap();
    assert_eq!(names(&r), [["a", "b"]]);
    // "head" is ruled out by its prefix and not read any further.
    assert_eq!(r.bytes_hashed, 4 * 16_384 + 3 * 50_000);
    let p = live.snapshot();
    assert_eq!(p.bytes_done, p.bytes_total);
}

#[test]
fn hard_links_are_one_file() {
    let dir = tempdir().unwrap();
    let a = write(dir.path(), "a", &[3; 20_000]);
    fs::hard_link(&a, dir.path().join("link")).unwrap();
    assert!(run(dir.path()).groups.is_empty());

    write(dir.path(), "z-copy", &[3; 20_000]);
    let r = run(dir.path());
    assert_eq!(names(&r), [["a", "z-copy"]]);
    assert_eq!(r.groups[0].files[0].hard_links, [dir.path().join("link")]);
    assert_eq!(r.wasted(), 20_000);
}

#[test]
fn ignores_empty_and_small_files() {
    let dir = tempdir().unwrap();
    for n in ["a", "b"] {
        write(dir.path(), &format!("empty-{n}"), b"");
        write(dir.path(), &format!("small-{n}"), &[1; 99]);
        write(dir.path(), &format!("large-{n}"), &[1; 100]);
    }
    assert_eq!(run(dir.path()).groups.len(), 2);
    let mut o = options(dir.path());
    o.min_size = 100;
    let r = find(&o, &CancelToken::new(), &LiveDuplicates::default()).unwrap();
    assert_eq!(names(&r), [["large-a", "large-b"]]);
}

#[test]
fn cancelled_search_returns_no_unverified_groups() {
    let dir = tempdir().unwrap();
    write(dir.path(), "a", &[1; 100]);
    write(dir.path(), "b", &[1; 100]);
    let cancel = CancelToken::new();
    cancel.cancel();
    let r = find(&options(dir.path()), &cancel, &LiveDuplicates::default()).unwrap();
    assert_eq!(r.status, Status::Cancelled);
    assert!(r.groups.is_empty());
}

#[test]
fn cancelling_while_hashing_stops_early() {
    let dir = tempdir().unwrap();
    let data = vec![1; 32 * 1024 * 1024];
    for i in 0..6 {
        write(dir.path(), &format!("f{i}"), &data);
    }
    let cancel = CancelToken::new();
    let live = LiveDuplicates::default();
    let mut o = options(dir.path());
    o.threads = 1;
    let r = std::thread::scope(|s| {
        let worker = s.spawn(|| find(&o, &cancel, &live).unwrap());
        while live.snapshot().bytes_done == 0 && !worker.is_finished() {
            std::thread::yield_now();
        }
        cancel.cancel();
        worker.join().unwrap()
    });
    assert_eq!(r.status, Status::Cancelled);
    assert!(r.groups.is_empty());
    assert!(r.bytes_hashed < 6 * data.len() as u64);
}

#[test]
fn background_search_reports_over_channel() {
    let dir = tempdir().unwrap();
    write(dir.path(), "a", &[1; 10]);
    write(dir.path(), "b", &[1; 10]);
    let job = spawn_duplicates(options(dir.path()));
    match job.events.iter().last() {
        Some(JobEvent::Finished(Ok(r))) => assert_eq!(r.groups.len(), 1),
        _ => panic!("no result"),
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use diskscope::errors::ErrorKind;
    use std::process::Command;

    #[test]
    fn locked_file_is_reported_once_and_skipped() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempdir().unwrap();
        for name in ["a", "b", "locked"] {
            write(dir.path(), name, &[1; 100]);
        }
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(dir.path().join("locked"))
            .unwrap();
        let r = run(dir.path());
        assert_eq!(names(&r), [["a", "b"]]);
        assert_eq!(r.errors.counts.get(&ErrorKind::Locked), Some(&1));
        assert_eq!(r.errors.total(), 1);
    }

    /// Restores access when dropped so that the temp directory can be deleted.
    struct Denied(PathBuf, String);

    impl Drop for Denied {
        fn drop(&mut self) {
            let _ = Command::new("icacls")
                .arg(&self.0)
                .args(["/remove:d", &self.1])
                .output();
        }
    }

    #[test]
    fn unreadable_folder_is_reported_once() {
        let dir = tempdir().unwrap();
        write(dir.path(), "a", &[1; 100]);
        write(dir.path(), "b", &[1; 100]);
        let secret = dir.path().join("secret");
        fs::create_dir(&secret).unwrap();
        let user = String::from_utf8(Command::new("whoami").output().unwrap().stdout).unwrap();
        let denied = Denied(secret, user.trim().to_string());
        let out = Command::new("icacls")
            .arg(&denied.0)
            .args(["/deny", &format!("{}:(RD)", denied.1)])
            .output()
            .unwrap();
        assert!(out.status.success());
        let r = run(dir.path());
        assert_eq!(r.groups.len(), 1);
        assert_eq!(r.errors.counts.get(&ErrorKind::AccessDenied), Some(&1));
        assert_eq!(r.errors.total(), 1);
    }

    #[test]
    fn junctions_are_not_followed() {
        let dir = tempdir().unwrap();
        write(dir.path(), "real/file", &[1; 100]);
        let out = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(dir.path().join("alias"))
            .arg(dir.path().join("real"))
            .output()
            .unwrap();
        assert!(out.status.success());
        let r = run(dir.path());
        assert_eq!((r.files_seen, r.groups.len()), (1, 0));
    }
}
