//! Facts for the overview, computed once per result.

use std::collections::HashMap;

use crate::analyzer::categories::{self, Category};
use crate::analyzer::folders;
use crate::models::{FolderId, ScanResult};

#[derive(Default)]
pub struct Insights {
    /// (category, bytes, files), largest first.
    pub categories: Vec<(Category, u64, u64)>,
    /// The folders most worth looking at.
    pub hot_spots: Vec<FolderId>,
    /// Indices into `ScanResult::largest` by folder, largest first.
    pub files_in: HashMap<FolderId, Vec<usize>>,
}

impl Insights {
    pub fn new(r: &ScanResult) -> Self {
        let mut files_in: HashMap<FolderId, Vec<usize>> = HashMap::new();
        for (i, file) in r.largest.iter().enumerate() {
            if let Some(id) = file.path.parent().and_then(|p| r.tree.find(p)) {
                files_in.entry(id).or_default().push(i);
            }
        }
        Self {
            categories: categories::summarize(&r.extensions),
            hot_spots: folders::hot_spots(&r.tree, 8),
            files_in,
        }
    }
}
