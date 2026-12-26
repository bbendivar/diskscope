//! Error types: fatal application errors and per-entry scan errors.

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;

pub type Result<T> = std::result::Result<T, Error>;

/// An error that stops the current operation.
#[derive(Debug)]
pub enum Error {
    InvalidPath {
        path: PathBuf,
        reason: String,
    },
    Io {
        context: String,
        source: io::Error,
    },
    Config(String),
    Export(String),
    /// A worker died unexpectedly.
    Internal(String),
}

impl Error {
    pub fn io(context: impl Into<String>, source: io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }

    /// True when the reader of our output went away (`diskscope ... | head`).
    pub fn is_broken_pipe(&self) -> bool {
        matches!(self, Self::Io { source, .. } if source.kind() == io::ErrorKind::BrokenPipe)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPath { path, reason } => {
                write!(f, "cannot use path '{}': {reason}", path.display())
            }
            Self::Io { context, source } => write!(f, "{context}: {source}"),
            Self::Config(m) => write!(f, "configuration: {m}"),
            Self::Export(m) => write!(f, "export: {m}"),
            Self::Internal(m) => write!(f, "internal error: {m}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Category of a recoverable error met while scanning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    AccessDenied,
    NotFound,
    Locked,
    BrokenLink,
    InvalidPath,
    Disconnected,
    /// The file changed while it was being read.
    Changed,
    Other,
}

impl ErrorKind {
    pub fn classify(err: &io::Error) -> Self {
        #[cfg(windows)]
        if let Some(code) = err.raw_os_error() {
            // Win32 system error codes.
            match code {
                5 | 1314 => return Self::AccessDenied,
                2 | 3 => return Self::NotFound,
                32 | 33 => return Self::Locked,
                1920 | 1921 | 4390..=4394 => return Self::BrokenLink,
                123 | 161 | 206 | 267 => return Self::InvalidPath,
                21 | 53 | 55 | 59 | 64 | 67 | 433 | 1167 | 1617 => return Self::Disconnected,
                _ => {}
            }
        }
        match err.kind() {
            io::ErrorKind::PermissionDenied => Self::AccessDenied,
            io::ErrorKind::NotFound => Self::NotFound,
            io::ErrorKind::InvalidInput | io::ErrorKind::InvalidFilename => Self::InvalidPath,
            _ => Self::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::AccessDenied => "Access denied",
            Self::NotFound => "Not found (removed during scan)",
            Self::Locked => "Locked by another process",
            Self::BrokenLink => "Broken link",
            Self::InvalidPath => "Invalid path",
            Self::Disconnected => "Drive disconnected",
            Self::Changed => "Changed while reading",
            Self::Other => "Other filesystem error",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ErrorRecord {
    pub kind: ErrorKind,
    #[serde(serialize_with = "crate::models::serialize_path")]
    pub path: PathBuf,
    pub message: String,
}

/// Counts every error, but keeps details only for the first [`ErrorLog::MAX_RECORDS`].
#[derive(Debug, Clone, Default, Serialize)]
pub struct ErrorLog {
    pub counts: BTreeMap<ErrorKind, u64>,
    pub records: Vec<ErrorRecord>,
}

impl ErrorLog {
    pub const MAX_RECORDS: usize = 1000;

    pub fn record_io(&mut self, path: &Path, err: &io::Error) -> ErrorKind {
        let kind = ErrorKind::classify(err);
        self.record(kind, path, err.to_string());
        kind
    }

    pub fn record(&mut self, kind: ErrorKind, path: &Path, message: String) {
        *self.counts.entry(kind).or_default() += 1;
        if self.records.len() < Self::MAX_RECORDS {
            self.records.push(ErrorRecord {
                kind,
                path: crate::filesystem::paths::to_display(path),
                message,
            });
        }
    }

    pub fn total(&self) -> u64 {
        self.counts.values().sum()
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn classifies_windows_codes() {
        for (code, kind) in [
            (5, ErrorKind::AccessDenied),
            (3, ErrorKind::NotFound),
            (32, ErrorKind::Locked),
            (1921, ErrorKind::BrokenLink),
            (123, ErrorKind::InvalidPath),
            (1167, ErrorKind::Disconnected),
            (1, ErrorKind::Other),
        ] {
            assert_eq!(
                ErrorKind::classify(&io::Error::from_raw_os_error(code)),
                kind,
                "code {code}"
            );
        }
    }

    #[test]
    fn log_is_bounded_but_counts_everything() {
        let mut log = ErrorLog::default();
        for _ in 0..ErrorLog::MAX_RECORDS + 50 {
            log.record(ErrorKind::Other, Path::new("x"), String::new());
        }
        assert_eq!(log.records.len(), ErrorLog::MAX_RECORDS);
        assert_eq!(log.total(), ErrorLog::MAX_RECORDS as u64 + 50);
    }
}
