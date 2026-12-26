pub mod dashboard;
pub mod drives;
pub mod duplicates;
pub mod errors;
pub mod export;
pub mod extensions;
pub mod folder_browser;
pub mod help;
pub mod large_files;
pub mod settings;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Wrap};

use super::theme;

/// Section heading in the `[Name]` style, followed by a muted remark.
fn heading(frame: &mut Frame, area: Rect, name: &str, remark: &str) {
    frame.render_widget(
        Line::from(vec![
            ratatui::text::Span::styled(format!("[{name}]"), theme::title()),
            ratatui::text::Span::styled(format!("  {remark}"), theme::muted()),
        ]),
        area,
    );
}

fn message(frame: &mut Frame, area: Rect, text: &str) {
    frame.render_widget(
        Paragraph::new(text)
            .style(theme::muted())
            .wrap(Wrap { trim: true }),
        area,
    );
}

/// Heading line, table, and `detail` lines at the bottom.
fn split(area: Rect, detail: u16) -> [Rect; 3] {
    Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(detail),
    ])
    .areas(area)
}

/// "1 match", "2 matches".
fn counted(n: u64, one: &str, many: &str) -> String {
    format!(
        "{} {}",
        crate::text::count(n),
        if n == 1 { one } else { many }
    )
}

/// "3/120", or "0/0" for an empty list.
fn position(selected: usize, len: usize) -> String {
    let at = if len == 0 { 0 } else { selected + 1 };
    format!(
        "{}/{}",
        crate::text::count(at as u64),
        crate::text::count(len as u64)
    )
}
