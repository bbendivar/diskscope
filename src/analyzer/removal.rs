//! Updates results after an item was removed, so no new scan is needed.

use std::ffi::OsStr;
use std::path::Path;

use super::extensions::ExtensionTable;
use crate::models::{DuplicateReport, ExtensionStat, FolderTree, ScanResult};

pub enum Removed {
    /// A file of this many bytes.
    File(u64),
    /// A folder with these file types, counted just before the removal.
    Folder(Vec<ExtensionStat>),
}

/// The scan result without `path`.
pub fn from_scan(scan: &ScanResult, path: &Path, removed: &Removed) -> ScanResult {
    let mut out = scan.clone();
    let gone = match removed {
        Removed::File(size) => {
            if let Some(parent) = path.parent().and_then(|p| out.tree.find(p)) {
                out.tree = out.tree.without_file(parent, *size);
            }
            let mut table = ExtensionTable::default();
            table.add(path.file_name().unwrap_or(OsStr::new("")), *size);
            table.into_stats()
        }
        Removed::Folder(stats) => {
            if let Some(id) = out.tree.find(path).filter(|&id| id != FolderTree::ROOT) {
                out.tree = out.tree.without_folder(id);
            }
            stats.clone()
        }
    };
    for g in gone {
        let same = |e: &&mut ExtensionStat| e.extension == g.extension;
        if let Some(e) = out.extensions.iter_mut().find(same) {
            e.files = e.files.saturating_sub(g.files);
            e.bytes = e.bytes.saturating_sub(g.bytes);
        }
    }
    out.extensions.retain(|e| e.files > 0);
    out.extensions.sort_by_key(|e| std::cmp::Reverse(e.bytes));
    out.largest.retain(|f| !f.path.starts_with(path));
    let root = out.tree.get(FolderTree::ROOT);
    out.totals.files = root.files;
    out.totals.folders = root.folders;
    out.totals.bytes = root.bytes;
    out
}

/// The report without `path`. Files that have no other copy left disappear.
pub fn from_duplicates(report: &DuplicateReport, path: &Path) -> DuplicateReport {
    let mut out = report.clone();
    for group in &mut out.groups {
        group.files.retain(|f| !f.path.starts_with(path));
        for f in &mut group.files {
            f.hard_links.retain(|l| !l.starts_with(path));
        }
    }
    out.groups.retain(|g| g.files.len() > 1);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scanner::{CancelToken, LiveProgress, ScanOptions, scan};
    use std::fs;

    /// Updating a result must give the same as scanning again.
    #[test]
    fn update_equals_a_new_scan() {
        let dir = tempfile::tempdir().unwrap();
        for (name, size) in [
            ("a/x.bin", 500),
            ("a/deep/y.txt", 40),
            ("a/deep/er/z.bin", 9),
            ("b/x.bin", 70),
            ("top.txt", 3),
        ] {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![0; size]).unwrap();
        }
        let run = |path: &Path| {
            let options = ScanOptions::new(path);
            scan(&options, &CancelToken::new(), &LiveProgress::default()).unwrap()
        };
        let summary = |r: &ScanResult| {
            let mut folders: Vec<_> = r
                .tree
                .ids()
                .map(|id| {
                    let f = r.tree.get(id);
                    (r.tree.path(id), f.bytes, f.files, f.folders)
                })
                .collect();
            folders.sort();
            (r.totals, r.extensions.clone(), r.largest.clone(), folders)
        };
        let mut result = run(dir.path());

        let file = dir.path().join("a").join("x.bin");
        fs::remove_file(&file).unwrap();
        result = from_scan(&result, &file, &Removed::File(500));
        assert_eq!(summary(&result), summary(&run(dir.path())));

        let folder = dir.path().join("a").join("deep");
        let contents = run(&folder).extensions;
        fs::remove_dir_all(&folder).unwrap();
        result = from_scan(&result, &folder, &Removed::Folder(contents));
        assert_eq!(summary(&result), summary(&run(dir.path())));
    }
}
