//! Desktop interface.
//!
//! [`Gui`] holds the state. Scans, drive queries, searches, file dialogs and
//! exports run on other threads and answer over channels read in `poll`, so
//! drawing never waits for the disk.

mod insights;
mod lang;
mod theme;
mod treemap;
mod views;
mod widgets;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, Key, ViewportBuilder};

use crate::analyzer::duplicates::{
    DuplicateJob, DuplicateOptions, DuplicateProgress, spawn_duplicates,
};
use crate::analyzer::folders::{self, FolderSort};
use crate::analyzer::large_files::{self, FileSort};
use crate::analyzer::removal::{self, Removed};
use crate::config::Config;
use crate::export::{ExportFormat, ExportOptions, default_file_name, export_to_path};
use crate::filesystem::drives::{self, Drive};
use crate::filesystem::recycle::{self, Protection, RecycleError};
use crate::models::{DuplicateReport, FolderId, FolderTree, ScanResult, Status};
use crate::scanner::{
    CancelToken, Job, JobEvent, LiveProgress, ScanJob, ScanOptions, ScanProgress, scan, spawn_scan,
};
use crate::text;
use insights::Insights;
use lang::Lang;

const SEARCH_LIMIT: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Drives,
    Overview,
    Folders,
    Files,
    Types,
    Duplicates,
    Errors,
}

/// One line of the duplicates list; groups open and close.
#[derive(Debug, Clone, Copy)]
enum DuplicateRow {
    Group(usize),
    File(usize, usize),
    Link(usize, usize, usize),
}

/// A finished scan, kept until the program is closed.
struct Saved {
    result: Arc<ScanResult>,
    insights: Arc<Insights>,
    duplicates: Option<Arc<DuplicateReport>>,
}

/// One item the user wants to move to the Recycle Bin.
#[derive(Debug, Clone)]
struct Removal {
    path: PathBuf,
    bytes: u64,
    /// Number of files for a folder, `None` for a file.
    files: Option<u64>,
    /// For a duplicate: the other copies, one of which must still exist.
    copies: Option<Vec<PathBuf>>,
}

enum RemovalError {
    Recycle(RecycleError),
    LastCopy,
}

struct Remaining {
    result: ScanResult,
    insights: Insights,
    duplicates: Option<DuplicateReport>,
}

/// Removes an item and works out the results without it.
fn remove(
    item: &Removal,
    result: &ScanResult,
    duplicates: Option<&DuplicateReport>,
    recycle: Recycle,
) -> Result<Remaining, RemovalError> {
    let gone = || RemovalError::Recycle(RecycleError::NotFound);
    let verbatim = crate::filesystem::paths::to_verbatim;
    let meta = std::fs::symlink_metadata(verbatim(&item.path)).map_err(|_| gone())?;
    if meta.is_dir() != item.files.is_some() {
        return Err(gone());
    }
    if let Some(copies) = &item.copies {
        let exists = |p: &PathBuf| {
            std::fs::symlink_metadata(verbatim(p))
                .is_ok_and(|m| m.is_file() && m.len() == item.bytes)
        };
        if !copies.iter().any(exists) {
            return Err(RemovalError::LastCopy);
        }
    }
    let removed = if item.files.is_some() {
        // Counts the file types inside, which the folder tree does not know.
        let mut options = ScanOptions::new(&item.path);
        options.top_files = 0;
        let inside = scan(&options, &CancelToken::new(), &LiveProgress::default());
        Removed::Folder(inside.map(|r| r.extensions).unwrap_or_default())
    } else {
        Removed::File(item.bytes)
    };
    recycle(&item.path).map_err(RemovalError::Recycle)?;
    if std::fs::symlink_metadata(verbatim(&item.path)).is_ok() {
        return Err(RemovalError::Recycle(RecycleError::Declined));
    }
    let result = removal::from_scan(result, &item.path, &removed);
    Ok(Remaining {
        insights: Insights::new(&result),
        result,
        duplicates: duplicates.map(|d| removal::from_duplicates(d, &item.path)),
    })
}

type Recycle = fn(&Path) -> Result<(), RecycleError>;

struct Toast {
    text: String,
    error: bool,
    /// Offered as "show in folder".
    path: Option<PathBuf>,
    since: Instant,
}

type Exported = Option<Result<PathBuf, String>>;

struct Gui {
    lang: Lang,
    config: Config,
    view: View,

    drives: Vec<Drive>,
    drives_rx: Option<Receiver<Vec<Drive>>>,
    pick_rx: Option<Receiver<Option<PathBuf>>>,

    root: Option<PathBuf>,
    scan: Option<(ScanJob, ScanProgress)>,
    result: Option<Arc<ScanResult>>,
    insights: Arc<Insights>,
    /// Results of other places, and the previous result during a new scan.
    saved: Vec<Saved>,
    /// File picked in the map, as an index into the largest files.
    selected: Option<usize>,

    folder: FolderId,
    folder_sort: FolderSort,
    folder_rows: Vec<FolderId>,
    folder_query: String,
    /// Matches and their total number, while a search is active.
    folder_matches: Option<(Vec<FolderId>, usize)>,
    search_rx: Option<Receiver<(Vec<FolderId>, usize)>>,

    file_query: String,
    file_min: u64,
    file_sort: FileSort,
    file_rows: Vec<usize>,

    duplicate_min: u64,
    duplicate_job: Option<(DuplicateJob, DuplicateProgress)>,
    duplicates: Option<Arc<DuplicateReport>>,
    open_groups: HashSet<usize>,
    duplicate_rows: Vec<DuplicateRow>,

    export_rx: Option<Receiver<Exported>>,

    protection: Protection,
    /// Replaced in tests, which must not touch the real Recycle Bin.
    recycle: Recycle,
    /// Waiting for the user to confirm.
    confirm: Option<Removal>,
    removing: Option<(Removal, Receiver<Result<Remaining, RemovalError>>)>,
    toast: Option<Toast>,
}

fn background<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx
}

/// `Some(Some(value))` on an answer, `Some(None)` if the thread died.
fn poll<T>(slot: &mut Option<Receiver<T>>) -> Option<Option<T>> {
    let answer = match slot.as_ref()?.try_recv() {
        Ok(value) => Some(value),
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => None,
    };
    *slot = None;
    Some(answer)
}

fn drain<P, R>(job: &Job<P, R>, progress: &mut P) -> Option<Result<R, String>> {
    loop {
        match job.events.try_recv() {
            Ok(JobEvent::Progress(p)) => *progress = p,
            Ok(JobEvent::Finished(r)) => return Some(r.map_err(|e| e.to_string())),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => return Some(Err("worker stopped".into())),
        }
    }
}

/// Opens Explorer with the item selected. Nothing is executed or changed.
#[cfg(windows)]
fn reveal(path: &Path) {
    use std::os::windows::process::CommandExt;
    // Explorer needs exactly this quoting; `"` cannot occur in a path.
    let _ = std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn();
}

#[cfg(not(windows))]
fn reveal(_: &Path) {}

impl Gui {
    fn new(config: Config, root: Option<PathBuf>) -> Self {
        let mut gui = Self {
            lang: Lang::system(),
            view: View::Drives,
            drives: Vec::new(),
            drives_rx: Some(background(drives::list)),
            pick_rx: None,
            root: None,
            scan: None,
            result: None,
            insights: Arc::default(),
            saved: Vec::new(),
            selected: None,
            folder: FolderTree::ROOT,
            folder_sort: FolderSort::Size,
            folder_rows: Vec::new(),
            folder_query: String::new(),
            folder_matches: None,
            search_rx: None,
            file_query: String::new(),
            file_min: 0,
            file_sort: FileSort::Size,
            file_rows: Vec::new(),
            duplicate_min: config.duplicate_min_size,
            duplicate_job: None,
            duplicates: None,
            open_groups: HashSet::new(),
            duplicate_rows: Vec::new(),
            export_rx: None,
            protection: Protection::system(),
            recycle: recycle::recycle,
            confirm: None,
            removing: None,
            toast: None,
            config,
        };
        if let Some(root) = root {
            gui.start_scan(root);
        }
        gui
    }

    fn notify(&mut self, text: String, error: bool, path: Option<PathBuf>) {
        self.toast = Some(Toast {
            text,
            error,
            path,
            since: Instant::now(),
        });
    }

    /// Puts the shown result aside.
    fn save_result(&mut self) {
        if let Some(result) = self.result.take() {
            self.saved.retain(|s| s.result.root != result.root);
            self.saved.push(Saved {
                result,
                insights: std::mem::take(&mut self.insights),
                duplicates: self.duplicates.take(),
            });
        }
    }

    fn is_scanned(&self, root: &Path) -> bool {
        self.result.iter().any(|r| r.root == root)
            || self.saved.iter().any(|s| s.result.root == root)
    }

    /// Brings back a result that was put aside. Returns false if there is none.
    fn restore(&mut self, root: &Path) -> bool {
        let Some(i) = self.saved.iter().position(|s| s.result.root == root) else {
            return false;
        };
        let saved = self.saved.swap_remove(i);
        self.save_result();
        self.reset_pages();
        self.root = Some(saved.result.root.clone());
        self.result = Some(saved.result);
        self.insights = saved.insights;
        self.duplicates = saved.duplicates;
        self.open_folder(FolderTree::ROOT);
        self.update_files();
        self.list_duplicates();
        true
    }

    /// Shows the result for `root`. Scans only if there is none yet.
    fn open_root(&mut self, root: PathBuf) {
        self.view = View::Overview;
        if self.scan.is_some() {
            if self.root.as_deref() == Some(&*root) {
                return;
            }
            // Dropping the job cancels it.
            self.scan = None;
        }
        let shown = self.result.as_ref().is_some_and(|r| r.root == root);
        if shown {
            self.root = Some(root);
        } else if !self.restore(&root) {
            self.start_scan(root);
        }
    }

    fn start_scan(&mut self, root: PathBuf) {
        // Replacing a job drops it, which cancels it.
        let mut options = ScanOptions::new(&root);
        options.threads = self.config.effective_threads();
        options.top_files = self.config.top_files;
        self.scan = Some((spawn_scan(options), ScanProgress::default()));
        self.root = Some(root);
        self.view = View::Overview;
        self.save_result();
        self.reset_pages();
    }

    fn reset_pages(&mut self) {
        self.selected = None;
        self.duplicate_job = None;
        self.open_groups.clear();
        self.duplicate_rows.clear();
        self.folder_rows.clear();
        self.file_rows.clear();
        self.folder = FolderTree::ROOT;
        self.folder_query.clear();
        self.folder_matches = None;
        self.search_rx = None;
        self.file_query.clear();
    }

    fn rescan(&mut self) {
        if let (Some(root), None) = (self.root.clone(), &self.scan) {
            self.start_scan(root);
        }
    }

    fn pick_folder(&mut self) {
        if self.pick_rx.is_none() {
            self.pick_rx = Some(background(|| rfd::FileDialog::new().pick_folder()));
        }
    }

    fn open_folder(&mut self, id: FolderId) {
        self.folder = id;
        self.selected = None;
        self.folder_query.clear();
        self.folder_matches = None;
        self.search_rx = None;
        self.sort_folders();
    }

    fn sort_folders(&mut self) {
        if let Some(r) = &self.result {
            self.folder_rows = r.tree.children(self.folder).to_vec();
            folders::sort(&r.tree, &mut self.folder_rows, self.folder_sort);
            if let Some((ids, _)) = &mut self.folder_matches {
                folders::sort(&r.tree, ids, self.folder_sort);
            }
        }
    }

    fn search_folders(&mut self) {
        let query = self.folder_query.trim().to_string();
        self.search_rx = None;
        if query.is_empty() {
            self.folder_matches = None;
        } else if let Some(r) = self.result.clone() {
            self.search_rx = Some(background(move || {
                folders::search(&r.tree, &query, SEARCH_LIMIT)
            }));
        }
    }

    fn update_files(&mut self) {
        if let Some(r) = &self.result {
            let query = self.file_query.trim();
            self.file_rows = large_files::select(&r.largest, query, self.file_min, self.file_sort);
        }
    }

    fn start_duplicates(&mut self) {
        let Some(result) = &self.result else { return };
        let options = DuplicateOptions {
            root: result.root.clone(),
            min_size: self.duplicate_min,
            threads: self.config.effective_threads(),
        };
        self.duplicates = None;
        self.open_groups.clear();
        self.duplicate_rows.clear();
        self.duplicate_job = Some((spawn_duplicates(options), DuplicateProgress::default()));
    }

    fn list_duplicates(&mut self) {
        self.duplicate_rows.clear();
        let Some(report) = &self.duplicates else {
            return;
        };
        for (g, group) in report.groups.iter().enumerate() {
            self.duplicate_rows.push(DuplicateRow::Group(g));
            if self.open_groups.contains(&g) {
                for (f, file) in group.files.iter().enumerate() {
                    self.duplicate_rows.push(DuplicateRow::File(g, f));
                    let links = 0..file.hard_links.len();
                    self.duplicate_rows
                        .extend(links.map(|n| DuplicateRow::Link(g, f, n)));
                }
            }
        }
    }

    /// Asks for a file name and writes the report, all off the UI thread.
    fn export(&mut self, format: ExportFormat) {
        let (Some(scan), None) = (self.result.clone(), &self.export_rx) else {
            return;
        };
        let duplicates = self.duplicates.clone();
        let dir = self.config.export_dir.clone();
        self.export_rx = Some(background(move || {
            let ext = format.extension();
            let mut dialog = rfd::FileDialog::new()
                .add_filter(ext.to_uppercase(), &[ext])
                .set_file_name(default_file_name(&scan, format));
            if let Some(dir) = dir {
                dialog = dialog.set_directory(dir);
            }
            let path = dialog.save_file()?;
            // The dialog has already asked before replacing a file.
            let options = ExportOptions::default();
            let written =
                export_to_path(&scan, duplicates.as_deref(), format, &options, &path, true);
            Some(written.map(|()| path).map_err(|e| e.to_string()))
        }));
    }

    /// Asks for confirmation before anything is removed.
    fn ask_removal(&mut self, item: Removal) {
        if self.protection.covers(&item.path) {
            let text = self.lang.recycle_error(&RecycleError::Protected);
            self.notify(text, true, None);
        } else if self.removing.is_none() && self.scan.is_none() {
            self.confirm = Some(item);
        }
    }

    fn start_removal(&mut self) {
        let (Some(item), Some(result)) = (self.confirm.take(), self.result.clone()) else {
            return;
        };
        let duplicates = self.duplicates.clone();
        let recycle = self.recycle;
        let job = item.clone();
        let answer = background(move || remove(&job, &result, duplicates.as_deref(), recycle));
        self.removing = Some((item, answer));
    }

    fn poll_removal(&mut self) {
        let l = self.lang;
        let Some((item, rx)) = &self.removing else {
            return;
        };
        let answer = match rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(answer) => answer,
            Err(TryRecvError::Disconnected) => Err(RemovalError::Recycle(RecycleError::Failed(-1))),
        };
        let item = item.clone();
        self.removing = None;
        let left = match answer {
            Ok(left) => left,
            Err(RemovalError::Recycle(e)) => return self.notify(l.recycle_error(&e), true, None),
            Err(RemovalError::LastCopy) => {
                let text = l.t(
                    "No other copy exists any more, so this file was kept.",
                    "Başka kopyası kalmamış, bu yüzden dosya silinmedi.",
                );
                return self.notify(text.into(), true, None);
            }
        };
        // Folder and group numbers change, so remember what was open.
        let mut folder = self
            .result
            .as_ref()
            .map(|r| r.tree.path(self.folder))
            .unwrap_or_default();
        let open: HashSet<String> = self
            .duplicates
            .iter()
            .flat_map(|d| self.open_groups.iter().filter_map(|&g| d.groups.get(g)))
            .map(|g| g.hash.clone())
            .collect();
        while left.result.tree.find(&folder).is_none() && folder.pop() {}
        let id = left.result.tree.find(&folder).unwrap_or(FolderTree::ROOT);
        self.insights = Arc::new(left.insights);
        self.result = Some(Arc::new(left.result));
        self.duplicates = left.duplicates.map(Arc::new);
        self.open_groups = self
            .duplicates
            .iter()
            .flat_map(|d| d.groups.iter().enumerate())
            .filter(|(_, g)| open.contains(&g.hash))
            .map(|(i, _)| i)
            .collect();
        // Other results that contain the item are out of date.
        self.saved.retain(|s| {
            !item.path.starts_with(&s.result.root) && !s.result.root.starts_with(&item.path)
        });
        let query = !self.folder_query.trim().is_empty();
        self.folder = id;
        self.selected = None;
        self.folder_matches = None;
        self.sort_folders();
        if query {
            self.search_folders();
        }
        self.update_files();
        self.list_duplicates();
        let size = l.bytes(item.bytes);
        let text = match l {
            Lang::En => {
                format!("{size} moved to the Recycle Bin. Empty it to free the space.")
            }
            Lang::Tr => {
                format!("{size} Geri Dönüşüm Kutusu'na taşındı. Yerin açılması için kutuyu boşalt.")
            }
        };
        self.notify(text, false, None);
    }

    /// Takes in answers from other threads.
    fn poll(&mut self) {
        let l = self.lang;
        if let Some(answer) = poll(&mut self.drives_rx) {
            self.drives = answer.unwrap_or_default();
        }
        self.poll_removal();
        if let Some(Some(Some(path))) = poll(&mut self.pick_rx) {
            // The dialog and the scanner may spell the same folder differently.
            let path = crate::filesystem::paths::resolve_root(&path).unwrap_or(path);
            self.open_root(path);
        }
        if let Some(Some(found)) = poll(&mut self.search_rx) {
            self.folder_matches = Some(found);
            self.sort_folders();
        }
        if let Some(answer) = poll(&mut self.export_rx) {
            match answer {
                Some(Some(Ok(path))) => {
                    let text = l.t("Report saved", "Rapor kaydedildi").to_string();
                    self.notify(text, false, Some(path));
                }
                Some(Some(Err(e))) => self.notify(text::sanitize(&e), true, None),
                Some(None) => {}
                None => self.notify(l.t("Export failed", "Kaydedilemedi").into(), true, None),
            }
        }
        if let Some((job, progress)) = &mut self.scan
            && let Some(finished) = drain(job, progress)
        {
            self.scan = None;
            match finished {
                Ok(result)
                    if result.status != Status::Completed && self.is_scanned(&result.root) =>
                {
                    self.restore(&result.root);
                    let text = l.t(
                        "Scan stopped. The previous result is shown.",
                        "Tarama durduruldu. Önceki sonuç gösteriliyor.",
                    );
                    self.notify(text.into(), false, None);
                }
                Ok(result) => {
                    self.root = Some(result.root.clone());
                    // Replaces the previous result of the same place.
                    let (old, keep) = std::mem::take(&mut self.saved)
                        .into_iter()
                        .partition(|s: &Saved| s.result.root == result.root);
                    self.saved = keep;
                    // Freeing a tree with a million folders takes noticeable time.
                    let old: Vec<Saved> = old;
                    thread::spawn(move || drop(old));
                    self.insights = Arc::new(Insights::new(&result));
                    self.result = Some(Arc::new(result));
                    self.open_folder(FolderTree::ROOT);
                    self.update_files();
                }
                Err(e) => {
                    self.view = View::Drives;
                    self.notify(text::sanitize(&e), true, None);
                }
            }
        }
        if let Some((job, progress)) = &mut self.duplicate_job
            && let Some(finished) = drain(job, progress)
        {
            self.duplicate_job = None;
            match finished {
                Ok(report) => {
                    self.duplicates = Some(Arc::new(report));
                    self.list_duplicates();
                }
                Err(e) => self.notify(text::sanitize(&e), true, None),
            }
        }
        if self
            .toast
            .as_ref()
            .is_some_and(|t| t.since.elapsed() > Duration::from_secs(8))
        {
            self.toast = None;
        }
    }

    fn waiting(&self) -> bool {
        self.scan.is_some()
            || self.duplicate_job.is_some()
            || self.drives_rx.is_some()
            || self.pick_rx.is_some()
            || self.search_rx.is_some()
            || self.export_rx.is_some()
            || self.removing.is_some()
            || self.toast.is_some()
    }

    fn cancel(&mut self) {
        if let Some((job, _)) = &self.scan {
            job.cancel.cancel();
        } else if let Some((job, _)) = &self.duplicate_job {
            job.cancel.cancel();
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if self.confirm.is_some() || self.removing.is_some() {
            return;
        }
        let (rescan, cancel, up) = ctx.input(|i| {
            (
                i.key_pressed(Key::F5),
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::Backspace),
            )
        });
        if rescan {
            self.rescan();
        }
        if cancel {
            self.cancel();
        }
        if up
            && matches!(self.view, View::Folders | View::Overview)
            && ctx.memory(|m| m.focused().is_none())
            && let Some(parent) = self
                .result
                .as_ref()
                .and_then(|r| r.tree.parent(self.folder))
        {
            self.open_folder(parent);
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        self.poll();
        self.keys(ui.ctx());
        views::show(self, ui);
        if self.waiting() {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }
    }
}

impl eframe::App for Gui {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.draw(ui);
    }
}

/// Opens the window and returns when it is closed.
pub fn run(root: Option<PathBuf>) -> Result<(), String> {
    let config = Config::path()
        .and_then(|p| Config::load(&p).ok())
        .unwrap_or_default();
    let mut viewport = ViewportBuilder::default()
        .with_title("DiskScope")
        .with_inner_size([1360.0, 900.0])
        .with_min_inner_size([900.0, 600.0]);
    if let Ok(icon) =
        eframe::icon_data::from_png_bytes(include_bytes!("../../assets/diskscope.png"))
    {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "DiskScope",
        options,
        Box::new(|cc| {
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(Gui::new(config, root)))
        }),
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const VIEWS: [View; 7] = [
        View::Drives,
        View::Overview,
        View::Folders,
        View::Files,
        View::Types,
        View::Duplicates,
        View::Errors,
    ];

    fn frame(gui: &mut Gui, ctx: &egui::Context, size: [f32; 2]) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size.into())),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| gui.draw(ui));
        output.textures_delta.clear();
    }

    fn wait(gui: &mut Gui, busy: impl Fn(&Gui) -> bool) {
        let start = Instant::now();
        while busy(gui) {
            assert!(start.elapsed() < Duration::from_secs(20), "timed out");
            thread::sleep(Duration::from_millis(5));
            gui.poll();
        }
    }

    #[test]
    fn scans_a_folder_and_draws_every_view() {
        let dir = tempfile::tempdir().unwrap();
        for (name, size) in [("a/x.bin", 5000), ("b/c/y.bin", 5000), ("z.txt", 10)] {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![7; size]).unwrap();
        }
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut gui = Gui::new(Config::default(), None);
        for view in VIEWS {
            gui.view = view;
            frame(&mut gui, &ctx, [1200.0, 800.0]);
        }
        gui.start_scan(dir.path().into());
        for view in VIEWS {
            gui.view = view;
            frame(&mut gui, &ctx, [900.0, 600.0]);
        }
        wait(&mut gui, |g| g.scan.is_some());
        assert_eq!(gui.result.as_ref().unwrap().totals.files, 3);
        assert_eq!((gui.folder_rows.len(), gui.file_rows.len()), (2, 3));

        gui.duplicate_min = 1;
        gui.start_duplicates();
        wait(&mut gui, |g| g.duplicate_job.is_some());
        gui.open_groups.insert(0);
        gui.list_duplicates();
        assert_eq!(gui.duplicate_rows.len(), 3);

        for lang in [Lang::En, Lang::Tr] {
            gui.lang = lang;
            for view in VIEWS {
                gui.view = view;
                for size in [[1240.0, 800.0], [900.0, 600.0], [50.0, 40.0]] {
                    frame(&mut gui, &ctx, size);
                }
            }
        }

        gui.folder_query = "C".into();
        gui.search_folders();
        wait(&mut gui, |g| g.search_rx.is_some());
        let (found, total) = gui.folder_matches.clone().unwrap();
        assert_eq!(total, 1);
        gui.view = View::Folders;
        frame(&mut gui, &ctx, [1200.0, 800.0]);
        gui.open_folder(found[0]);
        assert!(gui.folder_matches.is_none() && gui.folder_rows.is_empty());

        gui.file_query = "BIN".into();
        gui.update_files();
        assert_eq!(gui.file_rows.len(), 2);
    }

    #[test]
    fn unusable_folder_returns_to_the_start_page() {
        let dir = tempfile::tempdir().unwrap();
        let mut gui = Gui::new(Config::default(), Some(dir.path().join("missing")));
        wait(&mut gui, |g| g.scan.is_some());
        assert_eq!(gui.view, View::Drives);
        assert!(gui.toast.as_ref().unwrap().error);
    }

    /// Presses and releases the mouse, either in separate frames like a person
    /// or within one frame like a very fast click.
    fn click(gui: &mut Gui, ctx: &egui::Context, at: [f32; 2], frames: bool) {
        click_with(gui, ctx, at, frames, Vec::new());
    }

    /// Clicks in one frame or in separate ones; `after` ends the last frame.
    fn click_with(
        gui: &mut Gui,
        ctx: &egui::Context,
        at: [f32; 2],
        frames: bool,
        after: Vec<egui::Event>,
    ) {
        let pos = egui::Pos2::from(at);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        let moved = egui::Event::PointerMoved(pos);
        let mut steps = if frames {
            vec![vec![moved], vec![button(true)], vec![button(false)]]
        } else {
            vec![vec![moved, button(true), button(false)]]
        };
        steps.last_mut().unwrap().extend(after);
        for events in steps {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    [1240.0, 800.0].into(),
                )),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| gui.draw(ui));
            output.textures_delta.clear();
        }
    }

    #[test]
    fn cancel_button_stops_a_running_scan() {
        for frames in [true, false] {
            let ctx = egui::Context::default();
            theme::apply(&ctx);
            let mut gui = Gui::new(Config::default(), None);
            // A job that runs until it is cancelled.
            let job = crate::scanner::job::spawn(
                Arc::new(crate::scanner::LiveProgress::default()),
                crate::scanner::LiveProgress::snapshot,
                |cancel, _| {
                    while !cancel.is_cancelled() {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(crate::errors::Error::Internal("stopped".into()))
                },
            );
            gui.scan = Some((job, ScanProgress::default()));
            gui.view = View::Overview;
            for _ in 0..3 {
                frame(&mut gui, &ctx, [1240.0, 800.0]);
            }
            click(&mut gui, &ctx, [1181.0, 41.0], frames);
            let cancelled = gui
                .scan
                .as_ref()
                .is_none_or(|(job, _)| job.cancel.is_cancelled());
            assert!(cancelled, "separate frames: {frames}");
        }
    }

    #[test]
    fn map_reacts_to_mouse_and_touch() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("sub").join("x.bin"), vec![1; 9000]).unwrap();
        for touch in [false, true] {
            let ctx = egui::Context::default();
            theme::apply(&ctx);
            let mut gui = Gui::new(Config::default(), Some(dir.path().into()));
            wait(&mut gui, |g| g.scan.is_some());
            let tap = |gui: &mut Gui, at: [f32; 2]| {
                for _ in 0..3 {
                    frame(gui, &ctx, [1240.0, 800.0]);
                }
                if touch {
                    click_with(gui, &ctx, at, false, vec![egui::Event::PointerGone]);
                } else {
                    click(gui, &ctx, at, true);
                }
            };
            // The title of the folder opens it, then the file fills the map.
            tap(&mut gui, [600.0, 253.0]);
            let result = gui.result.clone().unwrap();
            let open = result.tree.path(gui.folder);
            assert_eq!(open, dir.path().join("sub"), "touch: {touch}");
            tap(&mut gui, [600.0, 400.0]);
            assert_eq!(gui.selected, Some(0), "touch: {touch}");
        }
    }

    #[test]
    fn menu_works_before_the_first_scan() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut gui = Gui::new(Config::default(), None);
        frame(&mut gui, &ctx, [1240.0, 800.0]);
        for (i, view) in VIEWS.into_iter().enumerate().rev() {
            click(&mut gui, &ctx, [100.0, 95.0 + 42.0 * i as f32], true);
            assert_eq!(gui.view, view);
        }
    }

    #[test]
    fn results_stay_until_a_new_scan_is_requested() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::write(a.path().join("one"), "1").unwrap();
        let mut gui = Gui::new(Config::default(), None);
        gui.open_root(a.path().into());
        wait(&mut gui, |g| g.scan.is_some());
        gui.open_root(b.path().into());
        wait(&mut gui, |g| g.scan.is_some());
        assert_eq!(gui.result.as_ref().unwrap().totals.files, 0);

        // A file added now shows only after an explicit new scan.
        fs::write(a.path().join("two"), "2").unwrap();
        gui.open_root(a.path().into());
        assert!(gui.scan.is_none());
        assert_eq!(gui.result.as_ref().unwrap().totals.files, 1);
        assert_eq!(gui.file_rows.len(), 1);
        gui.rescan();
        wait(&mut gui, |g| g.scan.is_some());
        assert_eq!(gui.result.as_ref().unwrap().totals.files, 2);
        assert_eq!(gui.saved.len(), 1);

        // Stopping a new scan brings the finished result back.
        gui.rescan();
        gui.cancel();
        wait(&mut gui, |g| g.scan.is_some());
        let result = gui.result.as_ref().unwrap();
        assert_eq!((result.totals.files, result.status), (2, Status::Completed));
    }

    /// Stands in for the Recycle Bin in tests.
    fn delete_in_test(path: &Path) -> Result<(), RecycleError> {
        assert!(path.starts_with(std::env::temp_dir()));
        let done = if path.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        };
        done.map_err(|_| RecycleError::Failed(1))
    }

    #[test]
    fn removal_needs_confirmation_and_updates_the_results() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a/one.bin", "a/b/two.bin", "three.bin"] {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![7; 5000]).unwrap();
        }
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut gui = Gui::new(Config::default(), Some(dir.path().into()));
        gui.recycle = delete_in_test;
        wait(&mut gui, |g| g.scan.is_some());
        gui.duplicate_min = 1;
        gui.start_duplicates();
        wait(&mut gui, |g| g.duplicate_job.is_some());

        let folder = dir.path().join("a").join("b");
        let id = gui.result.as_ref().unwrap().tree.find(&folder).unwrap();
        gui.open_folder(id);
        let item = Removal {
            path: folder.clone(),
            bytes: 5000,
            files: Some(1),
            copies: None,
        };
        // Declining changes nothing.
        gui.ask_removal(item.clone());
        frame(&mut gui, &ctx, [1240.0, 800.0]);
        gui.confirm = None;
        assert!(folder.exists() && gui.removing.is_none());

        gui.ask_removal(item);
        gui.start_removal();
        frame(&mut gui, &ctx, [1240.0, 800.0]);
        wait(&mut gui, |g| g.removing.is_some());
        assert!(!folder.exists());
        let result = gui.result.clone().unwrap();
        assert_eq!((result.totals.files, result.totals.bytes), (2, 10_000));
        assert_eq!(result.tree.path(gui.folder), dir.path().join("a"));
        assert_eq!(gui.duplicates.as_ref().unwrap().groups[0].files.len(), 2);

        // The last copy of a duplicate is never removed.
        let (one, three) = (dir.path().join("a/one.bin"), dir.path().join("three.bin"));
        fs::remove_file(&three).unwrap();
        gui.ask_removal(Removal {
            path: one.clone(),
            bytes: 5000,
            files: None,
            copies: Some(vec![three]),
        });
        gui.start_removal();
        wait(&mut gui, |g| g.removing.is_some());
        assert!(one.exists() && gui.toast.as_ref().unwrap().error);
    }

    #[test]
    fn system_folders_cannot_be_chosen_for_removal() {
        let mut gui = Gui::new(Config::default(), None);
        gui.recycle = |_| panic!("must not be called");
        gui.ask_removal(Removal {
            path: std::env::var_os("SystemRoot").unwrap().into(),
            bytes: 1,
            files: Some(1),
            copies: None,
        });
        assert!(gui.confirm.is_none() && gui.toast.as_ref().unwrap().error);
    }
}
