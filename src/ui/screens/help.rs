use ratatui::Frame;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::ui::layout::popup;
use crate::ui::theme;

const KEYS: [(&str, &str); 21] = [
    ("F1", "This help"),
    ("F2", "Choose a drive or folder"),
    ("F3 or /", "Search files, or folders elsewhere"),
    ("F5", "Scan, or scan again"),
    ("F6", "Export a report"),
    ("Esc", "Cancel the scan, or go back"),
    ("Tab, 1-8", "Switch screen"),
    ("Arrows, PgUp/PgDn", "Move"),
    ("Home/End", "First or last row"),
    ("q, Ctrl+C", "Quit"),
    ("", ""),
    ("Folders", ""),
    ("Enter, Right", "Open folder"),
    ("Backspace, Left", "Go up"),
    ("S", "Sort by size, files, name"),
    ("Files", ""),
    ("S", "Sort by size, name, extension"),
    ("M", "Set minimum size"),
    ("Duplicates", ""),
    ("Enter", "Start, or open a group"),
    ("R", "Search again"),
];

pub const LINES: usize = KEYS.len();

/// `scroll` is clamped to what the popup can show.
pub fn draw(frame: &mut Frame, scroll: &mut u16) {
    let area = popup(
        frame,
        58,
        LINES as u16 + 2,
        " Help (Esc closes, Up/Down scroll) ",
    );
    *scroll = (*scroll).min((LINES as u16).saturating_sub(area.height));
    let lines: Vec<Line> = KEYS
        .iter()
        .map(|(key, what)| {
            if what.is_empty() {
                Line::styled(*key, theme::title())
            } else {
                Line::from(vec![
                    Span::styled(format!("  {key:<19}"), theme::accent()),
                    Span::raw(*what),
                ])
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(lines).scroll((*scroll, 0)), area);
}
