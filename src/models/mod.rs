//! Data shared by the scanner, analyzers, exporters and UI.

use std::cmp::Reverse;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Serialize, Serializer};

use crate::errors::ErrorLog;

/// Paths may hold unpaired surrogates on Windows, so they are exported lossily.
pub fn serialize_path<S: Serializer>(p: &Path, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&p.to_string_lossy())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Absolute path without the `\\?\` prefix.
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl FileEntry {
    pub fn name(&self) -> &OsStr {
        self.path.file_name().unwrap_or(self.path.as_os_str())
    }
}

/// How an operation ended. Anything but `Completed` means partial results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Completed,
    Cancelled,
    /// The scanned drive went away.
    Disconnected,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Completed => "COMPLETED",
            Self::Cancelled => "CANCELLED (partial results)",
            Self::Disconnected => "DRIVE DISCONNECTED (partial results)",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Totals {
    pub files: u64,
    /// Folders below the root; the root itself is not counted.
    pub folders: u64,
    /// Sum of logical file sizes.
    pub bytes: u64,
    /// Symbolic links and junctions, which are never followed.
    pub links_skipped: u64,
    /// Online-only cloud files (such as OneDrive). They are included in
    /// `files` and `bytes` although their data is not stored on this disk.
    pub cloud_files: u64,
    pub cloud_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExtensionStat {
    /// Lower-case with leading dot, or one of the group names in
    /// [`crate::analyzer::extensions`].
    pub extension: String,
    pub files: u64,
    pub bytes: u64,
}

pub type FolderId = u32;

#[derive(Debug, Clone)]
pub struct Folder {
    pub name: Box<OsStr>,
    /// The root is its own parent.
    pub parent: FolderId,
    /// Files directly inside this folder.
    pub own_files: u64,
    pub own_bytes: u64,
    /// Totals including all subfolders.
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    /// The folder could not be (fully) read, so its totals are too low.
    pub unreadable: bool,
}

impl Folder {
    pub fn new(name: Box<OsStr>, parent: FolderId) -> Self {
        Self {
            name,
            parent,
            own_files: 0,
            own_bytes: 0,
            files: 0,
            folders: 0,
            bytes: 0,
            unreadable: false,
        }
    }
}

/// Directory hierarchy with aggregated sizes. Files are not stored.
#[derive(Debug, Clone)]
pub struct FolderTree {
    root_path: PathBuf,
    folders: Vec<Folder>,
    /// `children[offsets[i]..offsets[i + 1]]` are the children of folder `i`.
    offsets: Vec<u32>,
    children: Vec<FolderId>,
}

impl FolderTree {
    pub const ROOT: FolderId = 0;

    /// Builds the tree from folders in discovery order, where every parent
    /// comes before its children and element 0 is the root.
    pub fn build(root_path: PathBuf, mut folders: Vec<Folder>) -> Self {
        assert!(!folders.is_empty(), "a tree needs a root");
        let n = folders.len();
        let mut offsets = vec![0u32; n + 1];
        for f in &mut folders {
            f.files = f.own_files;
            f.bytes = f.own_bytes;
            f.folders = 0;
        }
        for i in (1..n).rev() {
            let parent = folders[i].parent as usize;
            assert!(parent < i, "parents must precede children");
            let (files, bytes, sub) = (folders[i].files, folders[i].bytes, folders[i].folders);
            let p = &mut folders[parent];
            p.files += files;
            p.bytes += bytes;
            p.folders += sub + 1;
            offsets[parent + 1] += 1;
        }
        for i in 0..n {
            offsets[i + 1] += offsets[i];
        }
        let mut next = offsets.clone();
        let mut children = vec![0; n - 1];
        for (i, f) in folders.iter().enumerate().skip(1) {
            let slot = &mut next[f.parent as usize];
            children[*slot as usize] = i as FolderId;
            *slot += 1;
        }
        for i in 0..n {
            children[offsets[i] as usize..offsets[i + 1] as usize].sort_unstable_by(|&a, &b| {
                let (a, b) = (&folders[a as usize], &folders[b as usize]);
                (Reverse(a.bytes), &a.name).cmp(&(Reverse(b.bytes), &b.name))
            });
        }
        Self {
            root_path,
            folders,
            offsets,
            children,
        }
    }

    pub fn root_path(&self) -> &Path {
        &self.root_path
    }

    /// Number of folders including the root.
    pub fn len(&self) -> usize {
        self.folders.len()
    }

    /// Always false: a tree has at least its root.
    pub fn is_empty(&self) -> bool {
        self.folders.is_empty()
    }

    pub fn get(&self, id: FolderId) -> &Folder {
        &self.folders[id as usize]
    }

    /// Direct subfolders, largest first.
    pub fn children(&self, id: FolderId) -> &[FolderId] {
        let i = id as usize;
        &self.children[self.offsets[i] as usize..self.offsets[i + 1] as usize]
    }

    /// `None` for the root.
    pub fn parent(&self, id: FolderId) -> Option<FolderId> {
        (id != Self::ROOT).then(|| self.get(id).parent)
    }

    pub fn ids(&self) -> impl Iterator<Item = FolderId> + use<> {
        0..self.folders.len() as FolderId
    }

    /// Finds a folder by its absolute path.
    pub fn find(&self, path: &Path) -> Option<FolderId> {
        let mut at = Self::ROOT;
        for part in path.strip_prefix(&self.root_path).ok()?.components() {
            let children = self.children(at);
            at = *children
                .iter()
                .find(|&&c| *self.get(c).name == *part.as_os_str())?;
        }
        Some(at)
    }

    /// This tree without the folder `id` and its contents. Folder ids change.
    pub fn without_folder(&self, id: FolderId) -> Self {
        assert_ne!(id, Self::ROOT, "the root cannot be removed");
        const GONE: FolderId = FolderId::MAX;
        let mut new_id = vec![GONE; self.folders.len()];
        let mut folders = Vec::with_capacity(self.folders.len());
        for (i, f) in self.folders.iter().enumerate() {
            let parent = f.parent as usize;
            if i == id as usize || (i > 0 && new_id[parent] == GONE) {
                continue;
            }
            new_id[i] = folders.len() as FolderId;
            let mut f = f.clone();
            f.parent = new_id[parent];
            folders.push(f);
        }
        Self::build(self.root_path.clone(), folders)
    }

    /// This tree without one file of `size` bytes in folder `id`.
    pub fn without_file(&self, id: FolderId, size: u64) -> Self {
        let mut folders = self.folders.clone();
        let f = &mut folders[id as usize];
        f.own_files = f.own_files.saturating_sub(1);
        f.own_bytes = f.own_bytes.saturating_sub(size);
        Self::build(self.root_path.clone(), folders)
    }

    pub fn path(&self, id: FolderId) -> PathBuf {
        let mut names = Vec::new();
        let mut at = id;
        while let Some(parent) = self.parent(at) {
            names.push(&self.get(at).name);
            at = parent;
        }
        let mut path = self.root_path.clone();
        path.extend(names.iter().rev().map(|n| Path::new(&***n)));
        path
    }
}

#[derive(Debug, Clone)]
pub struct ScanResult {
    pub root: PathBuf,
    pub started: SystemTime,
    pub duration: Duration,
    pub status: Status,
    pub totals: Totals,
    pub tree: FolderTree,
    /// Largest total first.
    pub extensions: Vec<ExtensionStat>,
    /// The largest files, biggest first, limited by `ScanOptions::top_files`.
    pub largest: Vec<FileEntry>,
    pub errors: ErrorLog,
}

#[derive(Debug, Clone)]
pub struct DuplicateFile {
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
    /// Other names (hard links) of this same file. They use no extra space.
    pub hard_links: Vec<PathBuf>,
}

/// Files with identical size and Blake3 hash.
#[derive(Debug, Clone)]
pub struct DuplicateGroup {
    /// Size of each copy.
    pub size: u64,
    /// Hex Blake3 hash of the whole content.
    pub hash: String,
    /// At least two physically distinct files, sorted by path.
    pub files: Vec<DuplicateFile>,
}

impl DuplicateGroup {
    /// Space used by all copies but one.
    pub fn wasted(&self) -> u64 {
        self.size * (self.files.len() as u64 - 1)
    }
}

#[derive(Debug, Clone)]
pub struct DuplicateReport {
    pub root: PathBuf,
    pub started: SystemTime,
    pub duration: Duration,
    pub status: Status,
    /// Files smaller than this were ignored.
    pub min_size: u64,
    /// Most wasted space first.
    pub groups: Vec<DuplicateGroup>,
    pub files_seen: u64,
    pub files_hashed: u64,
    pub bytes_hashed: u64,
    /// Online-only cloud files; reading them would trigger a download.
    pub cloud_skipped: u64,
    pub errors: ErrorLog,
}

impl DuplicateReport {
    pub fn wasted(&self) -> u64 {
        self.groups.iter().map(DuplicateGroup::wasted).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str, parent: u32, bytes: u64) -> Folder {
        let mut f = Folder::new(OsStr::new(name).into(), parent);
        f.own_bytes = bytes;
        f.own_files = 1;
        f
    }

    #[test]
    fn tree_rolls_up_and_sorts() {
        let t = FolderTree::build(
            PathBuf::from("root"),
            vec![
                folder("", 0, 1),
                folder("small", 0, 10),
                folder("big", 0, 20),
                folder("deep", 1, 5),
            ],
        );
        let root = t.get(FolderTree::ROOT);
        assert_eq!((root.bytes, root.files, root.folders), (36, 4, 3));
        assert_eq!(t.children(0), &[2, 1]);
        assert_eq!(t.children(1), &[3]);
        assert_eq!(t.get(1).bytes, 15);
        assert!(t.children(2).is_empty());
        assert_eq!(t.path(3), Path::new("root").join("small").join("deep"));
        assert_eq!(t.path(0), Path::new("root"));
        for id in t.ids() {
            assert_eq!(t.find(&t.path(id)), Some(id));
        }
        assert_eq!(t.find(Path::new("root/none")), None);
        assert_eq!(t.find(Path::new("elsewhere")), None);
    }
}
