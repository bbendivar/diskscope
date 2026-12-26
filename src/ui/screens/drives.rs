use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};

use super::{heading, message, split};
use crate::filesystem::drives::Drive;
use crate::text;
use crate::ui::theme;
use crate::ui::widgets::bar::{bar, percent};
use crate::ui::widgets::table::{self, ListState, cell};

pub fn draw(frame: &mut Frame, area: Rect, drives: &[Drive], loading: bool, list: &mut ListState) {
    let [head, body, _] = split(area, 0);
    heading(
        frame,
        head,
        "Drives",
        if loading {
            "looking for drives..."
        } else {
            "Enter scans the drive, P types a folder path"
        },
    );
    if drives.is_empty() {
        if !loading {
            message(frame, body, "No drives found. Press P to type a path.");
        }
        return;
    }
    table::draw(
        frame,
        body,
        &[
            table::left("Drive", Constraint::Length(6)),
            table::left("Label", Constraint::Min(6)),
            table::left("Type", Constraint::Length(9)),
            table::right("Used", 9),
            table::right("Total", 9),
            table::left("Usage", Constraint::Max(12)),
            table::right("", 6),
        ],
        Some(list),
        drives.len(),
        |i| {
            let d = &drives[i];
            let mut row = vec![
                cell(text::path(&d.root)),
                cell(text::sanitize(&d.label)),
                cell(d.kind.label()).style(theme::muted()),
            ];
            match d.space {
                Some(s) => row.extend([
                    cell(text::bytes(s.used())),
                    cell(text::bytes(s.total)),
                    cell(bar(s.used(), s.total, 12)).style(theme::accent()),
                    cell(percent(s.used(), s.total)),
                ]),
                None => row.push(cell("not ready").style(theme::muted())),
            }
            row
        },
    );
}
