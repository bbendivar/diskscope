use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::text::Line;

use super::{counted, heading, message, position, split};
use crate::analyzer::folders::{self, FolderSort};
use crate::models::{FolderId, FolderTree, ScanResult};
use crate::text;
use crate::ui::theme;
use crate::ui::widgets::bar::{bar, percent};
use crate::ui::widgets::table::{self, Cell, Column, ListState, cell, fit};

/// Matches listed by the folder search.
pub const SEARCH_LIMIT: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Folder(FolderId),
    /// The files directly inside the open folder.
    OwnFiles,
}

pub struct SearchResults {
    pub query: String,
    pub ids: Vec<FolderId>,
    /// All matches, of which `ids` holds the largest.
    pub total: usize,
    pub list: ListState,
}

pub struct FolderBrowser {
    pub current: FolderId,
    /// Rebuilt only when the folder or the sort order changes.
    pub rows: Vec<Row>,
    pub sort: FolderSort,
    pub list: ListState,
    pub search: Option<SearchResults>,
}

impl Default for FolderBrowser {
    fn default() -> Self {
        Self {
            current: FolderTree::ROOT,
            rows: Vec::new(),
            sort: FolderSort::Size,
            list: ListState::default(),
            search: None,
        }
    }
}

impl FolderBrowser {
    /// Shows folder `id`, optionally with one of its subfolders selected.
    pub fn open(&mut self, tree: &FolderTree, id: FolderId, select: Option<FolderId>) {
        self.current = id;
        let mut ids = tree.children(id).to_vec();
        // Children already come sorted by size.
        if self.sort != FolderSort::Size {
            folders::sort(tree, &mut ids, self.sort);
        }
        self.rows = ids.into_iter().map(Row::Folder).collect();
        let me = tree.get(id);
        if me.own_files > 0 {
            let at = match self.sort {
                FolderSort::Size => self.rows.partition_point(
                    |r| matches!(r, Row::Folder(f) if tree.get(*f).bytes >= me.own_bytes),
                ),
                FolderSort::Files => self.rows.partition_point(
                    |r| matches!(r, Row::Folder(f) if tree.get(*f).files >= me.own_files),
                ),
                FolderSort::Name => self.rows.len(),
            };
            self.rows.insert(at, Row::OwnFiles);
        }
        let selected = select
            .and_then(|s| self.rows.iter().position(|r| *r == Row::Folder(s)))
            .unwrap_or(0);
        self.list = ListState::at(selected);
    }

    pub fn enter(&mut self, tree: &FolderTree) {
        if let Some(search) = &self.search {
            if let Some(&id) = search.ids.get(search.list.selected) {
                self.search = None;
                self.open(tree, id, None);
            }
        } else if let Some(&Row::Folder(id)) = self.rows.get(self.list.selected) {
            self.open(tree, id, None);
        }
    }

    pub fn up(&mut self, tree: &FolderTree) {
        if self.search.take().is_none()
            && let Some(parent) = tree.parent(self.current)
        {
            self.open(tree, parent, Some(self.current));
        }
    }

    pub fn next_sort(&mut self, tree: &FolderTree) {
        self.sort = match self.sort {
            FolderSort::Size => FolderSort::Files,
            FolderSort::Files => FolderSort::Name,
            FolderSort::Name => FolderSort::Size,
        };
        self.open(tree, self.current, None);
    }
}

fn columns(name: &'static str) -> [Column; 6] {
    [
        table::left(name, Constraint::Min(12)),
        table::right("Size", 10),
        table::left("Share", Constraint::Max(12)),
        table::right("", 6),
        table::right("Files", 10),
        table::right("Folders", 8),
    ]
}

pub fn draw(frame: &mut Frame, area: Rect, scan: &ScanResult, state: &mut FolderBrowser) {
    let tree = &scan.tree;
    let [head, body, detail] = split(area, 1);
    let row = |id: FolderId, name: String, whole: u64| -> Vec<Cell> {
        let f = tree.get(id);
        let name = if f.unreadable {
            format!("! {name} (incomplete)")
        } else {
            name
        };
        vec![
            cell(name),
            cell(text::bytes(f.bytes)),
            cell(bar(f.bytes, whole, 12)).style(theme::accent()),
            cell(percent(f.bytes, whole)),
            cell(text::count(f.files)),
            cell(text::count(f.folders)),
        ]
    };

    if let Some(search) = &mut state.search {
        let shown = if search.total > search.ids.len() {
            format!(", largest {} listed", text::count(search.ids.len() as u64))
        } else {
            String::new()
        };
        heading(
            frame,
            head,
            "Folder Search",
            &format!(
                "\"{}\": {}{shown}  {}",
                text::sanitize(&search.query),
                counted(search.total as u64, "match", "matches"),
                position(search.list.selected, search.ids.len())
            ),
        );
        if search.ids.is_empty() {
            message(frame, body, "No folder name contains this text.");
            return;
        }
        let whole = tree.get(FolderTree::ROOT).bytes;
        let ids = &search.ids;
        table::draw(
            frame,
            body,
            &columns("Path"),
            Some(&mut search.list),
            ids.len(),
            |i| {
                let mut cells = row(ids[i], text::path(&tree.path(ids[i])), whole);
                let path = cells.remove(0).keep_end();
                cells.insert(0, path);
                cells
            },
        );
        if let Some(&id) = ids.get(search.list.selected) {
            detail_path(frame, detail, &text::path(&tree.path(id)));
        }
        return;
    }

    let me = tree.get(state.current);
    let sort = match state.sort {
        FolderSort::Size => "size",
        FolderSort::Files => "files",
        FolderSort::Name => "name",
    };
    heading(
        frame,
        head,
        "Folder Analysis",
        &format!(
            "{} in {}, sorted by {sort}  {}",
            text::bytes(me.bytes),
            counted(me.files, "file", "files"),
            position(state.list.selected, state.rows.len())
        ),
    );
    if state.rows.is_empty() {
        message(
            frame,
            body,
            if me.unreadable {
                "This folder could not be read. See the Errors screen."
            } else {
                "This folder is empty."
            },
        );
    } else {
        let rows = &state.rows;
        table::draw(
            frame,
            body,
            &columns("Name"),
            Some(&mut state.list),
            rows.len(),
            |i| match rows[i] {
                Row::Folder(id) => row(
                    id,
                    text::sanitize(&tree.get(id).name.to_string_lossy()),
                    me.bytes,
                ),
                Row::OwnFiles => vec![
                    cell("(files in this folder)").style(theme::muted()),
                    cell(text::bytes(me.own_bytes)),
                    cell(bar(me.own_bytes, me.bytes, 12)).style(theme::accent()),
                    cell(percent(me.own_bytes, me.bytes)),
                    cell(text::count(me.own_files)),
                    cell("-"),
                ],
            },
        );
    }
    detail_path(frame, detail, &text::path(&tree.path(state.current)));
}

fn detail_path(frame: &mut Frame, area: Rect, path: &str) {
    frame.render_widget(
        Line::styled(fit(path, area.width as usize, true), theme::accent()),
        area,
    );
}
