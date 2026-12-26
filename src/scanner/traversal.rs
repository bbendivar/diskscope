//! Directory reading and parallel tree walking.
//!
//! `std::fs::read_dir` is used directly instead of WalkDir: on Windows each
//! `DirEntry` already carries size, times and attributes from
//! `FindNextFileW`, so no further system call per file is needed, and
//! directories can be spread over a thread pool.

use std::ffi::{OsStr, OsString};
use std::fs::{self, Metadata};
use std::io;
use std::path::Path;

use rayon::{Scope, ThreadPool, ThreadPoolBuilder};

use crate::errors::{Error, Result};

pub enum Entry<'a> {
    File {
        name: &'a OsStr,
        meta: &'a Metadata,
    },
    Folder(OsString),
    /// Symbolic link, junction or volume mount point. Never followed.
    Link,
    /// This one entry could not be examined.
    Failed {
        name: OsString,
        error: io::Error,
    },
}

/// Entries handled between two checks for cancellation.
const CANCEL_CHECK_INTERVAL: usize = 256;

/// Calls `visit` for each entry of one directory. Stops early, without an
/// error, once `stop` returns true.
pub fn read_directory(
    path: &Path,
    stop: impl Fn() -> bool,
    mut visit: impl FnMut(Entry<'_>),
) -> io::Result<()> {
    for (i, entry) in fs::read_dir(path)?.enumerate() {
        if i % CANCEL_CHECK_INTERVAL == 0 && stop() {
            break;
        }
        // An iterator error ends the listing: retrying could loop forever.
        let entry = entry?;
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(error) => {
                visit(Entry::Failed {
                    name: entry.file_name(),
                    error,
                });
                continue;
            }
        };
        let kind = meta.file_type();
        // On Windows `is_symlink` covers every name-surrogate reparse point,
        // junctions included, but not cloud placeholders or compressed files.
        if kind.is_symlink() {
            visit(Entry::Link);
        } else if kind.is_dir() {
            visit(Entry::Folder(entry.file_name()));
        } else {
            visit(Entry::File {
                name: &entry.file_name(),
                meta: &meta,
            });
        }
    }
    Ok(())
}

/// Default worker count: directory listing is mostly I/O, and more than
/// 16 threads only adds contention.
pub fn default_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .clamp(2, 16)
}

pub fn thread_pool(threads: usize) -> Result<ThreadPool> {
    ThreadPoolBuilder::new()
        .num_threads(threads.clamp(1, 64))
        .thread_name(|i| format!("diskscope-{i}"))
        .build()
        .map_err(|e| Error::Internal(format!("cannot start worker threads: {e}")))
}

/// Processes `root` and everything it leads to. `visit` gets the worker index
/// and a task, and returns follow-up tasks. Workers take their newest task
/// first, so the walk is roughly depth-first and the queue stays small.
pub fn walk<T, F>(pool: &ThreadPool, root: T, visit: F)
where
    T: Send,
    F: Fn(usize, T) -> Vec<T> + Sync,
{
    fn spawn<'s, T, F>(scope: &Scope<'s>, visit: &'s F, task: T)
    where
        T: Send + 's,
        F: Fn(usize, T) -> Vec<T> + Sync,
    {
        scope.spawn(move |scope| {
            let worker = rayon::current_thread_index().unwrap_or(0);
            for next in visit(worker, task) {
                spawn(scope, visit, next);
            }
        });
    }
    let visit = &visit;
    pool.scope(move |scope| spawn(scope, visit, root));
}
