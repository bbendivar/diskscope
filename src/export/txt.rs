use std::io::{self, Write};

use super::{Report, modified};
use crate::errors::ErrorLog;
use crate::text;

fn section(out: &mut impl Write, title: &str) -> io::Result<()> {
    writeln!(out, "\n{title}\n{}", "-".repeat(title.chars().count()))
}

fn field(out: &mut impl Write, name: &str, value: impl std::fmt::Display) -> io::Result<()> {
    writeln!(out, "{:<16}{value}", format!("{name}:"))
}

fn write_errors(out: &mut impl Write, errors: &ErrorLog) -> io::Result<()> {
    for (kind, n) in &errors.counts {
        writeln!(out, "{:>12}  {}", text::count(*n), kind.label())?;
    }
    writeln!(out)?;
    for e in &errors.records {
        writeln!(
            out,
            "{}\n    {}",
            text::path(&e.path),
            text::sanitize(&e.message)
        )?;
    }
    let hidden = errors.total() - errors.records.len() as u64;
    if hidden > 0 {
        writeln!(out, "... and {} more", text::count(hidden))?;
    }
    Ok(())
}

pub(super) fn write(out: &mut impl Write, report: &Report<'_>) -> io::Result<()> {
    let scan = report.scan;
    let meta = report.metadata();
    let t = &scan.totals;
    writeln!(out, "DISKSCOPE REPORT\n================")?;
    field(out, "Location", text::path(&scan.root))?;
    field(out, "Status", scan.status.label())?;
    field(out, "Started", &meta.started)?;
    field(out, "Finished", &meta.finished)?;
    field(out, "Duration", text::duration(scan.duration))?;
    field(
        out,
        "Total size",
        format_args!("{} ({} bytes)", text::bytes(t.bytes), text::count(t.bytes)),
    )?;
    field(out, "Files", text::count(t.files))?;
    field(out, "Folders", text::count(t.folders))?;
    field(out, "Links skipped", text::count(t.links_skipped))?;
    if t.cloud_files > 0 {
        field(
            out,
            "Online-only",
            format_args!(
                "{} files, {} (counted above, not stored on this disk)",
                text::count(t.cloud_files),
                text::bytes(t.cloud_bytes)
            ),
        )?;
    }
    field(out, "Errors", text::count(meta.errors))?;
    field(
        out,
        "Created by",
        format_args!("{} {}", meta.tool, meta.version),
    )?;

    section(
        out,
        &format!(
            "LARGEST FOLDERS ({} of {})",
            text::count(meta.folders_listed as u64),
            text::count(t.folders)
        ),
    )?;
    writeln!(out, "{:>10} {:>7} {:>12}  PATH", "SIZE", "SHARE", "FILES")?;
    for f in report.folders() {
        writeln!(
            out,
            "{:>10} {:>6.1}% {:>12}  {}{}",
            text::bytes(f.size_bytes),
            f.percent,
            text::count(f.files),
            text::path(&f.path),
            if f.unreadable { "  [unreadable]" } else { "" }
        )?;
    }

    section(
        out,
        &format!(
            "LARGEST FILES ({} of {})",
            text::count(meta.files_listed as u64),
            text::count(t.files)
        ),
    )?;
    writeln!(out, "{:>10}  {:<20}  PATH", "SIZE", "MODIFIED (UTC)")?;
    for f in report.files() {
        writeln!(
            out,
            "{:>10}  {:<20}  {}",
            text::bytes(f.size_bytes),
            f.modified.as_deref().unwrap_or("-"),
            text::path(f.path)
        )?;
    }

    section(out, "EXTENSIONS")?;
    writeln!(
        out,
        "{:>10} {:>7} {:>12}  EXTENSION",
        "SIZE", "SHARE", "FILES"
    )?;
    for e in report.extensions() {
        writeln!(
            out,
            "{:>10} {:>6.1}% {:>12}  {}",
            text::bytes(e.size_bytes),
            e.percent,
            text::count(e.files),
            text::sanitize(e.extension)
        )?;
    }

    if let Some((summary, dup)) = report.duplicates() {
        section(out, "DUPLICATE FILES")?;
        field(out, "Status", dup.status.label())?;
        field(out, "Minimum size", text::bytes(summary.min_size_bytes))?;
        field(out, "Groups", text::count(summary.groups as u64))?;
        field(out, "Wasted space", text::bytes(summary.wasted_bytes))?;
        field(out, "Cloud skipped", text::count(summary.cloud_skipped))?;
        field(out, "Errors", text::count(summary.errors))?;
        for g in &dup.groups {
            writeln!(
                out,
                "\n{} wasted: {} copies of {}  [blake3 {}]",
                text::bytes(g.wasted()),
                text::count(g.files.len() as u64),
                text::bytes(g.size),
                g.hash
            )?;
            for f in &g.files {
                writeln!(
                    out,
                    "    {:<20}  {}",
                    modified(f.modified).as_deref().unwrap_or("-"),
                    text::path(&f.path)
                )?;
                for link in &f.hard_links {
                    writeln!(out, "    {:<20}    = {}", "hard link", text::path(link))?;
                }
            }
        }
    }

    if meta.errors > 0 {
        section(out, "ERRORS")?;
        write_errors(out, &scan.errors)?;
    }
    if let Some(dup) = report.duplicates
        && dup.errors.total() > 0
    {
        section(out, "ERRORS DURING DUPLICATE SEARCH")?;
        write_errors(out, &dup.errors)?;
    }
    Ok(())
}
