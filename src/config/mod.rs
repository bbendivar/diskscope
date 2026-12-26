//! User settings, stored as JSON in `%APPDATA%\diskscope\config.json`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::errors::{Error, Result};
use crate::scanner::traversal::default_threads;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Worker threads; 0 picks a value for this machine.
    pub threads: usize,
    /// How many of the largest files the interactive UI keeps.
    pub top_files: usize,
    /// Smallest file the duplicate finder looks at, in bytes.
    pub duplicate_min_size: u64,
    /// Where the UI writes reports; the current directory when unset.
    pub export_dir: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            threads: 0,
            top_files: 5000,
            duplicate_min_size: 1024 * 1024,
            export_dir: None,
        }
    }
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        let base = if cfg!(windows) {
            std::env::var_os("APPDATA").map(PathBuf::from)
        } else {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))
        };
        base.map(|b| b.join("diskscope").join("config.json"))
    }

    /// Reads settings; a missing file means defaults.
    pub fn load(path: &Path) -> Result<Self> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(Error::io(format!("cannot read {}", path.display()), e)),
        };
        let mut config: Self = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| Error::Config(format!("{}: {e}", path.display())))?;
        config.threads = config.threads.min(64);
        config.top_files = config.top_files.clamp(1, 100_000);
        Ok(config)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let context = || format!("cannot write {}", path.display());
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| Error::io(context(), e))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| Error::Config(e.to_string()))?;
        fs::write(path, json + "\n").map_err(|e| Error::io(context(), e))
    }

    pub fn effective_threads(&self) -> usize {
        match self.threads {
            0 => default_threads(),
            n => n,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_defaults_and_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("config.json");
        assert_eq!(Config::load(&path).unwrap(), Config::default());

        let config = Config {
            threads: 3,
            export_dir: Some("x".into()),
            ..Config::default()
        };
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);

        fs::write(&path, r#"{"threads": 5}"#).unwrap();
        assert_eq!(Config::load(&path).unwrap().threads, 5);
        assert_eq!(Config::load(&path).unwrap().top_files, 5000);

        fs::write(&path, "{oops").unwrap();
        assert!(matches!(Config::load(&path), Err(Error::Config(_))));
    }
}
