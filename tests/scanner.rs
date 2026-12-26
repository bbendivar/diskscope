//! Scanner tests against generated directory trees.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use diskscope::errors::ErrorKind;
use diskscope::models::{FolderTree, ScanResult, Status};
use diskscope::scanner::{CancelToken, JobEvent, LiveProgress, ScanOptions, scan, spawn_scan};
use tempfile::{TempDir, tempdir};

fn write(root: &Path, name: &str, size: usize) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![b'x'; size]).unwrap();
}

fn run(root: &Path) -> ScanResult {
    scan(
        &ScanOptions::new(root),
        &CancelToken::new(),
        &LiveProgress::default(),
    )
    .unwrap()
}

fn sample() -> TempDir {
    let dir = tempdir().unwrap();
    write(dir.path(), "root.txt", 10);
    write(dir.path(), "a/one.bin", 1000);
    write(dir.path(), "a/deep/two.bin", 2000);
    write(dir.path(), "b/three.LOG", 500);
    write(dir.path(), "b/empty", 0);
    fs::create_dir(dir.path().join("hollow")).unwrap();
    dir
}

#[test]
fn totals_and_hierarchy() {
    let dir = sample();
    let r = run(dir.path());
    assert_eq!(r.status, Status::Completed);
    assert_eq!(
        (r.totals.files, r.totals.folders, r.totals.bytes),
        (5, 4, 3510)
    );
    assert_eq!(r.errors.total(), 0);

    let t = &r.tree;
    let root = t.get(FolderTree::ROOT);
    assert_eq!((root.files, root.folders, root.bytes), (5, 4, 3510));
    assert_eq!((root.own_files, root.own_bytes), (1, 10));
    let children: Vec<_> = t
        .children(FolderTree::ROOT)
        .iter()
        .map(|&id| {
            (
                t.get(id).name.to_str().unwrap().to_string(),
                t.get(id).bytes,
            )
        })
        .collect();
    assert_eq!(
        children,
        [("a", 3000), ("b", 500), ("hollow", 0)].map(|(n, b)| (n.to_string(), b))
    );
    let a = t.children(FolderTree::ROOT)[0];
    assert_eq!(t.path(t.children(a)[0]), dir.path().join("a").join("deep"));

    let sum: u64 = r.extensions.iter().map(|e| e.bytes).sum();
    assert_eq!(sum, 3510);
}

#[test]
fn keeps_only_the_largest_files() {
    let dir = tempdir().unwrap();
    for i in 0..200 {
        write(dir.path(), &format!("d{}/f{i}", i % 7), i);
    }
    let mut options = ScanOptions::new(dir.path());
    options.top_files = 5;
    let r = scan(&options, &CancelToken::new(), &LiveProgress::default()).unwrap();
    let sizes: Vec<_> = r.largest.iter().map(|f| f.size).collect();
    assert_eq!(sizes, [199, 198, 197, 196, 195]);
    assert!(r.largest.iter().all(|f| f.path.is_file()));
    assert_eq!(r.totals.files, 200);
}

#[test]
fn results_do_not_depend_on_thread_count() {
    let dir = tempdir().unwrap();
    for i in 0..300 {
        write(
            dir.path(),
            &format!("d{}/e{}/f{i}.x{}", i % 9, i % 4, i % 3),
            10,
        );
    }
    let result = |threads| {
        let mut o = ScanOptions::new(dir.path());
        o.threads = threads;
        o.top_files = 20;
        let r = scan(&o, &CancelToken::new(), &LiveProgress::default()).unwrap();
        (r.totals, r.extensions, r.largest)
    };
    assert_eq!(result(1), result(8));
}

#[test]
fn cancelled_before_start_returns_partial_result() {
    let dir = sample();
    let cancel = CancelToken::new();
    cancel.cancel();
    let r = scan(
        &ScanOptions::new(dir.path()),
        &cancel,
        &LiveProgress::default(),
    )
    .unwrap();
    assert_eq!(r.status, Status::Cancelled);
    assert_eq!(r.totals.files, 0);
}

#[test]
fn cancelling_a_running_scan_stops_it() {
    // One worker and many folders, so the scan is still busy when cancelled.
    let dir = tempdir().unwrap();
    for i in 0..3000 {
        fs::create_dir(dir.path().join(format!("d{i}"))).unwrap();
    }
    let live = LiveProgress::default();
    let cancel = CancelToken::new();
    let mut options = ScanOptions::new(dir.path());
    options.threads = 1;
    let r = std::thread::scope(|s| {
        let worker = s.spawn(|| scan(&options, &cancel, &live).unwrap());
        while live.folders.load(std::sync::atomic::Ordering::Relaxed) == 0 && !worker.is_finished()
        {
            std::hint::spin_loop();
        }
        cancel.cancel();
        let t = Instant::now();
        let r = worker.join().unwrap();
        assert!(t.elapsed() < Duration::from_secs(5));
        r
    });
    assert_eq!(r.status, Status::Cancelled);
}

#[test]
fn background_scan_reports_over_channel() {
    let dir = sample();
    let job = spawn_scan(ScanOptions::new(dir.path()));
    let mut finished = None;
    for event in job.events.iter() {
        if let JobEvent::Finished(r) = event {
            finished = Some(r.unwrap());
        }
    }
    assert_eq!(finished.unwrap().totals.files, 5);
}

#[test]
fn missing_root_is_an_error() {
    let dir = tempdir().unwrap();
    let r = scan(
        &ScanOptions::new(dir.path().join("nope")),
        &CancelToken::new(),
        &LiveProgress::default(),
    );
    assert!(r.is_err());
}

#[cfg(windows)]
mod windows {
    use super::*;
    use diskscope::filesystem::paths::to_verbatim;
    use std::process::Command;

    fn command(program: &str, args: &[&str]) {
        let out = Command::new(program).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{program}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn junction_loops_are_not_followed() {
        let dir = sample();
        let link = dir.path().join("a").join("loop");
        command(
            "cmd",
            &[
                "/C",
                "mklink",
                "/J",
                link.to_str().unwrap(),
                dir.path().to_str().unwrap(),
            ],
        );
        let r = run(dir.path());
        assert_eq!((r.totals.files, r.totals.folders), (5, 4));
        assert_eq!(r.totals.links_skipped, 1);
    }

    #[test]
    fn broken_junction_is_harmless() {
        let dir = sample();
        let target = dir.path().join("hollow");
        let link = dir.path().join("dangling");
        command(
            "cmd",
            &[
                "/C",
                "mklink",
                "/J",
                link.to_str().unwrap(),
                target.to_str().unwrap(),
            ],
        );
        fs::remove_dir(&target).unwrap();
        let r = run(dir.path());
        assert_eq!(r.status, Status::Completed);
        assert_eq!((r.totals.files, r.totals.links_skipped), (5, 1));
    }

    /// Restores access when dropped so that the temp directory can be deleted.
    struct Denied(String, String);

    impl Denied {
        fn new(path: &Path) -> Self {
            let out = Command::new("whoami").output().unwrap();
            let user = String::from_utf8(out.stdout).unwrap().trim().to_string();
            let path = path.to_str().unwrap().to_string();
            command("icacls", &[&path, "/deny", &format!("{user}:(RD)")]);
            Self(path, user)
        }
    }

    impl Drop for Denied {
        fn drop(&mut self) {
            let _ = Command::new("icacls")
                .args([&self.0, "/remove:d", &self.1])
                .output();
        }
    }

    #[test]
    fn access_denied_is_recorded_and_scan_continues() {
        let dir = sample();
        let _denied = Denied::new(&dir.path().join("a"));
        let r = run(dir.path());
        assert_eq!(r.status, Status::Completed);
        assert_eq!(r.errors.counts.get(&ErrorKind::AccessDenied), Some(&1));
        assert_eq!(r.errors.records[0].path, dir.path().join("a"));
        assert_eq!((r.totals.files, r.totals.bytes), (3, 510));
        let t = &r.tree;
        let a = t.ids().find(|&id| &*t.get(id).name == "a").unwrap();
        assert!(t.get(a).unreadable);
    }

    #[test]
    fn long_and_unusual_paths() {
        let dir = tempdir().unwrap();
        let mut deep = to_verbatim(dir.path());
        for _ in 0..5 {
            deep.push("n".repeat(100));
        }
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("long.dat"), [0; 77]).unwrap();
        fs::write(to_verbatim(dir.path()).join("nul"), [0; 3]).unwrap();
        fs::write(to_verbatim(dir.path()).join("dot."), [0; 4]).unwrap();
        let r = run(dir.path());
        assert_eq!((r.totals.files, r.totals.bytes), (3, 84));
        assert_eq!(r.errors.total(), 0);
        let long = &r.largest[0].path;
        assert!(long.as_os_str().len() > 500);
        assert!(!long.to_str().unwrap().starts_with(r"\\?\"));
        fs::remove_dir_all(to_verbatim(dir.path())).unwrap();
    }

    #[test]
    fn locked_files_are_still_counted() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = sample();
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(dir.path().join("a/one.bin"))
            .unwrap();
        let r = run(dir.path());
        assert_eq!((r.totals.bytes, r.errors.total()), (3510, 0));
    }
}
