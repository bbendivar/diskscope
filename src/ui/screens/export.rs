use std::path::PathBuf;

use ratatui::Frame;
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Wrap};

use crate::export::ExportFormat;
use crate::models::{ScanResult, Status};
use crate::text;
use crate::ui::layout::popup;
use crate::ui::theme;

pub enum ExportState {
    Choosing,
    Writing,
    Done(Result<PathBuf, String>),
}

pub struct ExportDialog {
    pub format: usize,
    pub state: ExportState,
}

pub fn draw(frame: &mut Frame, dialog: &ExportDialog, scan: &ScanResult, duplicates: bool) {
    let area = popup(frame, 64, 11, " Export Report ");
    let mut lines = Vec::new();
    match &dialog.state {
        ExportState::Choosing => {
            for (i, format) in ExportFormat::ALL.iter().enumerate() {
                let what = match format {
                    ExportFormat::Json => "JSON  structured data",
                    ExportFormat::Csv => "CSV   for spreadsheets",
                    ExportFormat::Txt => "TXT   readable summary",
                };
                lines.push(if i == dialog.format {
                    Line::styled(format!("▶ {what}"), theme::title())
                } else {
                    Line::raw(format!("  {what}"))
                });
            }
            lines.push(Line::raw(""));
            lines.push(Line::raw(if duplicates {
                "Includes the duplicate search."
            } else {
                "No duplicate search to include."
            }));
            if scan.status != Status::Completed {
                lines.push(Line::styled(
                    format!("Scan was {}", scan.status.label()),
                    theme::warning(),
                ));
            }
            lines.push(Line::raw(""));
            lines.push(Line::styled(
                "Up/Down choose  Enter writes  Esc closes",
                theme::muted(),
            ));
        }
        ExportState::Writing => lines.push(Line::raw("Writing report...")),
        ExportState::Done(result) => {
            match result {
                Ok(path) => {
                    lines.push(Line::styled("Report written:", theme::accent()));
                    lines.push(Line::raw(text::path(path)));
                }
                Err(e) => {
                    lines.push(Line::styled("Export failed:", theme::warning()));
                    lines.push(Line::raw(text::sanitize(e)));
                }
            }
            lines.push(Line::styled("Esc closes", theme::muted()));
        }
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}
