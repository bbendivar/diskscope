use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};

use super::{heading, message};
use crate::filesystem::drives::Space;
use crate::models::{FolderTree, ScanResult};
use crate::scanner::ScanProgress;
use crate::text;
use crate::ui::theme;
use crate::ui::widgets::bar::{bar, percent};
use crate::ui::widgets::table::{self, Cell, cell, fit};

/// What the dashboard has to show.
pub enum Source<'a> {
    Empty,
    Running(&'a ScanProgress),
    Done(&'a ScanResult),
}

pub fn draw(frame: &mut Frame, area: Rect, source: Source, space: Option<Space>) {
    let (files, folders, bytes, elapsed, errors) = match &source {
        Source::Empty => {
            message(
                frame,
                area,
                "No scan yet. Press F2 to choose a drive or type a folder path.",
            );
            return;
        }
        Source::Running(p) => (p.files, p.folders, p.bytes, p.elapsed, p.errors),
        Source::Done(r) => (
            r.totals.files,
            r.totals.folders,
            r.totals.bytes,
            r.duration,
            r.errors.total(),
        ),
    };
    let [overview, extra, _, list_heading, list] = Layout::vertical([
        Constraint::Length(5),
        Constraint::Length(1),
        Constraint::Length(u16::from(area.height > 12)),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(area);

    heading(
        frame,
        Rect {
            height: overview.height.min(1),
            ..overview
        },
        "Storage Overview",
        "",
    );
    let body = Rect {
        y: overview.y + overview.height.min(1),
        height: overview.height.saturating_sub(1),
        ..overview
    };
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(body);
    facts(
        frame,
        left,
        &[
            ("Total Files", text::count(files)),
            ("Total Folders", text::count(folders)),
            ("Scanned Size", text::bytes(bytes)),
            ("Elapsed", text::duration(elapsed)),
        ],
    );
    let (used, usage) = space.map_or(("unknown".into(), "unknown".into()), |s| {
        (
            format!("{} of {}", text::bytes(s.used()), text::bytes(s.total)),
            format!(
                "{} {}",
                bar(s.used(), s.total, 10),
                percent(s.used(), s.total)
            ),
        )
    });
    let mut facts_right = vec![
        ("Drive Used", used),
        ("Drive Usage", usage),
        ("Errors", text::count(errors)),
    ];
    if let Source::Done(r) = &source {
        facts_right.push(("Links Skipped", text::count(r.totals.links_skipped)));
    }
    facts(frame, right, &facts_right);

    match source {
        Source::Empty => {}
        Source::Running(p) => {
            let line = format!("Reading: {}", p.current);
            frame.render_widget(
                Line::styled(fit(&line, extra.width as usize, true), theme::muted()),
                extra,
            );
            heading(frame, list_heading, "Folder Analysis", "still counting");
            let rows: Vec<Row> = p
                .top_level
                .iter()
                .take(list.height as usize)
                .map(|(name, size)| (name.clone(), *size, false))
                .collect();
            folder_rows(frame, list, &rows, p.bytes);
        }
        Source::Done(r) => {
            if r.totals.cloud_files > 0 {
                frame.render_widget(
                    Line::styled(
                        format!(
                            "Includes {} online-only cloud files ({}) that use no space on this disk.",
                            text::count(r.totals.cloud_files),
                            text::bytes(r.totals.cloud_bytes)
                        ),
                        theme::muted(),
                    ),
                    extra,
                );
            }
            heading(
                frame,
                list_heading,
                "Folder Analysis",
                "largest folders, Enter to browse",
            );
            // Children are sorted by size, so the first screenful is enough.
            let root = r.tree.get(FolderTree::ROOT);
            let mut rows: Vec<Row> = r
                .tree
                .children(FolderTree::ROOT)
                .iter()
                .take(list.height as usize)
                .map(|&id| {
                    let f = r.tree.get(id);
                    (
                        text::sanitize(&f.name.to_string_lossy()),
                        f.bytes,
                        f.unreadable,
                    )
                })
                .collect();
            if root.own_files > 0 {
                let at = rows.partition_point(|r| r.1 >= root.own_bytes);
                rows.insert(at, ("(files in this folder)".into(), root.own_bytes, false));
            }
            folder_rows(frame, list, &rows, root.bytes);
        }
    }
}

/// Name, size, incomplete.
type Row = (String, u64, bool);

fn folder_rows(frame: &mut Frame, area: Rect, rows: &[Row], total: u64) {
    table::draw(
        frame,
        area,
        &[
            table::left("Name", Constraint::Min(10)),
            table::right("Size", 10),
            table::left("Share", Constraint::Length(16)),
            table::right("", 6),
        ],
        None,
        rows.len(),
        |i| -> Vec<Cell> {
            let (name, size, incomplete) = &rows[i];
            let name = if *incomplete {
                format!("{name} (incomplete)")
            } else {
                name.clone()
            };
            vec![
                cell(name),
                cell(text::bytes(*size)),
                cell(bar(*size, total, 16)).style(theme::accent()),
                cell(percent(*size, total)),
            ]
        },
    );
}

fn facts(frame: &mut Frame, area: Rect, facts: &[(&str, String)]) {
    let lines: Vec<Line> = facts
        .iter()
        .map(|(name, value)| {
            Line::from(vec![
                Span::styled(format!("{name:<14}"), theme::muted()),
                Span::raw(value.as_str()),
            ])
        })
        .collect();
    frame.render_widget(ratatui::widgets::Paragraph::new(lines), area);
}
