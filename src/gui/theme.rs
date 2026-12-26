//! Colours, fonts and widget styling.

use std::fs;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
};

pub const BG: Color32 = Color32::from_rgb(0x0F, 0x13, 0x15);
pub const SIDEBAR: Color32 = Color32::from_rgb(0x0A, 0x0D, 0x0E);
pub const CARD: Color32 = Color32::from_rgb(0x17, 0x1C, 0x1F);
pub const RAISED: Color32 = Color32::from_rgb(0x21, 0x28, 0x2C);
pub const BORDER: Color32 = Color32::from_rgb(0x2A, 0x33, 0x38);
pub const TEXT: Color32 = Color32::from_rgb(0xE9, 0xEE, 0xF0);
pub const MUTED: Color32 = Color32::from_rgb(0x93, 0xA0, 0xA7);
pub const ACCENT: Color32 = Color32::from_rgb(0x00, 0xFF, 0x9C);
/// Text on an accent-coloured fill.
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x04, 0x1C, 0x12);
pub const WARN: Color32 = Color32::from_rgb(0xFF, 0xB4, 0x54);
pub const CRITICAL: Color32 = Color32::from_rgb(0xFF, 0x7A, 0x7A);

/// Identity colours in fixed order, checked for colour-blind separation on
/// `CARD`. What does not fit into eight gets `NEUTRAL`.
pub const SERIES: [Color32; 8] = [
    Color32::from_rgb(0x33, 0x8C, 0xED),
    Color32::from_rgb(0xE7, 0x66, 0x24),
    Color32::from_rgb(0x00, 0xA8, 0x88),
    Color32::from_rgb(0xD2, 0x8E, 0x05),
    Color32::from_rgb(0xE2, 0x4D, 0x8B),
    Color32::from_rgb(0x0A, 0xAC, 0x23),
    Color32::from_rgb(0x98, 0x87, 0xEF),
    Color32::from_rgb(0xEB, 0x62, 0x63),
];
pub const NEUTRAL: Color32 = Color32::from_rgb(0x6B, 0x78, 0x80);

pub const RADIUS: u8 = 10;

/// Glyphs of the icon font that ships with Windows.
pub mod icon {
    pub const HOME: &str = "\u{E80F}";
    pub const DRIVE: &str = "\u{EDA2}";
    pub const FOLDER: &str = "\u{E8B7}";
    pub const FILE: &str = "\u{E8A5}";
    pub const TYPES: &str = "\u{E71D}";
    pub const COPY: &str = "\u{E8C8}";
    pub const WARNING: &str = "\u{E7BA}";
    pub const REFRESH: &str = "\u{E72C}";
    pub const CANCEL: &str = "\u{E711}";
    pub const SAVE: &str = "\u{E74E}";
    pub const UP: &str = "\u{E74A}";
    pub const RIGHT: &str = "\u{E76C}";
    pub const DOWN: &str = "\u{E70D}";
    pub const TRASH: &str = "\u{E74D}";
    pub const CHECK: &str = "\u{E73E}";
}

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// Uses the Windows fonts, so nothing has to be bundled. egui's own fonts
/// remain as fallback.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let dir = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "C:\\Windows".into())
        .join("Fonts");
    let mut load = |name: &str, files: &[&str]| -> bool {
        let data = files.iter().find_map(|f| fs::read(dir.join(f)).ok());
        let found = data.is_some();
        if let Some(data) = data {
            fonts
                .font_data
                .insert(name.into(), Arc::new(FontData::from_owned(data)));
        }
        found
    };
    let regular = load("segoe", &["segoeui.ttf"]);
    let semibold = load("segoe-bold", &["seguisb.ttf", "segoeuib.ttf"]);
    let symbols = load("symbols", &["SegoeIcons.ttf", "segmdl2.ttf"]);

    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let family = |first: Option<&str>| {
        let mut list: Vec<String> = first.map(Into::into).into_iter().collect();
        list.extend(regular.then(|| "segoe".to_string()));
        list.extend(fallback.iter().cloned());
        list
    };
    let sets = [
        (FontFamily::Proportional, family(None)),
        (
            FontFamily::Name("bold".into()),
            family(semibold.then_some("segoe-bold")),
        ),
        (
            FontFamily::Name("icons".into()),
            family(symbols.then_some("symbols")),
        ),
    ];
    fonts.families.extend(sets);
    fonts
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, font(12.0)),
            (TextStyle::Body, font(14.0)),
            (TextStyle::Button, font(14.0)),
            (TextStyle::Heading, bold(22.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        style.spacing.button_padding = egui::vec2(14.0, 7.0);
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.interaction.selectable_labels = false;

        let v = &mut style.visuals;
        v.dark_mode = true;
        v.panel_fill = BG;
        v.window_fill = CARD;
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.extreme_bg_color = SIDEBAR;
        v.override_text_color = None;
        v.selection.bg_fill = ACCENT.gamma_multiply(0.30);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.hyperlink_color = ACCENT;
        let w = &mut v.widgets;
        for (state, fill, line, ink) in [
            (&mut w.noninteractive, CARD, BORDER, TEXT),
            (&mut w.inactive, RAISED, BORDER, TEXT),
            (&mut w.hovered, BORDER, MUTED, TEXT),
            (&mut w.active, BORDER, ACCENT, TEXT),
            (&mut w.open, BORDER, BORDER, TEXT),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, line);
            state.fg_stroke = Stroke::new(1.0, ink);
            state.corner_radius = CornerRadius::same(7);
            state.expansion = 0.0;
        }
    });
}
