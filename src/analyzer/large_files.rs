//! Sorting and filtering of the largest-files list.

use std::cmp::Reverse;

use crate::models::FileEntry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileSort {
    Size,
    Name,
    Extension,
}

/// Indices into `files` of entries that are at least `min_size` bytes and whose
/// name contains `query` (ignoring case), in the requested order. Size sorts
/// largest first; name and extension sort A to Z with size as tie-breaker.
pub fn select(files: &[FileEntry], query: &str, min_size: u64, by: FileSort) -> Vec<usize> {
    let query = query.to_lowercase();
    let name = |i: usize| files[i].name().to_string_lossy().to_lowercase();
    let mut out: Vec<usize> = (0..files.len())
        .filter(|&i| files[i].size >= min_size && (query.is_empty() || name(i).contains(&query)))
        .collect();
    match by {
        FileSort::Size => out.sort_by_key(|&i| Reverse(files[i].size)),
        FileSort::Name => out.sort_by_cached_key(|&i| (name(i), Reverse(files[i].size))),
        FileSort::Extension => out.sort_by_cached_key(|&i| {
            let ext = files[i].path.extension().unwrap_or_default();
            (ext.to_string_lossy().to_lowercase(), Reverse(files[i].size))
        }),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_and_sorts() {
        let files: Vec<_> = [("b.zip", 5), ("A.txt", 9), ("c.TXT", 7), ("Bx", 1)]
            .map(|(p, size)| FileEntry {
                path: std::path::Path::new("dir").join(p),
                size,
                modified: None,
            })
            .into();
        assert_eq!(select(&files, "", 0, FileSort::Size), [1, 2, 0, 3]);
        assert_eq!(select(&files, "", 0, FileSort::Name), [1, 0, 3, 2]);
        assert_eq!(select(&files, "", 0, FileSort::Extension), [3, 1, 2, 0]);
        assert_eq!(select(&files, "B", 0, FileSort::Size), [0, 3]);
        assert_eq!(select(&files, "", 7, FileSort::Size), [1, 2]);
        assert!(select(&files, "dir", 0, FileSort::Size).is_empty());
    }
}
