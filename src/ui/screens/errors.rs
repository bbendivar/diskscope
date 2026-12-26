use std::collections::BTreeMap;

use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::widgets::{Paragraph, Wrap};

use super::{heading, message, position, split};
use crate::errors::{ErrorLog, ErrorRecord};
use crate::text;
use crate::ui::theme;
use crate::ui::widgets::table::{self, ListState, cell};

fn record<'a>(logs: &[&'a ErrorLog], mut i: usize) -> Option<&'a ErrorRecord> {
    for log in logs {
        if let Some(r) = log.records.get(i) {
            return Some(r);
        }
        i -= log.records.len();
    }
    None
}

pub fn len(logs: &[&ErrorLog]) -> usize {
    logs.iter().map(|l| l.records.len()).sum()
}

/// `logs` are those of the scan and of the duplicate search.
pub fn draw(frame: &mut Frame, area: Rect, logs: &[&ErrorLog], list: &mut ListState) {
    let total: u64 = logs.iter().map(|l| l.total()).sum();
    let mut counts = BTreeMap::new();
    for log in logs {
        for (kind, n) in &log.counts {
            *counts.entry(*kind).or_insert(0) += n;
        }
    }
    let [head, rest, detail] = split(area, 2);
    let len = len(logs);
    let kept = if (len as u64) < total {
        format!(" ({} with details)", text::count(len as u64))
    } else {
        String::new()
    };
    heading(
        frame,
        head,
        "Errors",
        &format!(
            "{} in total{kept}  {}",
            text::count(total),
            position(list.selected, len)
        ),
    );
    if total == 0 {
        message(frame, rest, "Everything could be read.");
        return;
    }
    let [summary, body, _] = split(rest, 0);
    let text: Vec<String> = counts
        .iter()
        .map(|(kind, n)| format!("{}: {}", kind.label(), text::count(*n)))
        .collect();
    message(frame, summary, &text.join("   "));
    table::draw(
        frame,
        body,
        &[
            table::left("Kind", Constraint::Length(16)),
            table::left("Path", Constraint::Min(10)),
        ],
        Some(list),
        len,
        |i| {
            record(logs, i).map_or(Vec::new(), |r| {
                vec![
                    cell(r.kind.label()).style(theme::warning()),
                    cell(text::path(&r.path)).keep_end(),
                ]
            })
        },
    );
    if let Some(r) = record(logs, list.selected) {
        frame.render_widget(
            Paragraph::new(format!(
                "{}\n{}",
                text::sanitize(&r.message),
                text::path(&r.path)
            ))
            .style(theme::muted())
            .wrap(Wrap { trim: true }),
            detail,
        );
    }
}
