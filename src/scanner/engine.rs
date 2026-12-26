//! The disk scanner: walks a directory tree once and aggregates as it goes.
//!
//! Memory use grows with the number of folders and distinct extensions, not
//! with the number of files: only the `top_files` largest files are kept.

use std::cmp::{Ordering as Order, Reverse};
use std::collections::BinaryHeap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Instant, SystemTime};

use super::traversal::{self, Entry};
use super::{CancelToken, Job, LiveProgress, ScanProgress, job};
use crate::analyzer::extensions::ExtensionTable;
use crate::errors::{Error, ErrorKind, ErrorLog, Result};
use crate::filesystem::{metadata, paths};
use crate::models::{FileEntry, Folder, FolderId, FolderTree, ScanResult, Status, Totals};
use crate::text;

#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub root: PathBuf,
    pub threads: usize,
    /// How many of the largest files to keep.
    pub top_files: usize,
}

impl ScanOptions {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            threads: traversal::default_threads(),
            top_files: 5000,
        }
    }
}

pub type ScanJob = Job<ScanProgress, ScanResult>;

/// Runs [`scan`] in the background.
pub fn spawn_scan(options: ScanOptions) -> ScanJob {
    job::spawn(
        Arc::new(LiveProgress::default()),
        LiveProgress::snapshot,
        move |cancel, live| scan(&options, cancel, live),
    )
}

/// Orders files by size, then by path so that ties are deterministic.
/// The "greatest" file is the one listed first.
#[derive(PartialEq, Eq)]
struct Ranked(FileEntry);

impl Ord for Ranked {
    fn cmp(&self, other: &Self) -> Order {
        (self.0.size, Reverse(&self.0.path)).cmp(&(other.0.size, Reverse(&other.0.path)))
    }
}

impl PartialOrd for Ranked {
    fn partial_cmp(&self, other: &Self) -> Option<Order> {
        Some(self.cmp(other))
    }
}

/// Keeps the `limit` largest files seen.
struct TopFiles {
    limit: usize,
    heap: BinaryHeap<Reverse<Ranked>>,
}

impl TopFiles {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            heap: BinaryHeap::new(),
        }
    }

    /// Cheap test that avoids building a path for most files.
    fn wants(&self, size: u64) -> bool {
        self.limit > 0
            && (self.heap.len() < self.limit
                || self.heap.peek().is_some_and(|min| size >= min.0.0.size))
    }

    fn push(&mut self, file: FileEntry) {
        self.heap.push(Reverse(Ranked(file)));
        if self.heap.len() > self.limit {
            self.heap.pop();
        }
    }
}

/// Statistics private to one worker thread, merged at the end.
struct WorkerStats {
    extensions: ExtensionTable,
    top: TopFiles,
    totals: Totals,
}

struct Task {
    path: PathBuf,
    id: FolderId,
    /// Index into `LiveProgress::top_level`.
    top_level: Option<usize>,
}

struct Shared<'a> {
    root: PathBuf,
    cancel: &'a CancelToken,
    live: &'a LiveProgress,
    disconnected: AtomicBool,
    folders: Mutex<Vec<Folder>>,
    errors: Mutex<ErrorLog>,
    workers: Vec<Mutex<WorkerStats>>,
}

/// A poisoned lock means a worker panicked; that panic is reported anyway.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared<'_> {
    fn stopped(&self) -> bool {
        self.cancel.is_cancelled() || self.disconnected.load(Relaxed)
    }

    fn record_error(&self, path: &std::path::Path, error: &std::io::Error) {
        self.live.errors.fetch_add(1, Relaxed);
        let kind = lock(&self.errors).record_io(path, error);
        // One dead network folder is not a dead drive: ask the root.
        if kind == ErrorKind::Disconnected && fs::read_dir(&self.root).is_err() {
            self.disconnected.store(true, Relaxed);
        }
    }

    fn visit(&self, worker: usize, task: Task) -> Vec<Task> {
        if self.stopped() {
            return Vec::new();
        }
        self.live.set_current(&task.path);

        let mut subfolders = Vec::new();
        let (mut own_files, mut own_bytes) = (0, 0);
        let mut failed = false;
        let mut stats = lock(&self.workers[worker]);
        let stats = &mut *stats;
        let result = traversal::read_directory(
            &task.path,
            || self.stopped(),
            |entry| match entry {
                Entry::File { name, meta } => {
                    let size = meta.len();
                    own_files += 1;
                    own_bytes += size;
                    stats.extensions.add(name, size);
                    if metadata::is_cloud_only(meta) {
                        stats.totals.cloud_files += 1;
                        stats.totals.cloud_bytes += size;
                    }
                    if stats.top.wants(size) {
                        stats.top.push(FileEntry {
                            path: paths::to_display(&task.path.join(name)),
                            size,
                            modified: meta.modified().ok(),
                        });
                    }
                }
                Entry::Folder(name) => subfolders.push(name),
                Entry::Link => stats.totals.links_skipped += 1,
                Entry::Failed { name, error } => {
                    failed = true;
                    self.record_error(&task.path.join(name), &error);
                }
            },
        );
        if let Err(error) = result {
            failed = true;
            self.record_error(&task.path, &error);
        }

        stats.totals.files += own_files;
        stats.totals.bytes += own_bytes;
        stats.totals.folders += subfolders.len() as u64;
        self.live.files.fetch_add(own_files, Relaxed);
        self.live.bytes.fetch_add(own_bytes, Relaxed);
        self.live
            .folders
            .fetch_add(subfolders.len() as u64, Relaxed);
        if let (Some(i), Some(top)) = (task.top_level, self.live.top_level.get()) {
            top[i].1.fetch_add(own_bytes, Relaxed);
        }

        let is_root = task.id == FolderTree::ROOT;
        if is_root {
            let _ = self.live.top_level.set(
                subfolders
                    .iter()
                    .map(|n| (text::sanitize(&n.to_string_lossy()), AtomicU64::new(0)))
                    .collect(),
            );
        }

        let first_id = {
            let mut folders = lock(&self.folders);
            let me = &mut folders[task.id as usize];
            me.own_files = own_files;
            me.own_bytes = own_bytes;
            me.unreadable = failed;
            let first_id = folders.len();
            folders.extend(
                subfolders
                    .iter()
                    .map(|n| Folder::new(n.as_os_str().into(), task.id)),
            );
            first_id
        };
        subfolders
            .into_iter()
            .enumerate()
            .map(|(i, name)| Task {
                path: task.path.join(name),
                id: FolderId::try_from(first_id + i).expect("more than 4 billion folders"),
                top_level: if is_root { Some(i) } else { task.top_level },
            })
            .collect()
    }
}

/// Scans `options.root` and blocks until done or cancelled. Problems with
/// individual entries end up in `ScanResult::errors`; only an unusable root
/// is an error.
pub fn scan(
    options: &ScanOptions,
    cancel: &CancelToken,
    live: &LiveProgress,
) -> Result<ScanResult> {
    let started = SystemTime::now();
    let clock = Instant::now();
    let root = paths::resolve_root(&options.root)?;
    let verbatim = paths::to_verbatim(&root);
    fs::read_dir(&verbatim)
        .map_err(|e| Error::io(format!("cannot read {}", text::path(&root)), e))?;

    let pool = traversal::thread_pool(options.threads)?;
    let shared = Shared {
        root: verbatim.clone(),
        cancel,
        live,
        disconnected: AtomicBool::new(false),
        folders: Mutex::new(vec![Folder::new(root.as_os_str().into(), FolderTree::ROOT)]),
        errors: Mutex::default(),
        workers: (0..pool.current_num_threads())
            .map(|_| {
                Mutex::new(WorkerStats {
                    extensions: ExtensionTable::default(),
                    top: TopFiles::new(options.top_files),
                    totals: Totals::default(),
                })
            })
            .collect(),
    };
    let first = Task {
        path: verbatim,
        id: FolderTree::ROOT,
        top_level: None,
    };
    traversal::walk(&pool, first, |worker, task| shared.visit(worker, task));

    let status = if shared.disconnected.load(Relaxed) {
        Status::Disconnected
    } else if cancel.is_cancelled() {
        Status::Cancelled
    } else {
        Status::Completed
    };
    let mut totals = Totals::default();
    let mut extensions = ExtensionTable::default();
    let mut top = TopFiles::new(options.top_files);
    for worker in shared.workers {
        let w = worker.into_inner().unwrap_or_else(|e| e.into_inner());
        totals.files += w.totals.files;
        totals.folders += w.totals.folders;
        totals.bytes += w.totals.bytes;
        totals.links_skipped += w.totals.links_skipped;
        totals.cloud_files += w.totals.cloud_files;
        totals.cloud_bytes += w.totals.cloud_bytes;
        extensions.merge(w.extensions);
        for Reverse(Ranked(file)) in w.top.heap {
            top.push(file);
        }
    }
    let folders = shared
        .folders
        .into_inner()
        .unwrap_or_else(|e| e.into_inner());
    Ok(ScanResult {
        tree: FolderTree::build(root.clone(), folders),
        root,
        started,
        status,
        totals,
        extensions: extensions.into_stats(),
        // `Reverse` makes the ascending order "largest first".
        largest: top
            .heap
            .into_sorted_vec()
            .into_iter()
            .map(|Reverse(Ranked(file))| file)
            .collect(),
        errors: shared
            .errors
            .into_inner()
            .unwrap_or_else(|e| e.into_inner()),
        duration: clock.elapsed(),
    })
}
