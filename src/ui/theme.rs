//! Colors and text styles.

use ratatui::style::{Color, Modifier, Style};

pub const ACCENT: Color = Color::Rgb(0x00, 0xff, 0x9c);
pub const BACKGROUND: Color = Color::Rgb(0x0c, 0x10, 0x14);
const TEXT: Color = Color::Rgb(0xd5, 0xdb, 0xe1);
const MUTED: Color = Color::Rgb(0x84, 0x8d, 0x97);
const WARNING: Color = Color::Rgb(0xff, 0xc1, 0x4d);
const SELECTION: Color = Color::Rgb(0x1b, 0x33, 0x2b);

pub fn base() -> Style {
    Style::new().fg(TEXT).bg(BACKGROUND)
}

pub fn accent() -> Style {
    Style::new().fg(ACCENT)
}

pub fn title() -> Style {
    accent().add_modifier(Modifier::BOLD)
}

pub fn muted() -> Style {
    Style::new().fg(MUTED)
}

pub fn warning() -> Style {
    Style::new().fg(WARNING)
}

pub fn selected() -> Style {
    Style::new().bg(SELECTION).add_modifier(Modifier::BOLD)
}
