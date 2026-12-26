use std::io::{self, Write};
use std::path::PathBuf;

use serde::{Serialize, Serializer};

use super::{DuplicateSummary, FileRow, Metadata, Report, modified};
use crate::errors::ErrorLog;
use crate::models::DuplicateGroup;

/// Serializes the items of an iterator one by one.
fn stream<S, I>(items: I, s: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
    I: IntoIterator,
    I::Item: Serialize,
{
    s.collect_seq(items)
}

struct Folders<'a>(&'a Report<'a>);
struct Files<'a>(&'a Report<'a>);
struct Extensions<'a>(&'a Report<'a>);
struct Groups<'a>(&'a [DuplicateGroup]);
struct Paths<'a>(&'a [PathBuf]);

impl Serialize for Folders<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        stream(self.0.folders(), s)
    }
}

impl Serialize for Files<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        stream(self.0.files(), s)
    }
}

impl Serialize for Extensions<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        stream(self.0.extensions(), s)
    }
}

impl Serialize for Paths<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        stream(self.0.iter().map(|p| p.to_string_lossy()), s)
    }
}

#[derive(Serialize)]
struct Copy<'a> {
    #[serde(flatten)]
    file: FileRow<'a>,
    hard_links: Paths<'a>,
}

#[derive(Serialize)]
struct Group<'a> {
    hash: &'a str,
    size_bytes: u64,
    wasted_bytes: u64,
    files: Vec<Copy<'a>>,
}

impl Serialize for Groups<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let groups = self.0.iter().map(|g| Group {
            hash: &g.hash,
            size_bytes: g.size,
            wasted_bytes: g.wasted(),
            files: g
                .files
                .iter()
                .map(|f| Copy {
                    file: FileRow {
                        path: &f.path,
                        size_bytes: g.size,
                        modified: modified(f.modified),
                    },
                    hard_links: Paths(&f.hard_links),
                })
                .collect(),
        });
        stream(groups, s)
    }
}

#[derive(Serialize)]
struct Duplicates<'a> {
    summary: DuplicateSummary,
    groups: Groups<'a>,
    errors: &'a ErrorLog,
}

#[derive(Serialize)]
struct Document<'a> {
    metadata: Metadata<'a>,
    folders: Folders<'a>,
    largest_files: Files<'a>,
    extensions: Extensions<'a>,
    errors: &'a ErrorLog,
    #[serde(skip_serializing_if = "Option::is_none")]
    duplicates: Option<Duplicates<'a>>,
}

pub(super) fn write(out: &mut impl Write, report: &Report<'_>) -> io::Result<()> {
    let document = Document {
        metadata: report.metadata(),
        folders: Folders(report),
        largest_files: Files(report),
        extensions: Extensions(report),
        errors: &report.scan.errors,
        duplicates: report.duplicates().map(|(summary, dup)| Duplicates {
            summary,
            groups: Groups(&dup.groups),
            errors: &dup.errors,
        }),
    };
    serde_json::to_writer_pretty(&mut *out, &document)?;
    out.write_all(b"\n")
}
