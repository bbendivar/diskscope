//! Duplicate finder.
//!
//! Works in three phases so that memory stays proportional to the number of
//! real candidates: count files per size, walk again to collect the paths
//! whose size occurs more than once, then compare content with Blake3. Files
//! are only ever read, never modified or deleted.

use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use blake3::{Hash, Hasher};
use rayon::ThreadPool;
use rayon::prelude::*;

use crate::errors::{Error, ErrorKind, ErrorLog, Result};
use crate::filesystem::metadata::{self, FileIdentity};
use crate::filesystem::paths;
use crate::models::{DuplicateFile, DuplicateGroup, DuplicateReport, Status};
use crate::scanner::traversal::{self, Entry};
use crate::scanner::{CancelToken, Job, job};
use crate::text;

/// Bytes hashed first to rule out most candidates cheaply.
const PREFIX: u64 = 16 * 1024;
const BUFFER: usize = 1024 * 1024;
/// More parallel readers make hard disks slower, not faster.
const MAX_HASH_THREADS: usize = 4;

#[derive(Debug, Clone)]
pub struct DuplicateOptions {
    pub root: PathBuf,
    /// Smaller files are ignored. Empty files are always ignored.
    pub min_size: u64,
    pub threads: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    /// Pass 1: count files per size.
    #[default]
    Sizing,
    /// Pass 2: collect files whose size occurs more than once.
    Collecting,
    /// Compare content.
    Hashing,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Sizing => "Comparing sizes",
            Self::Collecting => "Collecting candidates",
            Self::Hashing => "Hashing",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DuplicateProgress {
    pub phase: Phase,
    pub files_seen: u64,
    pub candidates: u64,
    /// Upper bound of what has to be read; early mismatches lower the real amount.
    pub bytes_total: u64,
    pub bytes_done: u64,
    pub errors: u64,
    pub elapsed: Duration,
    /// Ready to print.
    pub current: String,
}

pub type DuplicateJob = Job<DuplicateProgress, DuplicateReport>;

/// Counters updated by the workers of a running search.
pub struct LiveDuplicates {
    phase: AtomicU8,
    files_seen: AtomicU64,
    candidates: AtomicU64,
    bytes_total: AtomicU64,
    bytes_done: AtomicU64,
    errors: AtomicU64,
    current: Mutex<PathBuf>,
    started: Instant,
}

impl Default for LiveDuplicates {
    fn default() -> Self {
        Self {
            phase: AtomicU8::new(Phase::Sizing as u8),
            files_seen: AtomicU64::new(0),
            candidates: AtomicU64::new(0),
            bytes_total: AtomicU64::new(0),
            bytes_done: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            current: Mutex::default(),
            started: Instant::now(),
        }
    }
}

impl LiveDuplicates {
    fn set_phase(&self, phase: Phase) {
        self.phase.store(phase as u8, Relaxed);
    }

    /// Skipped when another worker is updating it.
    fn set_current(&self, path: &Path) {
        if let Ok(mut current) = self.current.try_lock() {
            *current = path.to_path_buf();
        }
    }

    pub fn snapshot(&self) -> DuplicateProgress {
        DuplicateProgress {
            phase: match self.phase.load(Relaxed) {
                0 => Phase::Sizing,
                1 => Phase::Collecting,
                _ => Phase::Hashing,
            },
            files_seen: self.files_seen.load(Relaxed),
            candidates: self.candidates.load(Relaxed),
            bytes_total: self.bytes_total.load(Relaxed),
            bytes_done: self.bytes_done.load(Relaxed),
            errors: self.errors.load(Relaxed),
            elapsed: self.started.elapsed(),
            current: text::path(&paths::to_display(&lock(&self.current))),
        }
    }
}

/// Runs [`find`] in the background.
pub fn spawn_duplicates(options: DuplicateOptions) -> DuplicateJob {
    job::spawn(
        Arc::new(LiveDuplicates::default()),
        LiveDuplicates::snapshot,
        move |cancel, live| find(&options, cancel, live),
    )
}

/// A poisoned lock means a worker panicked; that panic is reported anyway.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Candidate {
    /// Verbatim path.
    path: PathBuf,
    modified: Option<SystemTime>,
}

/// One physical file of a size group, with all names it was found under.
struct Distinct {
    path: PathBuf,
    /// `None` until one of its names could be read.
    prefix: Option<Hash>,
    file: DuplicateFile,
}

struct Search<'a> {
    root: PathBuf,
    cancel: &'a CancelToken,
    live: &'a LiveDuplicates,
    disconnected: AtomicBool,
    errors: Mutex<ErrorLog>,
    files_hashed: AtomicU64,
    bytes_hashed: AtomicU64,
}

impl Search<'_> {
    fn stopped(&self) -> bool {
        self.cancel.is_cancelled() || self.disconnected.load(Relaxed)
    }

    fn record_io(&self, path: &Path, error: &io::Error) {
        self.live.errors.fetch_add(1, Relaxed);
        let kind = lock(&self.errors).record_io(path, error);
        // One dead network folder is not a dead drive: ask the root.
        if kind == ErrorKind::Disconnected && fs::read_dir(&self.root).is_err() {
            self.disconnected.store(true, Relaxed);
        }
    }

    fn record_changed(&self, path: &Path) {
        self.live.errors.fetch_add(1, Relaxed);
        lock(&self.errors).record(
            ErrorKind::Changed,
            path,
            "the file size differs from the directory listing".into(),
        );
    }

    fn add_done(&self, bytes: u64) {
        self.live.bytes_done.fetch_add(bytes, Relaxed);
    }

    /// Walks the whole tree without following links.
    fn walk(
        &self,
        pool: &ThreadPool,
        on_file: impl Fn(usize, &Path, &std::ffi::OsStr, &Metadata) + Sync,
        on_error: impl Fn(&Path, &io::Error) + Sync,
    ) {
        traversal::walk(pool, self.root.clone(), |worker, dir: PathBuf| {
            let mut subfolders = Vec::new();
            if self.stopped() {
                return subfolders;
            }
            self.live.set_current(&dir);
            let result = traversal::read_directory(
                &dir,
                || self.stopped(),
                |entry| match entry {
                    Entry::File { name, meta } => on_file(worker, &dir, name, meta),
                    Entry::Folder(name) => subfolders.push(dir.join(name)),
                    Entry::Link => {}
                    Entry::Failed { name, error } => on_error(&dir.join(name), &error),
                },
            );
            if let Err(error) = result {
                on_error(&dir, &error);
            }
            subfolders
        });
    }

    /// Hashes the start of a file. Returns `None` if it failed or was stopped.
    fn hash_prefix(&self, file: &mut File, path: &Path, size: u64) -> Option<Hash> {
        let want = size.min(PREFIX);
        let mut data = Vec::with_capacity(want as usize);
        let result = file
            .metadata()
            .and_then(|m| file.take(want).read_to_end(&mut data).map(|_| m.len()));
        self.files_hashed.fetch_add(1, Relaxed);
        self.bytes_hashed.fetch_add(data.len() as u64, Relaxed);
        match result {
            Err(e) => {
                self.record_io(path, &e);
                None
            }
            Ok(actual) if actual != size || data.len() as u64 != want => {
                self.record_changed(path);
                None
            }
            Ok(_) => Some(blake3::hash(&data)),
        }
    }

    /// Hashes a whole file. Returns `None` if it failed or was stopped.
    fn hash_all(&self, path: &Path, size: u64) -> Option<Hash> {
        thread_local! {
            static CHUNK: RefCell<Vec<u8>> = RefCell::new(vec![0; BUFFER]);
        }
        self.live.set_current(path);
        let mut read = 0u64;
        // The prefix was already added to the progress in the previous step.
        let mut counted = size.min(PREFIX);
        let hash = CHUNK.with_borrow_mut(|chunk| {
            let mut file = File::open(path)?;
            let mut hasher = Hasher::new();
            while read <= size && !self.stopped() {
                let n = match file.read(chunk) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                };
                hasher.update(&chunk[..n]);
                read += n as u64;
                let now = read.clamp(counted, size);
                self.add_done(now - counted);
                counted = now;
            }
            Ok(hasher.finalize())
        });
        self.bytes_hashed.fetch_add(read, Relaxed);
        self.add_done(size - counted);
        match hash {
            Err(e) => {
                self.record_io(path, &e);
                None
            }
            Ok(_) if self.stopped() => None,
            Ok(_) if read != size => {
                self.record_changed(path);
                None
            }
            Ok(hash) => Some(hash),
        }
    }

    /// Opens every candidate, reads the start of each physical file once and
    /// merges hard links.
    fn probe(&self, size: u64, mut candidates: Vec<Candidate>) -> Vec<Distinct> {
        candidates.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        let claimed: Mutex<HashSet<FileIdentity>> = Mutex::default();
        let probes: Vec<Option<(Option<FileIdentity>, Option<Hash>)>> = candidates
            .par_iter()
            .map(|c| {
                if self.stopped() {
                    return None;
                }
                self.live.set_current(&c.path);
                let mut file = match File::open(&c.path) {
                    Ok(file) => file,
                    Err(e) => {
                        self.record_io(&c.path, &e);
                        self.add_done(size);
                        return None;
                    }
                };
                // Some network filesystems have no file numbers; such files
                // are treated as distinct.
                let id = metadata::identity(&file).ok().filter(|id| id.1 != 0);
                if id.is_some_and(|id| !lock(&claimed).insert(id)) {
                    self.add_done(size);
                    return Some((id, None));
                }
                let prefix = self.hash_prefix(&mut file, &c.path, size);
                self.add_done(if prefix.is_some() {
                    size.min(PREFIX)
                } else {
                    size
                });
                Some((id, prefix))
            })
            .collect();

        let mut by_id: HashMap<FileIdentity, usize> = HashMap::new();
        let mut distinct: Vec<Distinct> = Vec::new();
        for (candidate, probe) in candidates.into_iter().zip(probes) {
            let Some((id, prefix)) = probe else { continue };
            let shown = paths::to_display(&candidate.path);
            if let Some(&i) = id.and_then(|id| by_id.get(&id)) {
                distinct[i].prefix = distinct[i].prefix.or(prefix);
                distinct[i].file.hard_links.push(shown);
                continue;
            }
            if let Some(id) = id {
                by_id.insert(id, distinct.len());
            }
            distinct.push(Distinct {
                path: candidate.path,
                prefix,
                file: DuplicateFile {
                    path: shown,
                    modified: candidate.modified,
                    hard_links: Vec::new(),
                },
            });
        }
        distinct.retain(|d| d.prefix.is_some());
        distinct
    }

    /// Splits files of equal size into groups of equal content. Returns
    /// nothing if interrupted, so that every returned group is complete.
    fn compare(&self, size: u64, candidates: Vec<Candidate>) -> Vec<DuplicateGroup> {
        if self.stopped() {
            return Vec::new();
        }
        let mut same_prefix: BTreeMap<[u8; 32], Vec<Distinct>> = BTreeMap::new();
        for d in self.probe(size, candidates) {
            if let Some(hash) = d.prefix {
                same_prefix.entry(*hash.as_bytes()).or_default().push(d);
            }
        }
        let mut same_content: BTreeMap<[u8; 32], Vec<DuplicateFile>> = BTreeMap::new();
        for (hash, group) in same_prefix {
            if size <= PREFIX {
                same_content.insert(hash, group.into_iter().map(|d| d.file).collect());
            } else if group.len() < 2 {
                self.add_done(size - PREFIX);
            } else {
                let hashes: Vec<_> = group
                    .par_iter()
                    .map(|d| self.hash_all(&d.path, size))
                    .collect();
                for (d, hash) in group.into_iter().zip(hashes) {
                    if let Some(hash) = hash {
                        same_content
                            .entry(*hash.as_bytes())
                            .or_default()
                            .push(d.file);
                    }
                }
            }
        }
        if self.stopped() {
            return Vec::new();
        }
        same_content
            .into_iter()
            .filter(|(_, files)| files.len() > 1)
            .map(|(hash, files)| DuplicateGroup {
                size,
                hash: Hash::from_bytes(hash).to_hex().to_string(),
                files,
            })
            .collect()
    }
}

/// Finds files with identical content below `options.root` and blocks until
/// done or cancelled. A cancelled search returns the groups verified so far.
pub fn find(
    options: &DuplicateOptions,
    cancel: &CancelToken,
    live: &LiveDuplicates,
) -> Result<DuplicateReport> {
    let started = SystemTime::now();
    let clock = Instant::now();
    let min_size = options.min_size.max(1);
    let root = paths::resolve_root(&options.root)?;
    let verbatim = paths::to_verbatim(&root);
    fs::read_dir(&verbatim)
        .map_err(|e| Error::io(format!("cannot read {}", text::path(&root)), e))?;

    let pool = traversal::thread_pool(options.threads)?;
    let search = Search {
        root: verbatim,
        cancel,
        live,
        disconnected: AtomicBool::new(false),
        errors: Mutex::default(),
        files_hashed: AtomicU64::new(0),
        bytes_hashed: AtomicU64::new(0),
    };

    // Pass 1: sizes only.
    let counts: Vec<Mutex<HashMap<u64, u32>>> = (0..pool.current_num_threads())
        .map(|_| Mutex::default())
        .collect();
    let cloud_skipped = AtomicU64::new(0);
    let failed: Mutex<HashSet<PathBuf>> = Mutex::default();
    search.walk(
        &pool,
        |worker, _, _, meta| {
            live.files_seen.fetch_add(1, Relaxed);
            if meta.len() < min_size {
                return;
            }
            if metadata::is_cloud_only(meta) {
                cloud_skipped.fetch_add(1, Relaxed);
                return;
            }
            let mut counts = lock(&counts[worker]);
            let n = counts.entry(meta.len()).or_default();
            *n = n.saturating_add(1);
        },
        |path, error| {
            search.record_io(path, error);
            lock(&failed).insert(path.to_path_buf());
        },
    );
    let mut merged: HashMap<u64, u32> = HashMap::new();
    for worker in counts {
        for (size, n) in worker.into_inner().unwrap_or_else(|e| e.into_inner()) {
            let total = merged.entry(size).or_default();
            *total = total.saturating_add(n);
        }
    }
    let repeated: HashSet<u64> = merged
        .into_iter()
        .filter(|&(_, n)| n > 1)
        .map(|(size, _)| size)
        .collect();

    // Pass 2: paths of the remaining candidates.
    let by_size: Mutex<HashMap<u64, Vec<Candidate>>> = Mutex::default();
    if !repeated.is_empty() && !search.stopped() {
        live.set_phase(Phase::Collecting);
        search.walk(
            &pool,
            |_, dir, name, meta| {
                if repeated.contains(&meta.len()) && !metadata::is_cloud_only(meta) {
                    live.candidates.fetch_add(1, Relaxed);
                    let candidate = Candidate {
                        path: dir.join(name),
                        modified: meta.modified().ok(),
                    };
                    lock(&by_size)
                        .entry(meta.len())
                        .or_default()
                        .push(candidate);
                }
            },
            |path, error| {
                // Usually the same folders fail again; report each once.
                if !lock(&failed).contains(path) {
                    search.record_io(path, error);
                }
            },
        );
    }
    let mut by_size: Vec<(u64, Vec<Candidate>)> = by_size
        .into_inner()
        .unwrap_or_else(|e| e.into_inner())
        .into_iter()
        .filter(|(_, files)| files.len() > 1)
        .collect();
    by_size.sort_unstable_by_key(|&(size, _)| Reverse(size));

    let mut groups: Vec<DuplicateGroup> = Vec::new();
    if !by_size.is_empty() && !search.stopped() {
        live.bytes_total.store(
            by_size
                .iter()
                .map(|(s, files)| s * files.len() as u64)
                .sum(),
            Relaxed,
        );
        live.set_phase(Phase::Hashing);
        let pool = traversal::thread_pool(options.threads.min(MAX_HASH_THREADS))?;
        groups = pool.install(|| {
            by_size
                .into_par_iter()
                .with_max_len(1)
                .flat_map_iter(|(size, files)| search.compare(size, files))
                .collect()
        });
    }
    groups.sort_by(|a, b| {
        (Reverse(a.wasted()), &a.files[0].path).cmp(&(Reverse(b.wasted()), &b.files[0].path))
    });

    Ok(DuplicateReport {
        root,
        started,
        status: if search.disconnected.load(Relaxed) {
            Status::Disconnected
        } else if cancel.is_cancelled() {
            Status::Cancelled
        } else {
            Status::Completed
        },
        min_size,
        groups,
        files_seen: live.files_seen.load(Relaxed),
        files_hashed: search.files_hashed.load(Relaxed),
        bytes_hashed: search.bytes_hashed.load(Relaxed),
        cloud_skipped: cloud_skipped.into_inner(),
        errors: search
            .errors
            .into_inner()
            .unwrap_or_else(|e| e.into_inner()),
        duration: clock.elapsed(),
    })
}
