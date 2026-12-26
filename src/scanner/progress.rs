use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::text;

/// Counters updated by scan workers, once per directory.
pub struct LiveProgress {
    pub files: AtomicU64,
    pub folders: AtomicU64,
    pub bytes: AtomicU64,
    pub errors: AtomicU64,
    current: Mutex<String>,
    pub(super) top_level: OnceLock<Vec<(String, AtomicU64)>>,
    started: Instant,
}

impl Default for LiveProgress {
    fn default() -> Self {
        Self {
            files: AtomicU64::new(0),
            folders: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            current: Mutex::new(String::new()),
            top_level: OnceLock::new(),
            started: Instant::now(),
        }
    }
}

impl LiveProgress {
    /// Records the directory being read, unless another worker is doing so.
    pub fn set_current(&self, path: &Path) {
        if let Ok(mut current) = self.current.try_lock() {
            current.clear();
            current.push_str(&path.to_string_lossy());
        }
    }

    pub fn current(&self) -> String {
        let current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        text::path(&crate::filesystem::paths::to_display(Path::new(&*current)))
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    pub fn snapshot(&self) -> ScanProgress {
        let mut top_level: Vec<(String, u64)> = self
            .top_level
            .get()
            .into_iter()
            .flatten()
            .map(|(name, bytes)| (name.clone(), bytes.load(Relaxed)))
            .collect();
        top_level.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        ScanProgress {
            files: self.files.load(Relaxed),
            folders: self.folders.load(Relaxed),
            bytes: self.bytes.load(Relaxed),
            errors: self.errors.load(Relaxed),
            elapsed: self.elapsed(),
            current: self.current(),
            top_level,
        }
    }
}

/// Point-in-time view of a running scan.
#[derive(Debug, Clone, Default)]
pub struct ScanProgress {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub errors: u64,
    pub elapsed: Duration,
    /// Directory being read, ready to print.
    pub current: String,
    /// Folders directly below the root with the bytes found so far, largest first.
    pub top_level: Vec<(String, u64)>,
}
