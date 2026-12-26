//! Non-interactive commands. Results go to stdout, everything else to stderr.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use super::{Command, EXIT_CANCELLED, console};
use crate::analyzer::duplicates::{DuplicateOptions, spawn_duplicates};
use crate::analyzer::{folders, large_files};
use crate::config::Config;
use crate::errors::{Error, ErrorLog, Result};
use crate::export::{self, ExportOptions};
use crate::models::{DuplicateReport, FolderTree, ScanResult, Status};
use crate::scanner::{ScanOptions, spawn_scan};
use crate::text;

pub struct Runner {
    config: Config,
    verbose: bool,
    quiet: bool,
}

impl Runner {
    pub fn new(config: Config, verbose: bool, quiet: bool) -> Self {
        console::handle_ctrl_c();
        Self {
            config,
            verbose,
            quiet,
        }
    }

    pub fn run(&self, command: Command) -> Result<ExitCode> {
        let mut out = io::BufWriter::new(io::stdout().lock());
        let status = self.execute(command, &mut out)?;
        Ok(match status {
            Status::Completed => ExitCode::SUCCESS,
            Status::Cancelled => ExitCode::from(EXIT_CANCELLED),
            Status::Disconnected => ExitCode::FAILURE,
        })
    }

    fn execute(&self, command: Command, out: &mut impl Write) -> Result<Status> {
        let printed = |r: io::Result<()>| r.map_err(|e| Error::io("cannot write output", e));
        match command {
            Command::Tui { .. } => unreachable!("handled by the caller"),
            Command::Scan { path, top } => {
                let scan = self.scan(path, 0)?;
                printed(print_overview(out, &scan).and_then(|()| print_folders(out, &scan, top)))?;
                self.finish(out, scan.status, &scan.errors)
            }
            Command::Largest {
                path,
                top,
                min_size,
                sort,
            } => {
                let scan = self.scan(path, top)?;
                printed((|| {
                    writeln!(out, "{:>10}  {:<20}  PATH", "SIZE", "MODIFIED (UTC)")?;
                    for i in large_files::select(&scan.largest, "", min_size, sort.into()) {
                        let f = &scan.largest[i];
                        let modified = f.modified.map(text::timestamp).unwrap_or_default();
                        let size = text::bytes(f.size);
                        writeln!(out, "{size:>10}  {modified:<20}  {}", text::path(&f.path))?;
                    }
                    Ok(())
                })())?;
                self.finish(out, scan.status, &scan.errors)
            }
            Command::Extensions { path, top } => {
                let scan = self.scan(path, 0)?;
                printed(print_extensions(out, &scan, top))?;
                self.finish(out, scan.status, &scan.errors)
            }
            Command::Duplicates {
                path,
                min_size,
                top,
            } => {
                let report = self.duplicates(path, min_size)?;
                printed(print_duplicates(out, &report, top))?;
                self.finish(out, report.status, &report.errors)
            }
            Command::Export {
                path,
                format,
                output,
                force,
                all_folders,
                top,
                duplicates,
            } => {
                // Fail before a long scan, not after it.
                if let Some(o) = output.as_deref().filter(|o| !force && o.exists()) {
                    return Err(Error::Export(format!(
                        "{} already exists (use --force to replace it)",
                        o.display()
                    )));
                }
                let scan = self.scan(path.clone(), top)?;
                let mut status = scan.status;
                let report = if duplicates && status == Status::Completed {
                    let report = self.duplicates(path, None)?;
                    status = report.status;
                    Some(report)
                } else {
                    None
                };
                let target =
                    output.unwrap_or_else(|| export::default_file_name(&scan, format).into());
                let options = ExportOptions {
                    max_folders: (!all_folders).then_some(1000),
                    max_files: top,
                };
                export::export_to_path(&scan, report.as_ref(), format, &options, &target, force)?;
                let shown = std::path::absolute(&target).unwrap_or(target);
                printed(writeln!(out, "Report written to {}", text::path(&shown)))?;
                if let Some(report) = &report {
                    self.print_errors(&report.errors);
                }
                self.finish(out, status, &scan.errors)
            }
        }
    }

    fn scan(&self, root: PathBuf, top_files: usize) -> Result<ScanResult> {
        let job = spawn_scan(ScanOptions {
            root,
            threads: self.config.effective_threads(),
            top_files,
        });
        console::wait(job, self.quiet, |p| {
            format!(
                "Scanning: {} files, {} folders, {} ({})",
                text::count(p.files),
                text::count(p.folders),
                text::bytes(p.bytes),
                text::duration(p.elapsed)
            )
        })
    }

    fn duplicates(&self, root: PathBuf, min_size: Option<u64>) -> Result<DuplicateReport> {
        let job = spawn_duplicates(DuplicateOptions {
            root,
            min_size: min_size.unwrap_or(self.config.duplicate_min_size),
            threads: self.config.effective_threads(),
        });
        console::wait(job, self.quiet, |p| {
            format!(
                "{}: {} files, {} candidates, {} of {} read ({})",
                p.phase.label(),
                text::count(p.files_seen),
                text::count(p.candidates),
                text::bytes(p.bytes_done),
                text::bytes(p.bytes_total),
                text::duration(p.elapsed)
            )
        })
    }

    /// Flushes the results first so that the error summary comes after them.
    fn finish(&self, out: &mut impl Write, status: Status, errors: &ErrorLog) -> Result<Status> {
        out.flush()
            .map_err(|e| Error::io("cannot write output", e))?;
        self.print_errors(errors);
        if status != Status::Completed {
            eprintln!("{}", status.label());
        }
        Ok(status)
    }

    fn print_errors(&self, errors: &ErrorLog) {
        if errors.total() == 0 {
            return;
        }
        eprintln!("\n{} items could not be read:", text::count(errors.total()));
        for (kind, n) in &errors.counts {
            eprintln!("  {:>8}  {}", text::count(*n), kind.label());
        }
        if self.verbose {
            for r in &errors.records {
                eprintln!("  {}: {}", text::path(&r.path), r.message);
            }
            let hidden = errors.total() - errors.records.len() as u64;
            if hidden > 0 {
                eprintln!("  ... and {} more", text::count(hidden));
            }
        } else {
            eprintln!("  (use --verbose to list them)");
        }
    }
}

fn print_overview(out: &mut impl Write, scan: &ScanResult) -> io::Result<()> {
    let t = &scan.totals;
    writeln!(out, "Path:      {}", text::path(&scan.root))?;
    writeln!(out, "Status:    {}", scan.status.label())?;
    writeln!(out, "Files:     {}", text::count(t.files))?;
    writeln!(out, "Folders:   {}", text::count(t.folders))?;
    writeln!(out, "Size:      {}", text::bytes(t.bytes))?;
    if t.cloud_files > 0 {
        writeln!(
            out,
            "           including {} in {} online-only cloud files",
            text::bytes(t.cloud_bytes),
            text::count(t.cloud_files)
        )?;
    }
    if t.links_skipped > 0 {
        writeln!(
            out,
            "Links:     {} (not followed)",
            text::count(t.links_skipped)
        )?;
    }
    writeln!(out, "Duration:  {}", text::duration(scan.duration))
}

fn print_folders(out: &mut impl Write, scan: &ScanResult, top: usize) -> io::Result<()> {
    let tree = &scan.tree;
    let root = tree.get(FolderTree::ROOT);
    let mut children = tree.children(FolderTree::ROOT).to_vec();
    folders::sort(tree, &mut children, folders::FolderSort::Size);
    writeln!(
        out,
        "\n{:>10}  {:>6}  {:>12}  FOLDER",
        "SIZE", "SHARE", "FILES"
    )?;
    let mut row = |bytes, files, name: &str| {
        writeln!(
            out,
            "{:>10}  {:>5.1}%  {:>12}  {name}",
            text::bytes(bytes),
            text::percent(bytes, root.bytes),
            text::count(files)
        )
    };
    for &id in children.iter().take(top) {
        let f = tree.get(id);
        let mark = if f.unreadable { "  (unreadable)" } else { "" };
        let name = text::path(Path::new(&*f.name));
        row(f.bytes, f.files, &format!("{name}{mark}"))?;
    }
    if children.len() > top {
        let rest = children[top..].iter().map(|&id| tree.get(id));
        let (bytes, files) = rest.fold((0, 0), |(b, n), f| (b + f.bytes, n + f.files));
        let hidden = text::count((children.len() - top) as u64);
        row(bytes, files, &format!("({hidden} more folders)"))?;
    }
    if root.own_files > 0 {
        row(
            root.own_bytes,
            root.own_files,
            "(files directly in this folder)",
        )?;
    }
    Ok(())
}

fn print_extensions(out: &mut impl Write, scan: &ScanResult, top: usize) -> io::Result<()> {
    writeln!(
        out,
        "{:<18} {:>10}  {:>6}  {:>12}",
        "EXTENSION", "SIZE", "SHARE", "FILES"
    )?;
    for e in scan.extensions.iter().take(top) {
        writeln!(
            out,
            "{:<18} {:>10}  {:>5.1}%  {:>12}",
            text::sanitize(&e.extension),
            text::bytes(e.bytes),
            text::percent(e.bytes, scan.totals.bytes),
            text::count(e.files)
        )?;
    }
    if scan.extensions.len() > top {
        let hidden = scan.extensions.len() - top;
        writeln!(out, "({} more extensions)", text::count(hidden as u64))?;
    }
    Ok(())
}

fn print_duplicates(out: &mut impl Write, r: &DuplicateReport, top: usize) -> io::Result<()> {
    writeln!(
        out,
        "{} duplicate groups, {} wasted (files of at least {}, {} files checked)",
        text::count(r.groups.len() as u64),
        text::bytes(r.wasted()),
        text::bytes(r.min_size),
        text::count(r.files_seen)
    )?;
    if r.cloud_skipped > 0 {
        let n = text::count(r.cloud_skipped);
        writeln!(out, "{n} online-only cloud files were not compared")?;
    }
    for g in r.groups.iter().take(top) {
        writeln!(
            out,
            "\n{} wasted: {} copies of {}  [blake3 {}]",
            text::bytes(g.wasted()),
            g.files.len(),
            text::bytes(g.size),
            &g.hash[..16]
        )?;
        for f in &g.files {
            writeln!(out, "  {}", text::path(&f.path))?;
            for link in &f.hard_links {
                writeln!(
                    out,
                    "    = {} (hard link, no extra space)",
                    text::path(link)
                )?;
            }
        }
    }
    if r.groups.len() > top {
        let hidden = text::count((r.groups.len() - top) as u64);
        writeln!(out, "\n({hidden} more groups; raise --top to see them)")?;
    }
    Ok(())
}
