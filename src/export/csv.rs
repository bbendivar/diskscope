//! One rectangular table. `record_type` tells what a row describes; columns
//! that do not apply to it are empty.

use std::io::{self, Write};

use ::csv::{Writer, WriterBuilder};
use serde::Serialize;

use super::{Report, modified};
use crate::errors::ErrorLog;
use crate::models::{DuplicateFile, DuplicateGroup};

const COLUMNS: [&str; 10] = [
    "record_type",
    "path",
    "name",
    "size_bytes",
    "files",
    "folders",
    "percent",
    "modified",
    "group",
    "detail",
];

/// Field order must match [`COLUMNS`].
#[derive(Default, Serialize)]
struct Row<'a> {
    record_type: &'a str,
    path: &'a str,
    name: &'a str,
    size_bytes: Option<u64>,
    files: Option<u64>,
    folders: Option<u64>,
    percent: Option<f64>,
    modified: Option<String>,
    /// Blake3 hash shared by the files of a duplicate group.
    group: &'a str,
    detail: &'a str,
}

/// Writes each field of a flat struct as a row of its own.
fn write_fields(
    csv: &mut Writer<impl Write>,
    record_type: &str,
    value: &impl Serialize,
) -> io::Result<()> {
    if let serde_json::Value::Object(fields) = serde_json::to_value(value)? {
        for (name, value) in &fields {
            let detail = match value {
                serde_json::Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            csv.serialize(Row {
                record_type,
                name,
                detail: &detail,
                ..Row::default()
            })?;
        }
    }
    Ok(())
}

fn write_errors(
    csv: &mut Writer<impl Write>,
    count_type: &str,
    record_type: &str,
    errors: &ErrorLog,
) -> io::Result<()> {
    write_fields(csv, count_type, &errors.counts)?;
    for e in &errors.records {
        csv.serialize(Row {
            record_type,
            path: &e.path.to_string_lossy(),
            name: e.kind.label(),
            detail: &e.message,
            ..Row::default()
        })?;
    }
    Ok(())
}

fn duplicate_row<'a>(
    record_type: &'a str,
    path: &'a str,
    group: &'a DuplicateGroup,
    file: &DuplicateFile,
    detail: &'a str,
) -> Row<'a> {
    Row {
        record_type,
        path,
        size_bytes: Some(group.size),
        modified: modified(file.modified),
        group: &group.hash,
        detail,
        ..Row::default()
    }
}

pub(super) fn write(out: &mut impl Write, report: &Report<'_>) -> io::Result<()> {
    let mut csv = WriterBuilder::new().has_headers(false).from_writer(out);
    csv.write_record(COLUMNS)?;
    write_fields(&mut csv, "metadata", &report.metadata())?;
    for f in report.folders() {
        csv.serialize(Row {
            record_type: "folder",
            path: &f.path.to_string_lossy(),
            size_bytes: Some(f.size_bytes),
            files: Some(f.files),
            folders: Some(f.folders),
            percent: Some(f.percent),
            detail: if f.unreadable { "unreadable" } else { "" },
            ..Row::default()
        })?;
    }
    for f in report.files() {
        csv.serialize(Row {
            record_type: "file",
            path: &f.path.to_string_lossy(),
            size_bytes: Some(f.size_bytes),
            modified: f.modified,
            ..Row::default()
        })?;
    }
    for e in report.extensions() {
        csv.serialize(Row {
            record_type: "extension",
            name: e.extension,
            size_bytes: Some(e.size_bytes),
            files: Some(e.files),
            percent: Some(e.percent),
            ..Row::default()
        })?;
    }
    write_errors(&mut csv, "error_count", "error", &report.scan.errors)?;
    if let Some((summary, dup)) = report.duplicates() {
        write_fields(&mut csv, "duplicate_summary", &summary)?;
        for g in &dup.groups {
            for f in &g.files {
                let main = f.path.to_string_lossy();
                csv.serialize(duplicate_row("duplicate_file", &main, g, f, ""))?;
                for link in &f.hard_links {
                    csv.serialize(duplicate_row(
                        "duplicate_hard_link",
                        &link.to_string_lossy(),
                        g,
                        f,
                        &format!("same file as {main}"),
                    ))?;
                }
            }
        }
        write_errors(
            &mut csv,
            "duplicate_error_count",
            "duplicate_error",
            &dup.errors,
        )?;
    }
    csv.flush()
}
