//! Application state and key handling. Nothing here blocks: scans, exports,
//! drive queries and settings writes run on other threads and answer over
//! channels that [`App::tick`] drains.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;

use super::screens::duplicates::{Duplicates, RunningDuplicates};
use super::screens::export::{ExportDialog, ExportState};
use super::screens::folder_browser::{FolderBrowser, SEARCH_LIMIT, SearchResults};
use super::screens::large_files::LargeFiles;
use super::screens::settings::Setting;
use super::screens::{errors, help};
use super::widgets::input::TextInput;
use super::widgets::table::ListState;
use crate::analyzer::duplicates::{DuplicateOptions, DuplicateProgress, spawn_duplicates};
use crate::analyzer::folders;
use crate::config::Config;
use crate::errors::{Error, Result};
use crate::export::{ExportFormat, ExportOptions, default_file_name, export_to_path};
use crate::filesystem::drives::{self, Drive, Space};
use crate::models::{FolderId, FolderTree, ScanResult, Status};
use crate::scanner::{Job, JobEvent, ScanJob, ScanOptions, ScanProgress, spawn_scan};
use crate::text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Dashboard,
    Folders,
    Files,
    Extensions,
    Duplicates,
    Errors,
    Drives,
    Settings,
}

impl Screen {
    pub const ALL: [Self; 8] = [
        Self::Dashboard,
        Self::Folders,
        Self::Files,
        Self::Extensions,
        Self::Duplicates,
        Self::Errors,
        Self::Drives,
        Self::Settings,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Dashboard => "Dashboard",
            Self::Folders => "Folders",
            Self::Files => "Files",
            Self::Extensions => "Extensions",
            Self::Duplicates => "Duplicates",
            Self::Errors => "Errors",
            Self::Drives => "Drives",
            Self::Settings => "Settings",
        }
    }

    pub(super) fn hint(self) -> &'static str {
        match self {
            Self::Dashboard => "Enter Browse folders  Tab Next screen",
            Self::Folders => "Enter Open  Backspace Up  S Sort  F3 Search",
            Self::Files => "S Sort  M Minimum size  F3 Search",
            Self::Extensions | Self::Errors => "Up/Down Move  Tab Next screen",
            Self::Duplicates => "Enter Start or open group  R Search again  Esc Cancel",
            Self::Drives => "Enter Scan drive  P Type a path  R Refresh",
            Self::Settings => "Enter Edit  S Save",
        }
    }

    fn step(self, by: usize) -> Self {
        let at = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(at + by) % Self::ALL.len()]
    }
}

pub(super) enum Modal {
    Help { scroll: u16 },
    Export(ExportDialog),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InputKind {
    Path,
    FolderSearch,
    FileSearch,
    MinSize,
    Setting(Setting),
}

pub(super) struct Input {
    pub kind: InputKind,
    pub text: TextInput,
}

impl Input {
    pub fn label(&self) -> &'static str {
        match self.kind {
            InputKind::Path => "Folder to scan",
            InputKind::FolderSearch => "Search folder names",
            InputKind::FileSearch => "Search file names",
            InputKind::MinSize => "Minimum size (such as 100MB)",
            InputKind::Setting(s) => s.label(),
        }
    }
}

pub(super) struct RunningScan {
    pub job: ScanJob,
    pub progress: ScanProgress,
}

/// Query, listed folders, total matches.
type SearchReply = (String, Vec<FolderId>, usize);

pub struct App {
    pub(super) config: Config,
    config_path: Option<PathBuf>,
    pub(super) config_unsaved: bool,
    pub(super) screen: Screen,
    pub(super) modal: Option<Modal>,
    pub(super) input: Option<Input>,
    /// One-line message, shown until the next key press.
    pub(super) notice: Option<String>,

    pub(super) root: Option<PathBuf>,
    pub(super) space: Option<Space>,
    pub(super) scan: Option<RunningScan>,
    scan_failed: bool,
    pub(super) result: Option<Arc<ScanResult>>,

    pub(super) drives: Vec<Drive>,
    pub(super) drive_list: ListState,
    pub(super) folders: FolderBrowser,
    pub(super) files: LargeFiles,
    pub(super) extension_list: ListState,
    pub(super) duplicates: Duplicates,
    pub(super) error_list: ListState,
    pub(super) setting_list: ListState,

    drives_rx: Option<Receiver<Vec<Drive>>>,
    space_rx: Option<Receiver<Option<Space>>>,
    search_rx: Option<Receiver<SearchReply>>,
    export_rx: Option<Receiver<std::result::Result<PathBuf, String>>>,
    save_rx: Option<Receiver<std::result::Result<(), String>>>,

    quit: bool,
    /// The user was told that quitting would abort an export or a save.
    quit_warned: bool,
}

/// Runs `work` on its own thread. A panic closes the channel.
fn background<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx
}

/// Takes the answer of a [`background`] call and clears the slot when the
/// thread is done. `Some(Err(()))` means it crashed.
fn poll<T>(slot: &mut Option<Receiver<T>>) -> Option<std::result::Result<T, ()>> {
    let answer = match slot.as_ref()?.try_recv() {
        Ok(value) => Ok(value),
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err(()),
    };
    *slot = None;
    Some(answer)
}

/// Drains a job's channel: updates `progress` and returns the final result
/// once there is one. The flag tells whether anything arrived.
fn drain<P, R>(job: &Job<P, R>, progress: &mut P) -> (bool, Option<Result<R>>) {
    let mut changed = false;
    loop {
        match job.events.try_recv() {
            Ok(JobEvent::Progress(p)) => {
                *progress = p;
                changed = true;
            }
            Ok(JobEvent::Finished(result)) => return (true, Some(result)),
            Err(TryRecvError::Empty) => return (changed, None),
            Err(TryRecvError::Disconnected) => {
                let e = Error::Internal("the worker stopped without a result".into());
                return (true, Some(Err(e)));
            }
        }
    }
}

impl App {
    /// `config_path` is where settings are saved; `None` disables saving.
    pub fn new(config: Config, config_path: Option<PathBuf>) -> Self {
        Self {
            config,
            config_path,
            config_unsaved: false,
            screen: Screen::Drives,
            modal: None,
            input: None,
            notice: None,
            root: None,
            space: None,
            scan: None,
            scan_failed: false,
            result: None,
            drives: Vec::new(),
            drive_list: ListState::default(),
            folders: FolderBrowser::default(),
            files: LargeFiles::default(),
            extension_list: ListState::default(),
            duplicates: Duplicates::default(),
            error_list: ListState::default(),
            setting_list: ListState::default(),
            drives_rx: None,
            space_rx: None,
            search_rx: None,
            export_rx: None,
            save_rx: None,
            quit: false,
            quit_warned: false,
        }
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        super::layout::draw(self, frame);
    }

    pub fn refresh_drives(&mut self) {
        if self.drives_rx.is_none() {
            self.drives_rx = Some(background(drives::list));
        }
    }

    pub(super) fn drives_loading(&self) -> bool {
        self.drives_rx.is_some()
    }

    /// Starts scanning `root`, replacing any running scan and old results.
    pub fn start_scan(&mut self, root: PathBuf) {
        self.discard_results();
        let mut options = ScanOptions::new(&root);
        options.threads = self.config.effective_threads();
        options.top_files = self.config.top_files;
        self.scan = Some(RunningScan {
            job: spawn_scan(options),
            progress: ScanProgress::default(),
        });
        let path = root.clone();
        self.space_rx = Some(background(move || drives::space(&path)));
        self.root = Some(root);
        self.screen = Screen::Dashboard;
    }

    fn discard_results(&mut self) {
        // Dropping a job cancels it.
        self.scan = None;
        self.scan_failed = false;
        self.space = None;
        self.search_rx = None;
        let old = (self.result.take(), std::mem::take(&mut self.duplicates));
        thread::spawn(move || drop(old));
        self.folders = FolderBrowser {
            sort: self.folders.sort,
            ..FolderBrowser::default()
        };
        self.files = LargeFiles {
            sort: self.files.sort,
            ..LargeFiles::default()
        };
        self.extension_list = ListState::default();
        self.error_list = ListState::default();
    }

    pub fn cancel_all(&mut self) {
        if let Some(scan) = &self.scan {
            scan.job.cancel.cancel();
        }
        if let Some(running) = &self.duplicates.running {
            running.job.cancel.cancel();
        }
    }

    pub(super) fn status_text(&self) -> String {
        match (&self.scan, &self.result) {
            (Some(scan), _) if scan.job.cancel.is_cancelled() => "CANCELLING".into(),
            (Some(_), _) => "SCANNING".into(),
            (None, Some(result)) => result.status.label().into(),
            (None, None) if self.scan_failed => "FAILED".into(),
            (None, None) => "IDLE".into(),
        }
    }

    pub(super) fn is_partial(&self) -> bool {
        self.scan_failed
            || self.scan.is_none()
                && self
                    .result
                    .as_ref()
                    .is_some_and(|r| r.status != Status::Completed)
    }

    // ----- background answers -----

    /// Takes in whatever background work has sent. Returns true if the
    /// screen needs to be redrawn.
    pub fn tick(&mut self) -> bool {
        let mut changed = false;
        if let Some(answer) = poll(&mut self.drives_rx) {
            changed = true;
            match answer {
                Ok(drives) => self.drives = drives,
                Err(()) => self.notice = Some("Could not list drives".into()),
            }
        }
        if let Some(answer) = poll(&mut self.space_rx) {
            changed = true;
            self.space = answer.ok().flatten();
        }
        if let Some(answer) = poll(&mut self.search_rx) {
            changed = true;
            match answer {
                Ok((query, ids, total)) => {
                    self.notice = None;
                    self.folders.search = Some(SearchResults {
                        query,
                        ids,
                        total,
                        list: ListState::default(),
                    });
                }
                Err(()) => self.notice = Some("Search failed".into()),
            }
        }
        if let Some(answer) = poll(&mut self.save_rx) {
            changed = true;
            self.notice = Some(match answer {
                Ok(Ok(())) => {
                    self.config_unsaved = false;
                    "Settings saved".into()
                }
                Ok(Err(e)) => format!("Settings not saved: {e}"),
                Err(()) => "Settings not saved".into(),
            });
        }
        if let Some(answer) = poll(&mut self.export_rx) {
            changed = true;
            let outcome = answer.unwrap_or_else(|()| Err("the export crashed".into()));
            if let Some(Modal::Export(dialog)) = &mut self.modal {
                dialog.state = ExportState::Done(outcome);
            } else {
                self.notice = Some(match outcome {
                    Ok(path) => format!("Report written: {}", text::path(&path)),
                    Err(e) => format!("Export failed: {}", text::sanitize(&e)),
                });
            }
        }
        changed | self.tick_scan() | self.tick_duplicates()
    }

    fn tick_scan(&mut self) -> bool {
        let Some(scan) = &mut self.scan else {
            return false;
        };
        let (changed, finished) = drain(&scan.job, &mut scan.progress);
        match finished {
            Some(Ok(result)) => self.show_result(result),
            Some(Err(e)) => {
                self.scan = None;
                self.scan_failed = true;
                self.notice = Some(text::sanitize(&e.to_string()));
            }
            None => {}
        }
        changed
    }

    fn show_result(&mut self, result: ScanResult) {
        self.scan = None;
        self.root = Some(result.root.clone());
        self.folders.open(&result.tree, FolderTree::ROOT, None);
        self.files.update(&result);
        self.result = Some(Arc::new(result));
    }

    fn tick_duplicates(&mut self) -> bool {
        let Some(running) = &mut self.duplicates.running else {
            return false;
        };
        let (changed, finished) = drain(&running.job, &mut running.progress);
        if let Some(result) = finished {
            self.duplicates.running = None;
            match result {
                Ok(report) => self.duplicates.set_report(report),
                Err(e) => {
                    self.notice = Some(format!(
                        "Duplicate search failed: {}",
                        text::sanitize(&e.to_string())
                    ))
                }
            }
        }
        changed
    }

    // ----- keys -----

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL {
            self.quit = true;
            return;
        }
        self.notice = None;
        if self.input.is_some() {
            self.input_key(key);
        } else if self.modal.is_some() {
            self.modal_key(key.code);
        } else {
            self.main_key(key);
        }
    }

    fn input_key(&mut self, key: KeyEvent) {
        let Some(input) = &mut self.input else { return };
        match key.code {
            KeyCode::Esc => {
                let kind = input.kind;
                self.input = None;
                if kind == InputKind::FileSearch {
                    self.set_file_query(String::new());
                }
            }
            KeyCode::Enter => {
                let (kind, text) = (input.kind, input.text.text());
                if let Err(e) = self.submit(kind, &text) {
                    // Keep the input open so the value can be corrected.
                    self.notice = Some(e);
                }
            }
            _ => {
                let changed = input.text.handle_key(key);
                if changed && input.kind == InputKind::FileSearch {
                    let query = input.text.text();
                    self.set_file_query(query);
                }
            }
        }
    }

    fn submit(&mut self, kind: InputKind, text: &str) -> std::result::Result<(), String> {
        match kind {
            InputKind::Path => {
                if !text.trim().is_empty() {
                    self.start_scan(PathBuf::from(text));
                }
            }
            InputKind::FolderSearch => self.search_folders(text.trim().to_string()),
            InputKind::FileSearch => {}
            InputKind::MinSize => {
                self.files.min_size = if text.trim().is_empty() {
                    0
                } else {
                    text::parse_size(text)?
                };
                if let Some(result) = &self.result {
                    self.files.update(result);
                }
            }
            InputKind::Setting(setting) => {
                let before = self.config.clone();
                setting.apply(text, &mut self.config)?;
                self.config_unsaved |= self.config != before;
            }
        }
        self.input = None;
        Ok(())
    }

    fn set_file_query(&mut self, query: String) {
        self.files.query = query;
        if let Some(result) = &self.result {
            self.files.update(result);
        }
    }

    fn search_folders(&mut self, query: String) {
        let Some(result) = self.result.clone() else {
            return;
        };
        if query.is_empty() {
            self.folders.search = None;
            return;
        }
        self.notice = Some("Searching...".into());
        self.search_rx = Some(background(move || {
            let (ids, total) = folders::search(&result.tree, &query, SEARCH_LIMIT);
            (query, ids, total)
        }));
    }

    fn ask(&mut self, kind: InputKind, text: &str) {
        self.input = Some(Input {
            kind,
            text: TextInput::new(text),
        });
    }

    fn modal_key(&mut self, key: KeyCode) {
        match &mut self.modal {
            Some(Modal::Help { scroll }) => match key {
                KeyCode::Up => *scroll = scroll.saturating_sub(1),
                KeyCode::Down => *scroll = (*scroll + 1).min(help::LINES as u16),
                KeyCode::Esc | KeyCode::Enter | KeyCode::F(1) | KeyCode::Char('q') => {
                    self.modal = None;
                }
                _ => {}
            },
            Some(Modal::Export(dialog)) => {
                let last = ExportFormat::ALL.len() - 1;
                match (key, &dialog.state) {
                    (KeyCode::Up, ExportState::Choosing) => {
                        dialog.format = dialog.format.saturating_sub(1);
                    }
                    (KeyCode::Down, ExportState::Choosing) => {
                        dialog.format = (dialog.format + 1).min(last);
                    }
                    (KeyCode::Enter, ExportState::Choosing) => {
                        let format = ExportFormat::ALL[dialog.format];
                        dialog.state = ExportState::Writing;
                        self.start_export(format);
                    }
                    (KeyCode::Enter, ExportState::Done(_)) | (KeyCode::Esc, _) => {
                        self.modal = None;
                    }
                    _ => {}
                }
            }
            None => {}
        }
    }

    fn start_export(&mut self, format: ExportFormat) {
        let Some(scan) = self.result.clone() else {
            return;
        };
        let duplicates = self.duplicates.report.clone();
        let dir = self.config.export_dir.clone();
        self.export_rx = Some(background(move || {
            let write = || -> Result<PathBuf> {
                if let Some(dir) = &dir {
                    std::fs::create_dir_all(dir)
                        .map_err(|e| Error::io(format!("cannot create {}", dir.display()), e))?;
                }
                let path = dir
                    .as_deref()
                    .unwrap_or(Path::new("."))
                    .join(default_file_name(&scan, format));
                let path = std::path::absolute(&path).unwrap_or(path);
                export_to_path(
                    &scan,
                    duplicates.as_deref(),
                    format,
                    &ExportOptions::default(),
                    &path,
                    false,
                )?;
                Ok(path)
            };
            write().map_err(|e| e.to_string())
        }));
    }

    fn main_key(&mut self, key: KeyEvent) {
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let code = match key.code {
            KeyCode::Char(_) if !plain => return,
            // Letter commands work with Shift and Caps Lock too.
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            code => code,
        };
        match code {
            KeyCode::F(1) => self.modal = Some(Modal::Help { scroll: 0 }),
            KeyCode::F(2) => {
                self.screen = Screen::Drives;
                self.refresh_drives();
            }
            KeyCode::F(3) | KeyCode::Char('/') => self.open_search(),
            KeyCode::F(5) => self.rescan(),
            KeyCode::F(6) => self.open_export(),
            KeyCode::Esc => self.back(),
            KeyCode::Tab => self.screen = self.screen.step(1),
            KeyCode::BackTab => self.screen = self.screen.step(Screen::ALL.len() - 1),
            KeyCode::Char(c @ '1'..='8') => {
                self.screen = Screen::ALL[c as usize - '1' as usize];
            }
            KeyCode::Char('q') => self.request_quit(),
            _ => self.screen_key(code),
        }
    }

    fn request_quit(&mut self) {
        if (self.export_rx.is_some() || self.save_rx.is_some()) && !self.quit_warned {
            self.quit_warned = true;
            self.notice = Some("Still writing a file. Press Q again to quit anyway.".into());
        } else {
            self.quit = true;
        }
    }

    fn rescan(&mut self) {
        if self.scan.is_some() {
            self.notice = Some("A scan is running. Esc cancels it.".into());
        } else if let Some(root) = self.root.clone() {
            self.start_scan(root);
        } else {
            self.screen = Screen::Drives;
            self.refresh_drives();
            self.notice = Some("Choose what to scan first.".into());
        }
    }

    fn open_export(&mut self) {
        if self.result.is_none() {
            self.notice = Some("Nothing to export yet.".into());
        } else {
            let state = if self.export_rx.is_some() {
                ExportState::Writing
            } else {
                ExportState::Choosing
            };
            self.modal = Some(Modal::Export(ExportDialog { format: 0, state }));
        }
    }

    fn open_search(&mut self) {
        if self.result.is_none() {
            self.notice = Some("Nothing to search yet.".into());
        } else if self.screen == Screen::Files {
            let query = self.files.query.clone();
            self.ask(InputKind::FileSearch, &query);
        } else {
            self.screen = Screen::Folders;
            self.ask(InputKind::FolderSearch, "");
        }
    }

    fn back(&mut self) {
        if let Some(scan) = &self.scan {
            if scan.job.cancel.is_cancelled() {
                // The worker is stuck, for example on a dead network drive.
                self.scan = None;
                self.notice = Some("Scan abandoned.".into());
            } else {
                scan.job.cancel.cancel();
            }
            return;
        }
        if self.screen == Screen::Duplicates
            && let Some(running) = &self.duplicates.running
        {
            if running.job.cancel.is_cancelled() {
                self.duplicates.running = None;
                self.notice = Some("Duplicate search abandoned.".into());
            } else {
                running.job.cancel.cancel();
            }
            return;
        }
        if self.screen == Screen::Folders && self.folders.search.take().is_some() {
            return;
        }
        self.screen = Screen::Dashboard;
    }

    fn screen_key(&mut self, code: KeyCode) {
        match self.screen {
            Screen::Dashboard => {
                if code == KeyCode::Enter {
                    self.screen = Screen::Folders;
                }
            }
            Screen::Drives => match code {
                KeyCode::Enter => {
                    if let Some(drive) = self.drives.get(self.drive_list.selected) {
                        self.start_scan(drive.root.clone());
                    }
                }
                KeyCode::Char('p') => self.ask(InputKind::Path, ""),
                KeyCode::Char('r') => self.refresh_drives(),
                _ => {
                    self.drive_list.handle_key(code, self.drives.len());
                }
            },
            Screen::Settings => match code {
                KeyCode::Enter => {
                    if let Some(&setting) = Setting::ALL.get(self.setting_list.selected) {
                        let value = setting.value(&self.config);
                        self.ask(InputKind::Setting(setting), &value);
                    }
                }
                KeyCode::Char('s') => self.save_settings(),
                _ => {
                    self.setting_list.handle_key(code, Setting::ALL.len());
                }
            },
            Screen::Duplicates => self.duplicates_key(code),
            Screen::Folders | Screen::Files | Screen::Extensions | Screen::Errors => {
                self.result_key(code)
            }
        }
    }

    fn result_key(&mut self, code: KeyCode) {
        let Some(result) = &self.result else { return };
        match (self.screen, code) {
            (Screen::Folders, KeyCode::Enter | KeyCode::Right) => {
                self.folders.enter(&result.tree);
            }
            (Screen::Folders, KeyCode::Backspace | KeyCode::Left) => self.folders.up(&result.tree),
            (Screen::Folders, KeyCode::Char('s')) if self.folders.search.is_none() => {
                self.folders.next_sort(&result.tree);
            }
            (Screen::Folders, _) => {
                match &mut self.folders.search {
                    Some(search) => search.list.handle_key(code, search.ids.len()),
                    None => self.folders.list.handle_key(code, self.folders.rows.len()),
                };
            }
            (Screen::Files, KeyCode::Char('s')) => self.files.next_sort(result),
            (Screen::Files, KeyCode::Char('m')) => self.ask(InputKind::MinSize, ""),
            (Screen::Files, _) => {
                self.files.list.handle_key(code, self.files.rows.len());
            }
            (Screen::Extensions, _) => {
                self.extension_list
                    .handle_key(code, result.extensions.len());
            }
            _ => {
                let mut logs = vec![&result.errors];
                logs.extend(self.duplicates.report.as_ref().map(|r| &r.errors));
                self.error_list.handle_key(code, errors::len(&logs));
            }
        }
    }

    fn duplicates_key(&mut self, code: KeyCode) {
        if self.duplicates.running.is_some() {
            return;
        }
        match code {
            KeyCode::Enter if self.duplicates.report.is_some() => self.duplicates.toggle(),
            KeyCode::Enter | KeyCode::Char('r') => {
                let Some(result) = &self.result else {
                    self.notice = Some("Scan something first.".into());
                    return;
                };
                let options = DuplicateOptions {
                    root: result.root.clone(),
                    min_size: self.config.duplicate_min_size,
                    threads: self.config.effective_threads(),
                };
                self.duplicates = Duplicates {
                    running: Some(RunningDuplicates {
                        job: spawn_duplicates(options),
                        progress: DuplicateProgress::default(),
                    }),
                    ..Duplicates::default()
                };
            }
            _ => {
                let len = self.duplicates.rows.len();
                self.duplicates.list.handle_key(code, len);
            }
        }
    }

    fn save_settings(&mut self) {
        let Some(path) = self.config_path.clone() else {
            self.notice = Some("There is no settings folder on this system.".into());
            return;
        };
        if self.save_rx.is_none() {
            let config = self.config.clone();
            self.save_rx = Some(background(move || {
                config.save(&path).map_err(|e| e.to_string())
            }));
        }
    }
}
