use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};

use super::{heading, message, position, split};
use crate::models::ScanResult;
use crate::text;
use crate::ui::theme;
use crate::ui::widgets::bar::{bar, percent};
use crate::ui::widgets::table::{self, ListState, cell};

pub fn draw(frame: &mut Frame, area: Rect, scan: &ScanResult, list: &mut ListState) {
    let [head, body, _] = split(area, 0);
    let stats = &scan.extensions;
    heading(
        frame,
        head,
        "Extensions",
        &format!("largest first  {}", position(list.selected, stats.len())),
    );
    if stats.is_empty() {
        message(frame, body, "No files were found.");
        return;
    }
    table::draw(
        frame,
        body,
        &[
            table::left("Extension", Constraint::Min(12)),
            table::right("Size", 10),
            table::left("Share", Constraint::Max(20)),
            table::right("", 6),
            table::right("Files", 12),
        ],
        Some(list),
        stats.len(),
        |i| {
            let e = &stats[i];
            vec![
                cell(text::sanitize(&e.extension)),
                cell(text::bytes(e.bytes)),
                cell(bar(e.bytes, scan.totals.bytes, 20)).style(theme::accent()),
                cell(percent(e.bytes, scan.totals.bytes)),
                cell(text::count(e.files)),
            ]
        },
    );
}
