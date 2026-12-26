//! Report export.
//!
//! All formats show the same data, taken from [`Report`]. Rows are produced
//! one at a time, so even a report with every folder needs little memory.

mod csv;
mod json;
mod txt;

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Serialize;

use crate::analyzer::folders;
use crate::errors::{Error, Result};
use crate::filesystem::paths;
use crate::models::{DuplicateReport, FolderId, ScanResult, Status, Totals, serialize_path};
use crate::text;

/// Raised when fields are renamed or removed.
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum ExportFormat {
    Json,
    Csv,
    Txt,
}

impl ExportFormat {
    pub const ALL: [Self; 3] = [Self::Json, Self::Csv, Self::Txt];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Csv => "csv",
            Self::Txt => "txt",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExportOptions {
    /// Largest folders to include; `None` for all.
    pub max_folders: Option<usize>,
    /// Largest files to include, out of those the scan kept.
    pub max_files: usize,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            max_folders: Some(1000),
            max_files: 1000,
        }
    }
}

#[derive(Serialize)]
struct Metadata<'a> {
    tool: &'static str,
    version: &'static str,
    schema_version: u32,
    #[serde(serialize_with = "serialize_path")]
    root: &'a Path,
    started: String,
    finished: String,
    duration_seconds: f64,
    status: Status,
    #[serde(flatten)]
    totals: Totals,
    errors: u64,
    /// The lists may be shorter than what was scanned.
    folders_listed: usize,
    files_listed: usize,
}

#[derive(Serialize)]
struct FolderRow {
    #[serde(serialize_with = "serialize_path")]
    path: PathBuf,
    size_bytes: u64,
    files: u64,
    folders: u64,
    percent: f64,
    /// Not (fully) readable, so the numbers are too low.
    unreadable: bool,
}

#[derive(Serialize)]
struct FileRow<'a> {
    #[serde(serialize_with = "serialize_path")]
    path: &'a Path,
    size_bytes: u64,
    modified: Option<String>,
}

#[derive(Serialize)]
struct ExtensionRow<'a> {
    extension: &'a str,
    files: u64,
    size_bytes: u64,
    percent: f64,
}

#[derive(Serialize)]
struct DuplicateSummary {
    started: String,
    duration_seconds: f64,
    status: Status,
    min_size_bytes: u64,
    groups: usize,
    wasted_bytes: u64,
    files_seen: u64,
    files_hashed: u64,
    bytes_hashed: u64,
    cloud_skipped: u64,
    errors: u64,
}

struct Report<'a> {
    scan: &'a ScanResult,
    duplicates: Option<&'a DuplicateReport>,
    folders: Vec<FolderId>,
    max_files: usize,
}

fn percent(part: u64, whole: u64) -> f64 {
    (text::percent(part, whole) * 10_000.0).round() / 10_000.0
}

fn modified(t: Option<SystemTime>) -> Option<String> {
    t.map(text::timestamp)
}

impl<'a> Report<'a> {
    fn new(
        scan: &'a ScanResult,
        duplicates: Option<&'a DuplicateReport>,
        options: &ExportOptions,
    ) -> Self {
        Self {
            scan,
            duplicates,
            folders: folders::largest(&scan.tree, options.max_folders.unwrap_or(usize::MAX)),
            max_files: options.max_files,
        }
    }

    fn metadata(&self) -> Metadata<'a> {
        let s = self.scan;
        Metadata {
            tool: "DiskScope",
            version: env!("CARGO_PKG_VERSION"),
            schema_version: SCHEMA_VERSION,
            root: &s.root,
            started: text::timestamp(s.started),
            finished: text::timestamp(s.started + s.duration),
            duration_seconds: s.duration.as_secs_f64(),
            status: s.status,
            totals: s.totals,
            errors: s.errors.total(),
            folders_listed: self.folders.len(),
            files_listed: self.files().len(),
        }
    }

    fn folders(&self) -> impl Iterator<Item = FolderRow> {
        let tree = &self.scan.tree;
        self.folders.iter().map(|&id| {
            let f = tree.get(id);
            FolderRow {
                path: tree.path(id),
                size_bytes: f.bytes,
                files: f.files,
                folders: f.folders,
                percent: percent(f.bytes, self.scan.totals.bytes),
                unreadable: f.unreadable,
            }
        })
    }

    fn files(&self) -> impl ExactSizeIterator<Item = FileRow<'a>> + use<'a> {
        let files = &self.scan.largest;
        files[..self.max_files.min(files.len())]
            .iter()
            .map(|f| FileRow {
                path: &f.path,
                size_bytes: f.size,
                modified: modified(f.modified),
            })
    }

    fn extensions(&self) -> impl Iterator<Item = ExtensionRow<'a>> + use<'a> {
        let total = self.scan.totals.bytes;
        self.scan.extensions.iter().map(move |e| ExtensionRow {
            extension: &e.extension,
            files: e.files,
            size_bytes: e.bytes,
            percent: percent(e.bytes, total),
        })
    }

    fn duplicates(&self) -> Option<(DuplicateSummary, &'a DuplicateReport)> {
        self.duplicates.map(|d| {
            let summary = DuplicateSummary {
                started: text::timestamp(d.started),
                duration_seconds: d.duration.as_secs_f64(),
                status: d.status,
                min_size_bytes: d.min_size,
                groups: d.groups.len(),
                wasted_bytes: d.wasted(),
                files_seen: d.files_seen,
                files_hashed: d.files_hashed,
                bytes_hashed: d.bytes_hashed,
                cloud_skipped: d.cloud_skipped,
                errors: d.errors.total(),
            };
            (summary, d)
        })
    }
}

/// For example `diskscope-C-20260131-120000.json`.
pub fn default_file_name(scan: &ScanResult, format: ExportFormat) -> String {
    let mut slug = String::new();
    for c in scan.root.to_string_lossy().chars().take(60) {
        if c.is_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = match slug.trim_end_matches('-') {
        "" => "root",
        s => s,
    };
    format!(
        "diskscope-{slug}-{}.{}",
        text::file_timestamp(scan.started),
        format.extension()
    )
}

/// Writes a report to any writer.
pub fn write_report(
    out: &mut impl Write,
    scan: &ScanResult,
    duplicates: Option<&DuplicateReport>,
    format: ExportFormat,
    options: &ExportOptions,
) -> io::Result<()> {
    let report = Report::new(scan, duplicates, options);
    match format {
        ExportFormat::Json => json::write(out, &report),
        ExportFormat::Csv => csv::write(out, &report),
        ExportFormat::Txt => txt::write(out, &report),
    }
}

/// Deletes the unfinished file unless it was moved to its final name.
struct TempFile(Option<PathBuf>);

impl Drop for TempFile {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

/// Writes a report file. The file appears only once it is complete. An
/// existing file is an error unless `overwrite` is set.
pub fn export_to_path(
    scan: &ScanResult,
    duplicates: Option<&DuplicateReport>,
    format: ExportFormat,
    options: &ExportOptions,
    path: &Path,
    overwrite: bool,
) -> Result<()> {
    let shown = text::path(path);
    let exists = || Error::Export(format!("{shown} already exists"));
    let cannot_write = |e| Error::io(format!("cannot write {shown}"), e);

    let target = std::path::absolute(path)
        .map(|p| paths::to_verbatim(&p))
        .map_err(cannot_write)?;
    let (Some(dir), Some(name)) = (target.parent(), target.file_name()) else {
        return Err(Error::Export(format!("{shown} is not a file name")));
    };
    if !dir.is_dir() {
        return Err(Error::Export(format!(
            "folder {} does not exist",
            text::path(&paths::to_display(dir))
        )));
    }
    if target.is_dir() {
        return Err(Error::Export(format!("{shown} is a folder")));
    }
    if !overwrite && target.symlink_metadata().is_ok() {
        return Err(exists());
    }

    let (file, mut temp) = create_temp(dir, name).map_err(cannot_write)?;
    let mut out = BufWriter::with_capacity(256 * 1024, file);
    write_report(&mut out, scan, duplicates, format, options)
        .and_then(|()| out.into_inner().map_err(|e| e.into_error()))
        .and_then(|file| file.sync_all())
        .map_err(cannot_write)?;

    if let Some(from) = &temp.0 {
        if overwrite {
            fs::rename(from, &target).map_err(cannot_write)?;
        } else {
            rename_new(from, &target).map_err(|e| match e.kind() {
                io::ErrorKind::AlreadyExists => exists(),
                _ => cannot_write(e),
            })?;
        }
    }
    temp.0 = None;
    Ok(())
}

fn create_temp(dir: &Path, name: &std::ffi::OsStr) -> io::Result<(File, TempFile)> {
    let mut attempt = 0;
    loop {
        let mut temp_name = name.to_os_string();
        temp_name.push(format!(".{}-{attempt}.tmp", std::process::id()));
        let path = dir.join(temp_name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((file, TempFile(Some(path)))),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempt < 100 => attempt += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Renames without replacing: unlike `fs::rename`, fails if `to` exists.
#[cfg(windows)]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain([0]).collect() };
    let (from, to) = (wide(from), wide(to));
    // SAFETY: both strings are NUL-terminated and outlive the call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)?;
    fs::remove_file(from)
}
