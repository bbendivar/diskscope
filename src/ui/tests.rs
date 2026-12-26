//! UI tests: keys go into [`App`], text comes out of a [`TestBackend`].

use std::fs;
use std::path::Path;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{Duration, Instant, SystemTime};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::{TempDir, tempdir};

use super::app::{App, Modal, RunningScan, Screen};
use super::screens::duplicates::RunningDuplicates;
use super::screens::export::{ExportDialog, ExportState};
use crate::analyzer::duplicates::DuplicateProgress;
use crate::config::Config;
use crate::errors::{Error, ErrorKind, ErrorLog};
use crate::filesystem::drives::{Drive, DriveKind, Space};
use crate::models::*;
use crate::scanner::{CancelToken, Job, JobEvent, ScanProgress};

fn render(app: &mut App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    let buffer = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..height {
        for x in 0..width {
            out.push_str(buffer[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

fn screen(app: &mut App) -> String {
    render(app, 110, 30)
}

#[track_caller]
fn assert_shows(app: &mut App, wanted: &[&str]) {
    let text = screen(app);
    for w in wanted {
        assert!(text.contains(w), "missing {w:?} in:\n{text}");
    }
}

fn press(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

fn wait(app: &mut App, done: impl Fn(&App) -> bool) {
    let start = Instant::now();
    while !done(app) {
        assert!(start.elapsed() < Duration::from_secs(20), "timed out");
        app.tick();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn app() -> App {
    App::new(Config::default(), None)
}

fn sample() -> TempDir {
    let dir = tempdir().unwrap();
    for (name, size) in [
        ("games/data/world.pak", 4000),
        ("games/readme.txt", 100),
        ("music/song.mp3", 2500),
        ("notes.txt", 50),
    ] {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![0; size]).unwrap();
    }
    dir
}

/// An app that has really scanned `dir`.
fn scanned(dir: &Path) -> App {
    let mut app = app();
    app.start_scan(dir.to_path_buf());
    wait(&mut app, |a| a.result.is_some());
    app
}

type ScanEvents = SyncSender<JobEvent<ScanProgress, ScanResult>>;

/// An app with a scan whose events the test controls.
fn fake_scan(app: &mut App) -> (ScanEvents, CancelToken) {
    let (tx, events) = sync_channel(4);
    let cancel = CancelToken::new();
    app.root = Some(r"Z:\".into());
    app.screen = Screen::Dashboard;
    app.scan = Some(RunningScan {
        job: Job {
            events,
            cancel: cancel.clone(),
        },
        progress: ScanProgress::default(),
    });
    (tx, cancel)
}

fn empty_result(status: Status) -> ScanResult {
    let root = Folder::new(std::ffi::OsStr::new("Z:\\").into(), 0);
    ScanResult {
        root: "Z:\\".into(),
        started: SystemTime::now(),
        duration: Duration::from_secs(1),
        status,
        totals: Totals::default(),
        tree: FolderTree::build("Z:\\".into(), vec![root]),
        extensions: Vec::new(),
        largest: Vec::new(),
        errors: ErrorLog::default(),
    }
}

fn duplicate_report() -> DuplicateReport {
    let file = |path: &str, links: &[&str]| DuplicateFile {
        path: path.into(),
        modified: None,
        hard_links: links.iter().map(|l| l.into()).collect(),
    };
    let mut errors = ErrorLog::default();
    errors.record(ErrorKind::Locked, Path::new("busy.db"), "in use".into());
    DuplicateReport {
        root: "Z:\\".into(),
        started: SystemTime::now(),
        duration: Duration::from_secs(1),
        status: Status::Completed,
        min_size: 1,
        groups: vec![DuplicateGroup {
            size: 2048,
            hash: "ab".repeat(32),
            files: vec![
                file("one/copy.iso", &["one/link.iso"]),
                file("two/copy.iso", &[]),
            ],
        }],
        files_seen: 3,
        files_hashed: 2,
        bytes_hashed: 4096,
        cloud_skipped: 1,
        errors,
    }
}

fn drive(root: &str, space: Option<Space>) -> Drive {
    Drive {
        root: root.into(),
        label: "Data\u{1b}".into(),
        filesystem: "NTFS".into(),
        kind: DriveKind::Fixed,
        space,
    }
}

#[test]
fn every_screen_renders_at_every_size() {
    let dir = sample();
    let mut full = scanned(dir.path());
    full.duplicates.set_report(duplicate_report());
    press(&mut full, KeyCode::Char('5'));
    press(&mut full, KeyCode::Enter);
    let mut running = app();
    let (_tx, _) = fake_scan(&mut running);
    let mut drives = app();
    drives.drives = vec![
        drive("C:\\", Some(Space { total: 10, free: 4 })),
        drive("E:\\", None),
    ];
    for app in [&mut full, &mut running, &mut drives, &mut app()] {
        for key in '1'..='8' {
            press(app, KeyCode::Char(key));
            for modal in [
                None,
                Some(KeyCode::F(1)),
                Some(KeyCode::F(6)),
                Some(KeyCode::F(3)),
            ] {
                let before = app.screen;
                if let Some(key) = modal {
                    press(app, key);
                }
                for (w, h) in [
                    (1, 1),
                    (2, 40),
                    (200, 2),
                    (59, 16),
                    (60, 16),
                    (80, 25),
                    (220, 60),
                ] {
                    let text = render(app, w, h);
                    if (w, h) == (59, 16) {
                        assert!(text.contains("too small"));
                    } else if w >= 60 && h >= 16 {
                        assert!(text.contains("DISKSCOPE") && text.contains("F5 Scan"));
                        assert!((w, h) != (80, 25) || modal.is_some() || text.contains("Drives"));
                    }
                }
                app.modal = None;
                app.input = None;
                app.screen = before;
            }
        }
    }
}

#[test]
fn dashboard_shows_a_real_scan() {
    let dir = sample();
    let mut app = scanned(dir.path());
    assert_shows(
        &mut app,
        &[
            "COMPLETED",
            "Total Files",
            "games",
            "4.0 KB",
            "6.5 KB",
            "(files in this folder)",
        ],
    );
    assert_eq!(app.screen, Screen::Dashboard);
}

#[test]
fn live_progress_is_shown() {
    let mut app = app();
    let (tx, _) = fake_scan(&mut app);
    let progress = ScanProgress {
        files: 124_500,
        bytes: 3 << 30,
        current: "Z:\\Users\\me".into(),
        top_level: vec![("Users".into(), 2 << 30)],
        ..ScanProgress::default()
    };
    assert!(tx.send(JobEvent::Progress(progress)).is_ok());
    assert!(app.tick());
    assert!(!app.tick());
    assert_shows(
        &mut app,
        &[
            "SCANNING",
            "124,500",
            "3.0 GB",
            "Users",
            "66.7%",
            "Z:\\Users\\me",
        ],
    );
}

#[test]
fn folder_navigation_and_sorting() {
    let dir = sample();
    let mut app = scanned(dir.path());
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::Folders);
    press(&mut app, KeyCode::Enter); // games
    assert_shows(&mut app, &["data", "(files in this folder)", "games"]);
    press(&mut app, KeyCode::Right); // data
    press(&mut app, KeyCode::Right); // own files: nothing to open
    let tree = &app.result.as_ref().unwrap().tree;
    assert_eq!(
        tree.path(app.folders.current),
        dir.path().join("games").join("data")
    );
    press(&mut app, KeyCode::Backspace);
    press(&mut app, KeyCode::Left);
    press(&mut app, KeyCode::Left);
    assert_eq!(app.folders.current, FolderTree::ROOT);

    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter); // music
    press(&mut app, KeyCode::Backspace);
    assert_eq!(app.folders.list.selected, 1, "returns to where it was");
    press(&mut app, KeyCode::Char('s'));
    assert_shows(&mut app, &["sorted by files"]);
    press(&mut app, KeyCode::Char('S'));
    assert_shows(&mut app, &["sorted by name"]);
}

#[test]
fn folder_search_jumps_to_the_match() {
    let dir = sample();
    let mut app = scanned(dir.path());
    press(&mut app, KeyCode::F(3));
    type_text(&mut app, "DAT");
    press(&mut app, KeyCode::Enter);
    wait(&mut app, |a| a.folders.search.is_some());
    assert_shows(&mut app, &["1 match ", "data"]);
    press(&mut app, KeyCode::Enter);
    let tree = &app.result.as_ref().unwrap().tree;
    assert!(tree.path(app.folders.current).ends_with("games/data"));

    press(&mut app, KeyCode::F(3));
    type_text(&mut app, "zzz");
    press(&mut app, KeyCode::Enter);
    wait(&mut app, |a| a.folders.search.is_some());
    assert_shows(&mut app, &["No folder name contains"]);
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.screen, Screen::Folders);
    assert!(app.folders.search.is_none());
}

#[test]
fn file_search_filter_and_sort() {
    let dir = sample();
    let mut app = scanned(dir.path());
    press(&mut app, KeyCode::Char('3'));
    assert_shows(&mut app, &["world.pak", "song.mp3", "notes.txt"]);
    press(&mut app, KeyCode::F(3));
    type_text(&mut app, "txt");
    assert_eq!(app.files.rows.len(), 2, "filters while typing");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.files.rows.len(), 2);

    press(&mut app, KeyCode::Char('m'));
    type_text(&mut app, "lots");
    press(&mut app, KeyCode::Enter);
    assert!(app.input.is_some() && app.notice.is_some(), "rejected");
    for _ in 0..4 {
        press(&mut app, KeyCode::Backspace);
    }
    type_text(&mut app, "60");
    press(&mut app, KeyCode::Enter);
    assert_shows(&mut app, &["readme.txt", "at least 60 B"]);
    assert_eq!(app.files.rows.len(), 1);

    press(&mut app, KeyCode::F(3));
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.files.rows.len(), 3, "Esc clears the name filter");
    press(&mut app, KeyCode::Char('s'));
    assert_shows(&mut app, &["sorted by name"]);
}

#[test]
fn says_when_only_the_largest_files_are_kept() {
    let dir = sample();
    let mut app = App::new(
        Config {
            top_files: 2,
            ..Config::default()
        },
        None,
    );
    app.start_scan(dir.path().to_path_buf());
    wait(&mut app, |a| a.result.is_some());
    press(&mut app, KeyCode::Char('3'));
    assert_shows(&mut app, &["cover the 2 largest files"]);
}

#[test]
fn escape_cancels_then_shows_partial_result() {
    let mut app = app();
    let (tx, cancel) = fake_scan(&mut app);
    press(&mut app, KeyCode::Esc);
    assert!(cancel.is_cancelled());
    assert_shows(&mut app, &["CANCELLING"]);
    assert!(
        tx.send(JobEvent::Finished(Ok(empty_result(Status::Cancelled))))
            .is_ok()
    );
    app.tick();
    assert!(app.is_partial());
    assert_shows(&mut app, &["CANCELLED (partial results)"]);
}

#[test]
fn a_stuck_scan_can_be_abandoned() {
    let mut app = app();
    let (_tx, _) = fake_scan(&mut app);
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    assert!(app.scan.is_none());
    assert_shows(&mut app, &["IDLE", "abandoned"]);
}

#[test]
fn failures_are_reported() {
    let mut app = app();
    let dir = tempdir().unwrap();
    app.start_scan(dir.path().join("missing"));
    wait(&mut app, |a| a.scan.is_none());
    assert_shows(&mut app, &["FAILED", "does not exist"]);

    let (tx, _) = fake_scan(&mut app);
    drop(tx);
    app.tick();
    assert_shows(&mut app, &["FAILED"]);
}

#[test]
fn typing_does_not_trigger_shortcuts() {
    let mut app = app();
    press(&mut app, KeyCode::Char('p'));
    type_text(&mut app, "q1s/");
    press(&mut app, KeyCode::Tab);
    assert!(!app.should_quit());
    assert_eq!(app.screen, Screen::Drives);
    assert_shows(&mut app, &["Folder to scan: q1s/"]);
    press(&mut app, KeyCode::Esc);
    assert!(app.input.is_none());
    press(&mut app, KeyCode::Char('q'));
    assert!(app.should_quit());
}

#[test]
fn ctrl_c_quits_even_while_typing_but_altgr_types() {
    let mut app = app();
    press(&mut app, KeyCode::Char('p'));
    app.handle_key(KeyEvent::new(
        KeyCode::Char('@'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert_eq!(app.input.as_ref().unwrap().text.text(), "@");
    app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(app.should_quit());
}

#[test]
fn typed_path_is_scanned() {
    let dir = sample();
    let mut app = app();
    press(&mut app, KeyCode::Char('p'));
    type_text(&mut app, dir.path().to_str().unwrap());
    press(&mut app, KeyCode::Enter);
    wait(&mut app, |a| a.result.is_some());
    assert_eq!(app.result.as_ref().unwrap().totals.files, 4);
}

#[test]
fn duplicates_expand_and_are_dropped_by_a_rescan() {
    let dir = sample();
    let mut app = scanned(dir.path());
    app.duplicates.set_report(duplicate_report());
    press(&mut app, KeyCode::Char('5'));
    assert_shows(&mut app, &["2.0 KB wasted in 1 group", "[+] copy.iso"]);
    press(&mut app, KeyCode::Enter);
    assert_shows(
        &mut app,
        &["[-]", "one/copy.iso", "two/copy.iso", "hard link"],
    );
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        (app.duplicates.rows.len(), app.duplicates.list.selected),
        (1, 0)
    );
    press(&mut app, KeyCode::Char('6'));
    assert_shows(&mut app, &["Locked by", "busy.db", "in use"]);

    press(&mut app, KeyCode::F(5));
    assert!(app.duplicates.report.is_none() && app.result.is_none());
    wait(&mut app, |a| a.result.is_some());
}

#[test]
fn duplicate_search_cancel_and_failure() {
    let dir = sample();
    let mut app = scanned(dir.path());
    let (tx, events) = sync_channel(4);
    let cancel = CancelToken::new();
    app.duplicates.running = Some(RunningDuplicates {
        job: Job {
            events,
            cancel: cancel.clone(),
        },
        progress: DuplicateProgress::default(),
    });
    press(&mut app, KeyCode::Char('5'));
    assert_shows(&mut app, &["Comparing sizes"]);
    press(&mut app, KeyCode::Esc);
    assert!(cancel.is_cancelled());
    assert_shows(&mut app, &["Cancelling"]);
    let error = Err(Error::Internal("boom".into()));
    assert!(tx.send(JobEvent::Finished(error)).is_ok());
    app.tick();
    assert!(app.duplicates.running.is_none());
    assert_shows(&mut app, &["boom"]);
}

#[test]
fn settings_are_validated_and_saved() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.json");
    let mut app = App::new(Config::default(), Some(path.clone()));
    press(&mut app, KeyCode::Char('8'));
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "99");
    press(&mut app, KeyCode::Enter);
    assert_shows(&mut app, &["Worker threads: 099"]);
    assert_eq!(app.config.threads, 0);
    press(&mut app, KeyCode::Backspace);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.config.threads, 9);
    assert_shows(&mut app, &["not saved"]);
    press(&mut app, KeyCode::Char('s'));
    wait(&mut app, |a| !a.config_unsaved);
    assert_eq!(Config::load(&path).unwrap().threads, 9);
}

#[test]
fn export_needs_results_and_opens_a_dialog() {
    let mut app = app();
    press(&mut app, KeyCode::F(6));
    assert!(app.modal.is_none());
    assert_shows(&mut app, &["Nothing to export"]);
    let dir = sample();
    let mut app = scanned(dir.path());
    press(&mut app, KeyCode::F(6));
    press(&mut app, KeyCode::Down);
    assert_shows(&mut app, &["Export Report", "▶ CSV", "No duplicate search"]);
    press(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
}

#[test]
fn drive_labels_are_sanitized() {
    let mut app = app();
    app.drives = vec![drive("E:\\", None)];
    let text = screen(&mut app);
    assert!(text.contains("Data\u{fffd}") && text.contains("not ready"));
}
#[test]
fn export_writes_a_report_and_shows_its_path() {
    let dir = sample();
    let out = tempdir().unwrap();
    let mut app = scanned(dir.path());
    app.config.export_dir = Some(out.path().join("reports"));
    press(&mut app, KeyCode::F(6));
    press(&mut app, KeyCode::Enter);
    wait(&mut app, |a| {
        matches!(
            &a.modal,
            Some(Modal::Export(ExportDialog {
                state: ExportState::Done(_),
                ..
            }))
        )
    });
    assert_shows(&mut app, &["Report written"]);
    let files: Vec<_> = fs::read_dir(out.path().join("reports")).unwrap().collect();
    assert_eq!(files.len(), 1);
}

#[test]
fn duplicate_search_runs_for_real() {
    let dir = sample();
    fs::write(dir.path().join("copy.mp3"), vec![0; 2500]).unwrap();
    let mut app = scanned(dir.path());
    app.config.duplicate_min_size = 1;
    press(&mut app, KeyCode::Char('5'));
    assert!(app.duplicates.running.is_none(), "only starts on request");
    press(&mut app, KeyCode::Enter);
    wait(&mut app, |a| a.duplicates.report.is_some());
    assert_shows(&mut app, &["wasted in 1 group", "copy.mp3"]);
}
