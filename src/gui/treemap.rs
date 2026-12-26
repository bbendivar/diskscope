//! Map of a folder: the area of a tile shows its size, its colour the
//! top-level folder it belongs to.

use std::collections::HashMap;

use eframe::egui::{
    Align2, Color32, CursorIcon, Painter, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
    pos2, vec2,
};

use super::lang::Lang;
use super::theme::{self, RAISED, TEXT};
use super::widgets::elided;
use crate::models::{FileEntry, FolderId, FolderTree};
use crate::text;

/// Squarified layout: places `values` (largest first) in `area` so that each
/// rectangle's area is proportional to its value and shapes stay near square.
pub fn squarify(values: &[f64], area: Rect) -> Vec<Rect> {
    let total: f64 = values.iter().sum();
    let mut out = Vec::with_capacity(values.len());
    if total <= 0.0 || area.width() <= 0.0 || area.height() <= 0.0 {
        return vec![Rect::from_min_size(area.min, vec2(0.0, 0.0)); values.len()];
    }
    let scale = f64::from(area.width()) * f64::from(area.height()) / total;
    let mut free = area;
    let mut start = 0;
    while start < values.len() {
        let side = f64::from(free.width().min(free.height())).max(1e-6);
        // Worst aspect ratio of a strip holding values with this sum.
        let worst = |sum: f64, max: f64, min: f64| {
            let s2 = sum * sum;
            (side * side * max / s2).max(s2 / (side * side * min.max(1e-9)))
        };
        let first = values[start] * scale;
        let (mut end, mut sum) = (start + 1, first);
        let mut ratio = worst(sum, first, first);
        while end < values.len() {
            let v = values[end] * scale;
            let next = worst(sum + v, first, v);
            if next > ratio {
                break;
            }
            ratio = next;
            sum += v;
            end += 1;
        }
        let thickness = (sum / side) as f32;
        let wide = free.width() >= free.height();
        let mut at = if wide { free.top() } else { free.left() };
        for v in &values[start..end] {
            let length = (v * scale / f64::from(thickness).max(1e-9)) as f32;
            out.push(if wide {
                Rect::from_min_size(pos2(free.left(), at), vec2(thickness, length))
            } else {
                Rect::from_min_size(pos2(at, free.top()), vec2(length, thickness))
            });
            at += length;
        }
        if wide {
            free.min.x = (free.min.x + thickness).min(free.max.x);
        } else {
            free.min.y = (free.min.y + thickness).min(free.max.y);
        }
        start = end;
    }
    out
}

/// What a tile stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tile {
    Folder(FolderId),
    /// Index into the list of largest files.
    File(usize),
    /// Files of a folder that are not in that list.
    SmallFiles,
    SmallFolders(usize),
}

pub struct Source<'a> {
    pub tree: &'a FolderTree,
    pub files: &'a [FileEntry],
    /// Largest files by the folder they are in.
    pub files_in: &'a HashMap<FolderId, Vec<usize>>,
}

impl Source<'_> {
    /// Contents of a folder, largest first. Slivers are merged into one tile.
    fn tiles(&self, id: FolderId, limit: usize) -> Vec<(Tile, u64)> {
        let folder = self.tree.get(id);
        let floor = folder.bytes / 500;
        let children = self.tree.children(id);
        let shown = children
            .iter()
            .take(limit)
            .take_while(|&&c| self.tree.get(c).bytes > floor)
            .count();
        let mut out: Vec<_> = children[..shown]
            .iter()
            .map(|&c| (Tile::Folder(c), self.tree.get(c).bytes))
            .collect();
        let rest = children[shown..]
            .iter()
            .map(|&c| self.tree.get(c).bytes)
            .sum();
        out.push((Tile::SmallFolders(children.len() - shown), rest));
        let mut own = folder.own_bytes;
        for &i in self.files_in.get(&id).into_iter().flatten().take(limit) {
            let size = self.files[i].size;
            if size > floor {
                own = own.saturating_sub(size);
                out.push((Tile::File(i), size));
            }
        }
        out.push((Tile::SmallFiles, own));
        out.retain(|&(_, bytes)| bytes > 0);
        out.sort_by_key(|&(_, bytes)| std::cmp::Reverse(bytes));
        out
    }

    pub fn name(&self, tile: Tile, l: Lang) -> String {
        match tile {
            Tile::Folder(c) => text::sanitize(&self.tree.get(c).name.to_string_lossy()),
            Tile::File(i) => text::sanitize(&self.files[i].name().to_string_lossy()),
            Tile::SmallFiles => l.t("Other files", "Diğer dosyalar").into(),
            Tile::SmallFolders(n) => format!(
                "{} {}",
                l.count(n as u64),
                l.t("small folders", "küçük klasör")
            ),
        }
    }
}

/// Levels of folders drawn inside each other.
const MAX_DEPTH: usize = 4;

struct Map<'a> {
    source: &'a Source<'a>,
    p: &'a Painter,
    l: Lang,
    pointer: Option<Pos2>,
    selected: Option<usize>,
    /// Innermost tile below the pointer.
    hovered: Option<(Tile, u64, Rect)>,
}

impl Map<'_> {
    /// Draws the contents of folder `id`. Every top-level tile has its own
    /// hue, which everything inside it shares.
    fn draw(&mut self, area: Rect, id: FolderId, depth: usize, hue: Color32) {
        let list = self.source.tiles(id, if depth == 0 { 40 } else { 18 });
        let values: Vec<f64> = list.iter().map(|&(_, b)| b as f64).collect();
        let (font, line) = match depth {
            0 => (15.0, 21.0),
            1 => (13.0, 18.0),
            _ => (12.0, 16.0),
        };
        let mut hues = theme::SERIES.iter();
        for (&(tile, bytes), rect) in list.iter().zip(squarify(&values, area)) {
            let hue = match tile {
                _ if depth > 0 => hue,
                Tile::Folder(_) => *hues.next().unwrap_or(&theme::NEUTRAL),
                _ => theme::NEUTRAL,
            };
            let rect = rect.shrink(if depth == 0 { 2.0 } else { 1.0 });
            if rect.width() < 2.0 || rect.height() < 2.0 {
                continue;
            }
            let inside = match tile {
                Tile::Folder(c)
                    if depth + 1 < MAX_DEPTH && rect.width() > 90.0 && rect.height() > 66.0 =>
                {
                    Some(c)
                }
                _ => None,
            };
            // Folders are dark frames; what fills them is brighter.
            let strength = match (inside, tile) {
                (Some(_), _) => 0.20 + depth as f32 * 0.07,
                (None, Tile::Folder(_) | Tile::File(_)) => 0.66,
                _ => 0.42,
            };
            let fill = theme::CARD.lerp_to_gamma(hue, strength);
            let radius = if depth == 0 { 8.0 } else { 4.0 };
            self.p.rect_filled(rect, radius, fill);
            if self.pointer.is_some_and(|at| rect.contains(at)) {
                self.hovered = Some((tile, bytes, rect));
            }
            if matches!(tile, Tile::File(i) if self.selected == Some(i)) {
                let stroke = Stroke::new(2.0, theme::ACCENT);
                self.p.rect_stroke(rect, radius, stroke, StrokeKind::Inside);
            }
            let clip = self.p.with_clip_rect(rect.intersect(self.p.clip_rect()));
            let inner = rect.shrink2(vec2(8.0, 5.0));
            let size = self.l.bytes(bytes);
            let name = || self.source.name(tile, self.l);
            if let Some(child) = inside {
                let size = clip.text(
                    inner.right_top(),
                    Align2::RIGHT_TOP,
                    size,
                    theme::font(font - 1.0),
                    TEXT,
                );
                let room = size.left() - inner.left() - 8.0;
                let title = elided(&clip, &name(), theme::bold(font), TEXT, room);
                clip.galley(inner.min, title, TEXT);
                let mut contents = rect.shrink(4.0);
                contents.min.y += line + 2.0;
                self.draw(contents, child, depth + 1, hue);
            } else if inner.width() > 38.0 && inner.height() > line - 4.0 {
                let title = elided(&clip, &name(), theme::bold(font), TEXT, inner.width());
                clip.galley(inner.min, title, TEXT);
                if inner.height() > line * 2.0 && inner.width() > 56.0 {
                    let at = pos2(inner.left(), inner.top() + line);
                    clip.text(at, Align2::LEFT_TOP, size, theme::font(font - 1.0), TEXT);
                }
            }
        }
    }
}

/// Draws the map of folder `id` and returns the tile that was clicked.
pub fn show(
    ui: &mut Ui,
    source: &Source,
    id: FolderId,
    selected: Option<usize>,
    height: f32,
    l: Lang,
) -> Option<Tile> {
    let size = vec2(ui.available_width(), height.max(60.0));
    let (response, p) = ui.allocate_painter(size, Sense::click());
    let area = response.rect;
    let total = source.tree.get(id).bytes;
    if total == 0 {
        p.rect_filled(area, 8.0, RAISED);
        let text = l.t("This folder is empty", "Bu klasör boş");
        p.text(
            area.center(),
            Align2::CENTER_CENTER,
            text,
            theme::font(14.0),
            theme::MUTED,
        );
        return None;
    }
    let mut map = Map {
        source,
        p: &p,
        l,
        // A tap on a touch screen ends with the pointer leaving the window.
        pointer: response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos()),
        selected,
        hovered: None,
    };
    map.draw(area, id, 0, theme::NEUTRAL);

    let (tile, bytes, rect) = map.hovered?;
    let stroke = Stroke::new(2.0, Color32::WHITE);
    p.rect_stroke(rect, 4.0, stroke, StrokeKind::Inside);
    let share = l.percent(bytes, total);
    let (path, hint) = match tile {
        Tile::Folder(c) => (
            text::path(&source.tree.path(c)),
            l.t("Click to open", "Açmak için tıkla"),
        ),
        Tile::File(i) => (
            text::path(&source.files[i].path),
            l.t("Click to select", "Seçmek için tıkla"),
        ),
        _ => (String::new(), ""),
    };
    let cursor = if hint.is_empty() {
        CursorIcon::Default
    } else {
        CursorIcon::PointingHand
    };
    let clicked = response.clicked();
    response
        .on_hover_cursor(cursor)
        .on_hover_ui_at_pointer(|ui| {
            ui.label(RichText::new(source.name(tile, l)).font(theme::bold(14.0)));
            ui.label(match l {
                Lang::En => format!("{}, {share} of this folder", l.bytes(bytes)),
                Lang::Tr => format!("{}, bu klasörün {share} kadarı", l.bytes(bytes)),
            });
            if let Tile::Folder(c) = tile {
                let files = l.count(source.tree.get(c).files);
                ui.label(format!("{files} {}", l.t("files", "dosya")));
            }
            for line in [path.as_str(), hint] {
                if !line.is_empty() {
                    ui.label(RichText::new(line).size(12.0).color(theme::MUTED));
                }
            }
        });
    (clicked && !hint.is_empty()).then_some(tile)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_fills_the_area_without_overlap() {
        let area = Rect::from_min_size(pos2(10.0, 20.0), vec2(600.0, 400.0));
        let values = [60.0, 60.0, 40.0, 30.0, 20.0, 10.0, 5.0, 1.0];
        let rects = squarify(&values, area);
        let total: f64 = values.iter().sum();
        for (r, v) in rects.iter().zip(values) {
            assert!(area.expand(0.1).contains_rect(*r), "{r:?}");
            let want = 240_000.0 * v / total;
            assert!((f64::from(r.area()) - want).abs() < want * 0.01 + 1.0);
        }
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                let o = a.intersect(*b);
                assert!(o.width() < 0.1 || o.height() < 0.1, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn layout_survives_degenerate_input() {
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 0.0));
        assert_eq!(squarify(&[1.0, 2.0], area).len(), 2);
        assert!(squarify(&[], area).is_empty());
        assert_eq!(squarify(&[0.0], Rect::ZERO.expand(5.0)).len(), 1);
    }
}
