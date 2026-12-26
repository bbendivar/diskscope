//! Single-line text input.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};

use super::table::width;
use crate::ui::theme;

#[derive(Debug, Default)]
pub struct TextInput {
    chars: Vec<char>,
    cursor: usize,
}

impl TextInput {
    pub fn new(text: &str) -> Self {
        let chars: Vec<char> = text.chars().collect();
        Self {
            cursor: chars.len(),
            chars,
        }
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    /// Returns true if the text changed.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        match key.code {
            KeyCode::Char(c) => {
                // AltGr arrives as Ctrl+Alt; plain Ctrl or Alt is a shortcut.
                let command = KeyModifiers::CONTROL | KeyModifiers::ALT;
                let held = key.modifiers & command;
                if (!held.is_empty() && held != command) || c.is_control() {
                    return false;
                }
                self.chars.insert(self.cursor, c);
                self.cursor += 1;
                return true;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.chars.remove(self.cursor);
                return true;
            }
            KeyCode::Delete if self.cursor < self.chars.len() => {
                self.chars.remove(self.cursor);
                return true;
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.chars.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.chars.len(),
            _ => {}
        }
        false
    }

    pub fn draw(&self, frame: &mut Frame, area: Rect, label: &str) {
        if area.is_empty() {
            return;
        }
        let label = format!("{label}: ");
        let room = (area.width as usize).saturating_sub(width(&label) + 1);
        // Scroll so that the cursor stays visible.
        let mut start = self.cursor;
        let mut before = 0;
        while start > 0 {
            let w = width(self.chars[start - 1].encode_utf8(&mut [0; 4]));
            if before + w > room {
                break;
            }
            before += w;
            start -= 1;
        }
        let shown: String = self.chars[start..].iter().collect();
        let x = area.x as usize + width(&label) + before;
        frame.render_widget(
            Line::from(vec![
                Span::styled(label, theme::title()),
                Span::raw(crate::text::sanitize(&shown)),
            ]),
            area,
        );
        if x < area.right() as usize {
            frame.set_cursor_position(Position::new(x as u16, area.y));
        }
    }
}
