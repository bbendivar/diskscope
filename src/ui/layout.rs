//! Window frame around the screens: title, status, tabs and key hints.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};

use super::app::{App, Modal, Screen};
use super::screens::{self, dashboard::Source};
use super::theme;
use super::widgets::table::{fit, width};
use crate::text;

const MIN_WIDTH: u16 = 60;
const MIN_HEIGHT: u16 = 16;

pub fn draw(app: &mut App, frame: &mut Frame) {
    let area = frame.area();
    frame.buffer_mut().set_style(area, theme::base());
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        frame.render_widget(
            Paragraph::new(format!(
                "Terminal too small. DiskScope needs {MIN_WIDTH}x{MIN_HEIGHT}."
            ))
            .wrap(Wrap { trim: true }),
            area,
        );
        return;
    }
    let [title, rule, status, tab_bar, _, body, notice, hint, keys] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(u16::from(area.height > 18)),
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);

    frame.render_widget(Line::styled("DISKSCOPE", theme::title()), title);
    frame.render_widget(
        Line::styled(concat!("v", env!("CARGO_PKG_VERSION")), theme::muted()).right_aligned(),
        title,
    );
    frame.render_widget(
        Line::styled("─".repeat(rule.width as usize), theme::muted()),
        rule,
    );
    draw_status(app, frame, status);
    draw_tabs(app.screen, frame, tab_bar);
    draw_body(app, frame, body);

    if let Some(input) = &app.input {
        input.text.draw(frame, notice, input.label());
    } else if let Some(notice_text) = &app.notice {
        frame.render_widget(
            Line::styled(
                fit(&format!("* {notice_text}"), notice.width as usize, false),
                theme::warning(),
            ),
            notice,
        );
    }
    let hint_text = if app.input.is_some() {
        "Enter confirms  Esc cancels"
    } else {
        app.screen.hint()
    };
    frame.render_widget(Line::styled(hint_text, theme::muted()), hint);
    draw_keys(frame, keys);

    match &mut app.modal {
        Some(Modal::Help { scroll }) => screens::help::draw(frame, scroll),
        Some(Modal::Export(dialog)) => {
            if let Some(scan) = &app.result {
                screens::export::draw(frame, dialog, scan, app.duplicates.report.is_some());
            }
        }
        None => {}
    }
}

fn draw_status(app: &App, frame: &mut Frame, area: Rect) {
    let status = app.status_text();
    let status_width = (width(&status) + 13) as u16;
    let [left, right] =
        Layout::horizontal([Constraint::Min(0), Constraint::Length(status_width)]).areas(area);
    let root = app
        .root
        .as_deref()
        .map_or_else(|| "none (press F2)".to_string(), text::path);
    let room = (left.width as usize).saturating_sub(11);
    frame.render_widget(
        Line::from(vec![
            Span::styled("Selected: ", theme::muted()),
            Span::raw(fit(&root, room, true)),
        ]),
        left,
    );
    let style = if app.is_partial() {
        theme::warning()
    } else {
        theme::title()
    };
    frame.render_widget(
        Line::from(vec![
            Span::styled("Scan Status: ", theme::muted()),
            Span::styled(status, style),
        ])
        .right_aligned(),
        right,
    );
}

fn draw_tabs(current: Screen, frame: &mut Frame, area: Rect) {
    // Full names, then short names, then numbers only.
    let line = |name: &dyn Fn(Screen) -> &'static str| {
        let mut spans = Vec::new();
        for (i, screen) in Screen::ALL.into_iter().enumerate() {
            let n = i + 1;
            spans.push(if screen == current {
                Span::styled(format!("[{n} {}]", screen.title()), theme::title())
            } else {
                Span::styled(
                    format!(" {n} {}", name(screen)).trim_end().to_string(),
                    theme::muted(),
                )
            });
        }
        Line::from(spans)
    };
    let short = |screen: Screen| match screen {
        Screen::Extensions => "Types",
        Screen::Duplicates => "Dupes",
        other => other.title(),
    };
    let candidates = [line(&Screen::title), line(&short), line(&|_| "")];
    if let Some(line) = candidates
        .into_iter()
        .find(|l| l.width() <= area.width as usize)
    {
        frame.render_widget(line, area);
    }
}

fn draw_keys(frame: &mut Frame, area: Rect) {
    let keys = [
        ("F1", "Help"),
        ("F2", "Drives"),
        ("F3", "Search"),
        ("F5", "Scan"),
        ("F6", "Export"),
        ("ESC", "Back"),
        ("Q", "Quit"),
    ];
    let separator = if area.width >= 80 { " | " } else { " " };
    let mut spans = Vec::new();
    // "Quit" does not fit the narrowest supported window; Help mentions it.
    let shown = if area.width >= 62 {
        keys.len()
    } else {
        keys.len() - 1
    };
    for (i, (key, what)) in keys.into_iter().take(shown).enumerate() {
        if i > 0 {
            spans.push(Span::styled(separator, theme::muted()));
        }
        spans.push(Span::styled(key, theme::title()));
        spans.push(Span::raw(format!(" {what}")));
    }
    frame.render_widget(Line::from(spans), area);
}

fn draw_body(app: &mut App, frame: &mut Frame, area: Rect) {
    match app.screen {
        Screen::Drives => {
            let loading = app.drives_loading();
            return screens::drives::draw(frame, area, &app.drives, loading, &mut app.drive_list);
        }
        Screen::Settings => {
            return screens::settings::draw(
                frame,
                area,
                &app.config,
                app.config_unsaved,
                &mut app.setting_list,
            );
        }
        Screen::Dashboard => {
            let source = match (&app.scan, &app.result) {
                (Some(scan), _) => Source::Running(&scan.progress),
                (None, Some(result)) => Source::Done(result),
                (None, None) => Source::Empty,
            };
            return screens::dashboard::draw(frame, area, source, app.space);
        }
        Screen::Duplicates => {
            return screens::duplicates::draw(
                frame,
                area,
                &mut app.duplicates,
                app.config.duplicate_min_size,
                app.result.is_some(),
            );
        }
        _ => {}
    }
    let Some(scan) = &app.result else {
        let text = if app.scan.is_some() {
            "Scanning. Results appear here when the scan ends or is cancelled."
        } else {
            "No scan yet. Press F2 to choose a drive or folder."
        };
        frame.render_widget(
            Paragraph::new(text)
                .style(theme::muted())
                .wrap(Wrap { trim: true }),
            area,
        );
        return;
    };
    match app.screen {
        Screen::Folders => screens::folder_browser::draw(frame, area, scan, &mut app.folders),
        Screen::Files => screens::large_files::draw(frame, area, scan, &mut app.files),
        Screen::Extensions => screens::extensions::draw(frame, area, scan, &mut app.extension_list),
        Screen::Errors => {
            let mut logs = vec![&scan.errors];
            logs.extend(app.duplicates.report.as_ref().map(|r| &r.errors));
            screens::errors::draw(frame, area, &logs, &mut app.error_list);
        }
        _ => {}
    }
}

/// Clears a centered box and returns its inside.
pub fn popup(frame: &mut Frame, width: u16, height: u16, title: &str) -> Rect {
    let area = frame.area();
    // Leave the title and the key bar visible.
    let width = width.min(area.width);
    let height = height.min(area.height.saturating_sub(2));
    let rect = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    };
    let block = Block::bordered()
        .title(title)
        .title_style(theme::title())
        .border_style(theme::accent())
        .style(theme::base());
    let inner = block.inner(rect);
    frame.render_widget(Clear, rect);
    frame.render_widget(block, rect);
    inner
}
