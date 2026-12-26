use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};

use super::{heading, message, split};
use crate::config::Config;
use crate::text;
use crate::ui::theme;
use crate::ui::widgets::table::{self, ListState, cell};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Threads,
    TopFiles,
    DuplicateMinSize,
    ExportDir,
}

impl Setting {
    pub const ALL: [Self; 4] = [
        Self::Threads,
        Self::TopFiles,
        Self::DuplicateMinSize,
        Self::ExportDir,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Threads => "Worker threads",
            Self::TopFiles => "Largest files kept",
            Self::DuplicateMinSize => "Duplicate minimum size",
            Self::ExportDir => "Export folder",
        }
    }

    fn help(self) -> &'static str {
        match self {
            Self::Threads => "1 to 64, or 0 for automatic. Used by the next scan.",
            Self::TopFiles => "1 to 100,000. More files use more memory. Used by the next scan.",
            Self::DuplicateMinSize => "Smaller files are ignored. Examples: 500KB, 1MB, 2GB.",
            Self::ExportDir => "Reports are written here. Empty means the current folder.",
        }
    }

    /// Editable text of the current value.
    pub fn value(self, config: &Config) -> String {
        match self {
            Self::Threads => config.threads.to_string(),
            Self::TopFiles => config.top_files.to_string(),
            Self::DuplicateMinSize => {
                // Use a unit only if that loses nothing.
                let n = config.duplicate_min_size;
                match [(1 << 30, "GB"), (1 << 20, "MB"), (1 << 10, "KB")]
                    .into_iter()
                    .find(|(unit, _)| n > 0 && n.is_multiple_of(*unit))
                {
                    Some((unit, name)) => format!("{}{name}", n / unit),
                    None => n.to_string(),
                }
            }
            Self::ExportDir => config
                .export_dir
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }

    pub fn apply(self, input: &str, config: &mut Config) -> Result<(), String> {
        let input = input.trim().trim_matches('"');
        let number = |min: usize, max: usize| match input.parse::<usize>() {
            Ok(n) if (min..=max).contains(&n) => Ok(n),
            _ => Err(format!("enter a whole number from {min} to {max}")),
        };
        match self {
            Self::Threads => config.threads = number(0, 64)?,
            Self::TopFiles => config.top_files = number(1, 100_000)?,
            Self::DuplicateMinSize => config.duplicate_min_size = text::parse_size(input)?,
            Self::ExportDir => config.export_dir = (!input.is_empty()).then(|| input.into()),
        }
        Ok(())
    }
}

pub fn draw(frame: &mut Frame, area: Rect, config: &Config, unsaved: bool, list: &mut ListState) {
    let [head, body, detail] = split(area, 2);
    heading(
        frame,
        head,
        "Settings",
        if unsaved {
            "changed but not saved, S saves"
        } else {
            "Enter edits, S saves"
        },
    );
    table::draw(
        frame,
        body,
        &[
            table::left("Setting", Constraint::Length(24)),
            table::left("Value", Constraint::Min(10)),
        ],
        Some(list),
        Setting::ALL.len(),
        |i| {
            let setting = Setting::ALL[i];
            let value = match setting {
                Setting::Threads if config.threads == 0 => {
                    format!("automatic ({})", config.effective_threads())
                }
                Setting::ExportDir if config.export_dir.is_none() => "current folder".into(),
                _ => text::sanitize(&setting.value(config)),
            };
            vec![
                cell(setting.label()),
                cell(value).style(theme::accent()).keep_end(),
            ]
        },
    );
    if let Some(setting) = Setting::ALL.get(list.selected) {
        message(frame, detail, setting.help());
    }
}
