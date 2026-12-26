use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::widgets::{Paragraph, Wrap};

use super::{heading, message, position, split};
use crate::analyzer::large_files::{self, FileSort};
use crate::models::ScanResult;
use crate::text;
use crate::ui::theme;
use crate::ui::widgets::table::{self, ListState, cell};

pub struct LargeFiles {
    /// Indices into `ScanResult::largest`, updated when a filter changes.
    pub rows: Vec<usize>,
    pub sort: FileSort,
    pub query: String,
    pub min_size: u64,
    pub list: ListState,
}

impl Default for LargeFiles {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            sort: FileSort::Size,
            query: String::new(),
            min_size: 0,
            list: ListState::default(),
        }
    }
}

impl LargeFiles {
    pub fn update(&mut self, scan: &ScanResult) {
        self.rows = large_files::select(&scan.largest, &self.query, self.min_size, self.sort);
        self.list = ListState::default();
    }

    pub fn next_sort(&mut self, scan: &ScanResult) {
        self.sort = match self.sort {
            FileSort::Size => FileSort::Name,
            FileSort::Name => FileSort::Extension,
            FileSort::Extension => FileSort::Size,
        };
        self.update(scan);
    }
}

pub fn draw(frame: &mut Frame, area: Rect, scan: &ScanResult, state: &mut LargeFiles) {
    let [head, rest, detail] = split(area, 2);
    let [info, body, _] = split(rest, 0);
    let sort = match state.sort {
        FileSort::Size => "size",
        FileSort::Name => "name",
        FileSort::Extension => "extension",
    };
    let mut filters = String::new();
    if state.min_size > 0 {
        filters += &format!(", at least {}", text::bytes(state.min_size));
    }
    if !state.query.is_empty() {
        filters += &format!(", name contains \"{}\"", text::sanitize(&state.query));
    }
    heading(
        frame,
        head,
        "Large Files",
        &format!(
            "{}  sorted by {sort}{filters}",
            position(state.list.selected, state.rows.len())
        ),
    );
    let kept = scan.largest.len() as u64;
    message(
        frame,
        info,
        &if kept < scan.totals.files {
            format!(
                "Search and filters cover the {} largest files.",
                text::count(kept)
            )
        } else {
            "All scanned files are listed.".to_string()
        },
    );
    if state.rows.is_empty() {
        message(frame, body, "No files match.");
        return;
    }
    let rows = &state.rows;
    table::draw(
        frame,
        body,
        &[
            table::right("Size", 10),
            table::left("Name", Constraint::Fill(2)),
            table::left("Folder", Constraint::Fill(3)),
            table::left("Modified (UTC)", Constraint::Length(14)),
        ],
        Some(&mut state.list),
        rows.len(),
        |i| {
            let f = &scan.largest[rows[i]];
            let date = f.modified.map_or("unknown".into(), |t| {
                text::timestamp(t).chars().take(10).collect::<String>()
            });
            vec![
                cell(text::bytes(f.size)).style(theme::accent()),
                cell(text::sanitize(&f.name().to_string_lossy())),
                cell(f.path.parent().map(text::path).unwrap_or_default())
                    .style(theme::muted())
                    .keep_end(),
                cell(date).style(theme::muted()),
            ]
        },
    );
    if let Some(&i) = rows.get(state.list.selected) {
        frame.render_widget(
            Paragraph::new(text::path(&scan.largest[i].path))
                .style(theme::accent())
                .wrap(Wrap { trim: false }),
            detail,
        );
    }
}
