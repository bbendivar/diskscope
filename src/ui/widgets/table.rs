//! Scrollable table that only builds the rows on screen.

use std::ops::Range;

use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::ui::theme;

/// Selection and scroll position.
#[derive(Debug, Default)]
pub struct ListState {
    pub selected: usize,
    offset: usize,
    page: usize,
}

impl ListState {
    pub fn at(selected: usize) -> Self {
        Self {
            selected,
            ..Self::default()
        }
    }

    /// Moves the selection. Returns false if the key is not a movement key.
    pub fn handle_key(&mut self, key: KeyCode, len: usize) -> bool {
        let last = len.saturating_sub(1);
        let page = self.page.max(1);
        self.selected = match key {
            KeyCode::Up => self.selected.saturating_sub(1),
            KeyCode::Down => self.selected + 1,
            KeyCode::PageUp => self.selected.saturating_sub(page),
            KeyCode::PageDown => self.selected + page,
            KeyCode::Home => 0,
            KeyCode::End => last,
            _ => return false,
        }
        .min(last);
        true
    }

    /// Rows to show in `height` lines, keeping the selection visible.
    fn window(&mut self, len: usize, height: usize) -> Range<usize> {
        self.page = height;
        self.selected = self.selected.min(len.saturating_sub(1));
        if height == 0 {
            return 0..0;
        }
        self.offset = self
            .offset
            .min(self.selected)
            .max((self.selected + 1).saturating_sub(height))
            .min(len.saturating_sub(height));
        self.offset..(self.offset + height).min(len)
    }
}

pub struct Column {
    title: &'static str,
    width: Constraint,
    right: bool,
}

pub fn left(title: &'static str, width: Constraint) -> Column {
    Column {
        title,
        width,
        right: false,
    }
}

pub fn right(title: &'static str, width: u16) -> Column {
    Column {
        title,
        width: Constraint::Length(width),
        right: true,
    }
}

pub struct Cell {
    text: String,
    style: Style,
    keep_end: bool,
}

pub fn cell(text: impl Into<String>) -> Cell {
    Cell {
        text: text.into(),
        style: Style::new(),
        keep_end: false,
    }
}

impl Cell {
    pub fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }

    /// When too long, cut the start: the end of a path says more.
    pub fn keep_end(mut self) -> Self {
        self.keep_end = true;
        self
    }
}

pub fn width(s: &str) -> usize {
    Span::raw(s).width()
}

/// Shortens `s` to `max` terminal columns, marking the cut with `…`.
pub fn fit(s: &str, max: usize, keep_end: bool) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let mut room = max - 1;
    let mut take = |c: &char| {
        let w = width(c.encode_utf8(&mut [0; 4]));
        let ok = w <= room;
        if ok {
            room -= w;
        }
        ok
    };
    if keep_end {
        let mut tail: Vec<char> = s.chars().rev().take_while(&mut take).collect();
        tail.push('…');
        tail.iter().rev().collect()
    } else {
        let mut head: String = s.chars().take_while(&mut take).collect();
        head.push('…');
        head
    }
}

/// Draws a header and the visible rows. Without `list` nothing is selectable
/// and rows start at the top.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    columns: &[Column],
    list: Option<&mut ListState>,
    len: usize,
    row: impl Fn(usize) -> Vec<Cell>,
) {
    let area = area.intersection(frame.area());
    if area.is_empty() {
        return;
    }
    let height = area.height as usize - 1;
    let (rows, selected) = match list {
        Some(list) => (list.window(len, height), Some(list.selected)),
        None => (0..len.min(height), None),
    };
    // Two columns on the left hold the selection marker.
    let line = Rect { height: 1, ..area };
    let inner = Rect {
        x: area.x + area.width.min(2),
        width: area.width.saturating_sub(2),
        ..line
    };
    let slots = Layout::horizontal(columns.iter().map(|c| c.width))
        .spacing(1)
        .split(inner);
    let alignment = |c: &Column| {
        if c.right {
            Alignment::Right
        } else {
            Alignment::Left
        }
    };
    for (column, slot) in columns.iter().zip(slots.iter()) {
        frame.render_widget(
            Line::styled(column.title, theme::muted()).alignment(alignment(column)),
            *slot,
        );
    }
    for (i, index) in rows.enumerate() {
        let y = area.y + 1 + i as u16;
        if selected == Some(index) {
            let line = Rect { y, ..line };
            frame.buffer_mut().set_style(line, theme::selected());
            frame.render_widget(Line::styled("▶", theme::title()), line);
        }
        for ((column, slot), cell) in columns.iter().zip(slots.iter()).zip(row(index)) {
            let text = fit(&cell.text, slot.width as usize, cell.keep_end);
            frame.render_widget(
                Line::styled(text, cell.style).alignment(alignment(column)),
                Rect { y, ..*slot },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_text() {
        assert_eq!(fit("abcdef", 6, false), "abcdef");
        assert_eq!(fit("abcdef", 4, false), "abc…");
        assert_eq!(fit("abcdef", 4, true), "…def");
        assert_eq!(fit("日本語", 4, false), "日…");
        assert_eq!(fit("abc", 0, true), "");
    }

    #[test]
    fn selection_stays_in_window() {
        let mut list = ListState::default();
        assert_eq!(list.window(100, 10), 0..10);
        list.handle_key(KeyCode::PageDown, 100);
        assert_eq!(list.window(100, 10), 1..11);
        list.handle_key(KeyCode::End, 100);
        assert_eq!(list.window(100, 10), 90..100);
        assert_eq!(list.window(3, 10), 0..3);
        assert_eq!(list.selected, 2);
        assert_eq!(list.window(3, 0), 0..0);
        assert_eq!(list.window(0, 5), 0..0);
        assert!(!list.handle_key(KeyCode::Enter, 3));
    }
}
