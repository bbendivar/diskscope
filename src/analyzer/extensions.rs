//! Storage usage by file extension.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::Path;

use crate::models::ExtensionStat;

/// Files without an extension.
pub const NONE: &str = "(none)";
/// Suffixes that are not plausible extensions: too long, containing spaces,
/// or not valid Unicode.
pub const UNKNOWN: &str = "(unknown)";

const MAX_EXTENSION_CHARS: usize = 16;

#[derive(Debug, Default)]
pub struct ExtensionTable(HashMap<Box<str>, (u64, u64)>);

impl ExtensionTable {
    pub fn add(&mut self, file_name: &OsStr, size: u64) {
        let Some(ext) = Path::new(file_name).extension() else {
            return self.bump(NONE, 1, size);
        };
        match ext.to_str() {
            Some("") => self.bump(NONE, 1, size),
            Some(e)
                if e.chars().count() <= MAX_EXTENSION_CHARS && !e.contains(char::is_whitespace) =>
            {
                if e.bytes().any(|b| b.is_ascii_uppercase() || !b.is_ascii()) {
                    self.bump(&e.to_lowercase(), 1, size);
                } else {
                    self.bump(e, 1, size);
                }
            }
            _ => self.bump(UNKNOWN, 1, size),
        }
    }

    fn bump(&mut self, key: &str, files: u64, bytes: u64) {
        // Look up first: allocating a key for every file would be wasteful.
        if let Some(v) = self.0.get_mut(key) {
            v.0 += files;
            v.1 += bytes;
        } else {
            self.0.insert(key.into(), (files, bytes));
        }
    }

    pub fn merge(&mut self, other: Self) {
        for (key, (files, bytes)) in other.0 {
            self.bump(&key, files, bytes);
        }
    }

    /// Largest total size first.
    pub fn into_stats(self) -> Vec<ExtensionStat> {
        let mut stats: Vec<_> = self
            .0
            .into_iter()
            .map(|(key, (files, bytes))| ExtensionStat {
                // File names cannot contain '(' groups by accident: real
                // extensions always get a leading dot.
                extension: if [NONE, UNKNOWN].contains(&&*key) {
                    key.into()
                } else {
                    format!(".{key}")
                },
                files,
                bytes,
            })
            .collect();
        stats.sort_by(|a, b| {
            b.bytes
                .cmp(&a.bytes)
                .then_with(|| b.files.cmp(&a.files))
                .then_with(|| a.extension.cmp(&b.extension))
        });
        stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_extensions() {
        let mut t = ExtensionTable::default();
        for (name, size) in [
            ("a.TXT", 1),
            ("b.txt", 2),
            ("archive.tar.gz", 50),
            ("README", 4),
            (".gitignore", 8),
            ("trailing.", 16),
            ("x.this is a sentence", 32),
            ("y.averyveryverylongsuffix", 64),
            ("z.ÄÖ", 5),
        ] {
            t.add(OsStr::new(name), size);
        }
        let got: Vec<_> = t
            .into_stats()
            .into_iter()
            .map(|s| (s.extension, s.files, s.bytes))
            .collect();
        let want = [
            (UNKNOWN, 2, 96),
            (".gz", 1, 50),
            (NONE, 3, 28),
            (".äö", 1, 5),
            (".txt", 2, 3),
        ];
        assert_eq!(got, want.map(|(e, f, b)| (e.to_string(), f, b)).to_vec());
    }
}
