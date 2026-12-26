//! Small drawing helpers shared by the views.

use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, FontId, Galley, Margin, Painter, Rect, Response, Sense, Stroke, Ui,
    pos2, vec2,
};

use super::theme::{self, ACCENT, BORDER, CARD, MUTED, RAISED, TEXT};

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(theme::RADIUS)
        .inner_margin(Margin::same(16))
        .show(ui, add)
        .inner
}

/// Text on one line, ending in "…" when it does not fit.
pub fn elided(p: &Painter, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    p.layout_job(job)
}

/// Draws text vertically centred in `rect`, aligned left.
pub fn left(p: &Painter, rect: Rect, text: &str, font: FontId, color: Color32) {
    if rect.width() > 4.0 {
        let g = elided(p, text, font, color, rect.width());
        p.galley(
            pos2(rect.left(), rect.center().y - g.size().y / 2.0),
            g,
            color,
        );
    }
}

pub fn right(p: &Painter, rect: Rect, text: &str, font: FontId, color: Color32) {
    p.text(rect.right_center(), Align2::RIGHT_CENTER, text, font, color);
}

/// Horizontal meter. A non-zero share is always at least visible.
pub fn meter(p: &Painter, rect: Rect, share: f32, color: Color32) {
    let round = rect.height() / 2.0;
    p.rect_filled(rect, round, BORDER);
    if share > 0.0 {
        let width = (rect.width() * share.min(1.0)).max(rect.height());
        p.rect_filled(
            Rect::from_min_size(rect.min, vec2(width, rect.height())),
            round,
            color,
        );
    }
}

/// A clickable list row across the full width.
pub fn row(ui: &mut Ui, height: f32) -> (Rect, Response, Painter) {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 6.0, RAISED);
    }
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    (rect.shrink2(vec2(10.0, 0.0)), response, painter)
}

/// Splits `width` points off the right side of `rect`, leaving a gap.
pub fn take_right(rect: &mut Rect, width: f32) -> Rect {
    let out = Rect::from_min_max(pos2(rect.right() - width, rect.top()), rect.max);
    rect.max.x -= width + 14.0;
    out
}

pub fn take_left(rect: &mut Rect, width: f32) -> Rect {
    let out = Rect::from_min_max(rect.min, pos2(rect.left() + width, rect.bottom()));
    rect.min.x += width + 10.0;
    out
}

/// Button with an icon. `primary` fills it with the accent colour.
pub fn button(ui: &mut Ui, icon: &str, label: &str, primary: bool) -> Response {
    filled_button(ui, icon, label, primary.then_some(ACCENT))
}

/// Button with an icon, plain or filled with a colour.
pub fn filled_button(ui: &mut Ui, icon: &str, label: &str, color: Option<Color32>) -> Response {
    let ink = if !ui.is_enabled() {
        MUTED
    } else if color.is_some() {
        theme::ON_ACCENT
    } else {
        TEXT
    };
    let icon = ui
        .painter()
        .layout_no_wrap(icon.into(), theme::icons(14.0), ink);
    let label_galley = ui
        .painter()
        .layout_no_wrap(label.into(), theme::bold(13.5), ink);
    let size = vec2(icon.size().x + label_galley.size().x + 36.0, 34.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    let fill = match (color.filter(|_| ui.is_enabled()), response.hovered()) {
        (Some(c), false) => c,
        (Some(c), true) => c.lerp_to_gamma(Color32::WHITE, 0.25),
        (None, false) => RAISED,
        (None, true) => BORDER,
    };
    let p = ui.painter();
    let line = if response.has_focus() { TEXT } else { BORDER };
    p.rect(
        rect,
        8.0,
        fill,
        Stroke::new(1.0, line),
        egui::StrokeKind::Inside,
    );
    let y = rect.center().y;
    let x = rect.left() + 14.0;
    let after = x + icon.size().x + 8.0;
    p.galley(pos2(x, y - icon.size().y / 2.0), icon, ink);
    p.galley(
        pos2(after, y - label_galley.size().y / 2.0),
        label_galley,
        ink,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Small delete button at the right end of a list row.
pub fn trash(ui: &mut Ui, row: &mut Rect, id: egui::Id, hint: &str) -> bool {
    let at = Rect::from_center_size(
        take_right(row, 22.0).center() + vec2(4.0, 0.0),
        vec2(30.0, 30.0),
    );
    let response = ui.interact(at, id, Sense::click());
    let color = if response.hovered() {
        ui.painter().rect_filled(at, 6.0, BORDER);
        theme::CRITICAL
    } else {
        MUTED.gamma_multiply(0.7)
    };
    ui.painter().text(
        at.center(),
        Align2::CENTER_CENTER,
        theme::icon::TRASH,
        theme::icons(14.0),
        color,
    );
    response
        .on_hover_text(hint)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Column title that sorts when clicked.
pub fn sort_header(ui: &mut Ui, label: &str, active: bool) -> bool {
    let color = if active { ACCENT } else { MUTED };
    let text = if active {
        format!("{label}  ▼")
    } else {
        label.to_string()
    };
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .font(theme::bold(12.5))
                .color(color),
        )
        .sense(Sense::click()),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .clicked()
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::bold(15.0))
            .color(TEXT),
    );
}

pub fn note(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::font(12.5))
            .color(MUTED),
    );
}
