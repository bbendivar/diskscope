//! Folder sorting, searching and ranking.

use std::cmp::Reverse;

use crate::models::{FolderId, FolderTree};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderSort {
    Size,
    Files,
    Name,
}

/// Sorts by size or file count (largest first) or by name (A to Z).
pub fn sort(tree: &FolderTree, ids: &mut [FolderId], by: FolderSort) {
    match by {
        FolderSort::Size => ids.sort_by_key(|&id| Reverse(tree.get(id).bytes)),
        FolderSort::Files => ids.sort_by_key(|&id| Reverse(tree.get(id).files)),
        FolderSort::Name => {
            ids.sort_by_cached_key(|&id| tree.get(id).name.to_string_lossy().to_lowercase())
        }
    }
}

/// The `limit` largest folders at any depth, without the root.
pub fn largest(tree: &FolderTree, limit: usize) -> Vec<FolderId> {
    let mut ids: Vec<_> = tree.ids().skip(1).collect();
    take_largest(tree, &mut ids, limit);
    ids
}

/// Folders below the root whose name contains `query`, ignoring case.
/// Returns the `limit` largest and the total number of matches.
pub fn search(tree: &FolderTree, query: &str, limit: usize) -> (Vec<FolderId>, usize) {
    let query = query.to_lowercase();
    let mut ids: Vec<_> = tree
        .ids()
        .skip(1)
        .filter(|&id| {
            tree.get(id)
                .name
                .to_string_lossy()
                .to_lowercase()
                .contains(&query)
        })
        .collect();
    let total = ids.len();
    take_largest(tree, &mut ids, limit);
    (ids, total)
}

/// The `limit` most telling large folders: from the root down, a folder is
/// replaced by its large subfolders when those make up most of it. This names
/// the places to look at instead of every parent on the way to them.
pub fn hot_spots(tree: &FolderTree, limit: usize) -> Vec<FolderId> {
    let large = (tree.get(FolderTree::ROOT).bytes / 200).max(1);
    let mut open = vec![FolderTree::ROOT];
    let mut found = Vec::new();
    while let Some(id) = open.pop() {
        let bytes = tree.get(id).bytes;
        let children = tree.children(id).iter().copied();
        let big: Vec<_> = children
            .take_while(|&c| tree.get(c).bytes >= large)
            .collect();
        let covered: u64 = big.iter().map(|&c| tree.get(c).bytes).sum();
        if !big.is_empty() && (id == FolderTree::ROOT || covered as f64 >= bytes as f64 * 0.7) {
            open.extend(big);
        } else if id != FolderTree::ROOT {
            found.push(id);
        }
    }
    take_largest(tree, &mut found, limit);
    found
}

fn take_largest(tree: &FolderTree, ids: &mut Vec<FolderId>, limit: usize) {
    let key = |&id: &FolderId| (Reverse(tree.get(id).bytes), id);
    if limit < ids.len() {
        if limit > 0 {
            ids.select_nth_unstable_by_key(limit - 1, key);
        }
        ids.truncate(limit);
    }
    ids.sort_unstable_by_key(key);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Folder;
    use std::ffi::OsStr;

    fn tree() -> FolderTree {
        let f = |name: &str, parent, files, bytes| {
            let mut f = Folder::new(OsStr::new(name).into(), parent);
            f.own_files = files;
            f.own_bytes = bytes;
            f
        };
        FolderTree::build(
            "r".into(),
            vec![
                f("r", 0, 0, 0),
                f("beta", 0, 9, 10),
                f("Alpha", 0, 1, 30),
                f("gamma", 0, 5, 20),
                f("ALPHA2", 1, 1, 1),
            ],
        )
    }

    #[test]
    fn sorts() {
        let t = tree();
        let mut ids = vec![1, 2, 3];
        sort(&t, &mut ids, FolderSort::Size);
        assert_eq!(ids, [2, 3, 1]);
        sort(&t, &mut ids, FolderSort::Files);
        assert_eq!(ids, [1, 3, 2]);
        sort(&t, &mut ids, FolderSort::Name);
        assert_eq!(ids, [2, 1, 3]);
    }

    #[test]
    fn hot_spots_skip_parents_that_only_lead_somewhere() {
        let f = |name: &str, parent, bytes| {
            let mut f = Folder::new(OsStr::new(name).into(), parent);
            f.own_bytes = bytes;
            f
        };
        let t = FolderTree::build(
            "r".into(),
            vec![
                f("r", 0, 0),
                f("users", 0, 0),
                f("me", 1, 1),
                f("game", 2, 600),
                f("data", 3, 300),
                f("tiny", 0, 1),
            ],
        );
        assert_eq!(hot_spots(&t, 5), [3]);
    }

    #[test]
    fn ranks_and_searches() {
        let t = tree();
        assert_eq!(largest(&t, 2), [2, 3]);
        assert_eq!(largest(&t, 0), [] as [u32; 0]);
        assert_eq!(largest(&t, 99).len(), 4);
        assert_eq!(search(&t, "alpha", 10), (vec![2, 4], 2));
        assert_eq!(search(&t, "alpha", 1), (vec![2], 2));
    }
}
