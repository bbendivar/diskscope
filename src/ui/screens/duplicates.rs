use std::collections::HashSet;
use std::sync::Arc;

use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use super::{counted, heading, message, position, split};
use crate::analyzer::duplicates::{DuplicateJob, DuplicateProgress};
use crate::models::{DuplicateReport, Status};
use crate::text;
use crate::ui::theme;
use crate::ui::widgets::bar::{bar, percent};
use crate::ui::widgets::table::{self, ListState, cell, fit};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Group(usize),
    File(usize, usize),
    Link(usize, usize, usize),
}

pub struct RunningDuplicates {
    pub job: DuplicateJob,
    pub progress: DuplicateProgress,
}

#[derive(Default)]
pub struct Duplicates {
    pub running: Option<RunningDuplicates>,
    pub report: Option<Arc<DuplicateReport>>,
    pub expanded: HashSet<usize>,
    pub rows: Vec<Row>,
    pub list: ListState,
}

impl Duplicates {
    pub fn set_report(&mut self, report: DuplicateReport) {
        self.report = Some(Arc::new(report));
        self.expanded.clear();
        self.list = ListState::default();
        self.rebuild();
    }

    fn rebuild(&mut self) {
        self.rows.clear();
        let Some(report) = &self.report else { return };
        for (g, group) in report.groups.iter().enumerate() {
            self.rows.push(Row::Group(g));
            if self.expanded.contains(&g) {
                for (f, file) in group.files.iter().enumerate() {
                    self.rows.push(Row::File(g, f));
                    self.rows
                        .extend((0..file.hard_links.len()).map(|l| Row::Link(g, f, l)));
                }
            }
        }
    }

    /// Opens or closes the group the selection is in.
    pub fn toggle(&mut self) {
        let Some(&(Row::Group(g) | Row::File(g, _) | Row::Link(g, ..))) =
            self.rows.get(self.list.selected)
        else {
            return;
        };
        if !self.expanded.remove(&g) {
            self.expanded.insert(g);
        }
        self.rebuild();
        if let Some(at) = self.rows.iter().position(|r| *r == Row::Group(g)) {
            self.list.selected = at;
        }
    }
}

pub fn draw(frame: &mut Frame, area: Rect, state: &mut Duplicates, min_size: u64, has_scan: bool) {
    let [head, body, detail] = split(area, 1);
    if let Some(running) = &state.running {
        let p = &running.progress;
        heading(frame, head, "Duplicates", "Esc cancels");
        let status = if running.job.cancel.is_cancelled() {
            "Cancelling..."
        } else {
            p.phase.label()
        };
        let lines = vec![
            Line::styled(status, theme::accent()),
            Line::raw(format!("Files seen    {}", text::count(p.files_seen))),
            Line::raw(format!("Candidates    {}", text::count(p.candidates))),
            Line::raw(format!(
                "Compared      {} {} ({} of at most {})",
                bar(p.bytes_done, p.bytes_total, 20),
                percent(p.bytes_done, p.bytes_total),
                text::bytes(p.bytes_done),
                text::bytes(p.bytes_total)
            )),
            Line::raw(format!("Errors        {}", text::count(p.errors))),
            Line::raw(format!("Elapsed       {}", text::duration(p.elapsed))),
            Line::styled(fit(&p.current, body.width as usize, true), theme::muted()),
        ];
        frame.render_widget(Paragraph::new(lines), body);
        return;
    }
    let Some(report) = &state.report else {
        heading(frame, head, "Duplicates", "");
        let text = if has_scan {
            format!(
                "Press Enter to look for files with identical content. Files under {} are ignored \
                 (change this in Settings). Candidates are read in full, which can take a while. \
                 This program never deletes files.",
                text::bytes(min_size)
            )
        } else {
            "Scan a drive or folder first, then look for duplicates here.".into()
        };
        message(frame, body, &text);
        return;
    };
    let partial = if report.status == Status::Completed {
        String::new()
    } else {
        format!("  {}", report.status.label())
    };
    heading(
        frame,
        head,
        "Duplicates",
        &format!(
            "{} wasted in {}  {}{partial}",
            text::bytes(report.wasted()),
            counted(report.groups.len() as u64, "group", "groups"),
            position(state.list.selected, state.rows.len())
        ),
    );
    let mut note = format!("Files of at least {}", text::bytes(report.min_size));
    if report.cloud_skipped > 0 {
        note += &format!(
            ", {} skipped",
            counted(
                report.cloud_skipped,
                "online-only file",
                "online-only files"
            )
        );
    }
    if report.errors.total() > 0 {
        note += &format!(
            ", {} (see Errors)",
            counted(report.errors.total(), "error", "errors")
        );
    }
    if state.rows.is_empty() {
        message(frame, body, &format!("No duplicates found. {note}."));
        return;
    }
    let (rows, expanded) = (&state.rows, &state.expanded);
    table::draw(
        frame,
        body,
        &[
            table::right("Wasted", 10),
            table::right("Copies", 7),
            table::right("Each", 10),
            table::left("Files", Constraint::Min(10)),
        ],
        Some(&mut state.list),
        rows.len(),
        |i| match rows[i] {
            Row::Group(g) => {
                let group = &report.groups[g];
                let sign = if expanded.contains(&g) { '-' } else { '+' };
                vec![
                    cell(text::bytes(group.wasted())).style(theme::accent()),
                    cell(text::count(group.files.len() as u64)),
                    cell(text::bytes(group.size)),
                    cell(format!(
                        "[{sign}] {}",
                        group.files.first().map_or(String::new(), |f| {
                            let name = f.path.file_name().unwrap_or_default();
                            text::sanitize(&name.to_string_lossy())
                        })
                    )),
                ]
            }
            Row::File(g, f) => vec![
                cell(""),
                cell(""),
                cell(""),
                cell(text::path(&report.groups[g].files[f].path)).keep_end(),
            ],
            Row::Link(g, f, l) => vec![
                cell(""),
                cell(""),
                cell("hard link").style(theme::muted()),
                cell(text::path(&report.groups[g].files[f].hard_links[l]))
                    .style(theme::muted())
                    .keep_end(),
            ],
        },
    );
    let line = match rows.get(state.list.selected) {
        Some(&Row::Group(g)) => format!("{note}  blake3 {}", report.groups[g].hash),
        Some(&Row::File(g, f)) => text::path(&report.groups[g].files[f].path),
        Some(&Row::Link(g, f, l)) => text::path(&report.groups[g].files[f].hard_links[l]),
        None => note,
    };
    frame.render_widget(
        Line::styled(
            fit(
                &line,
                detail.width as usize,
                !matches!(rows.get(state.list.selected), Some(Row::Group(_))),
            ),
            theme::muted(),
        ),
        detail,
    );
}
