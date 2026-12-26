//! The pages of the desktop interface.

use std::path::Path;

use eframe::egui::{
    self, Align, Align2, Button, CentralPanel, ComboBox, CornerRadius, CursorIcon, Frame, Layout,
    Margin, Panel, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, pos2, vec2,
};

use super::lang::Lang;
use super::theme::{
    self, ACCENT, BORDER, CARD, CRITICAL, MUTED, RAISED, SIDEBAR, TEXT, WARN, icon,
};
use super::widgets::{
    button, card, filled_button, heading, left, meter, note, right, row, sort_header, take_left,
    take_right, trash,
};
use super::{DuplicateRow, Gui, Removal, View, background, reveal, treemap};
use crate::analyzer::categories::Category;
use crate::analyzer::folders::FolderSort;
use crate::analyzer::large_files::FileSort;
use crate::errors::ErrorLog;
use crate::export::ExportFormat;
use crate::filesystem::drives;
use crate::models::{FileEntry, FolderId, FolderTree, ScanResult, Status};
use crate::text;

const MB: u64 = 1024 * 1024;

pub fn show(gui: &mut Gui, ui: &mut Ui) {
    Panel::left("sidebar")
        .exact_size(216.0)
        .resizable(false)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(SIDEBAR)
                .inner_margin(Margin::symmetric(12, 18)),
        )
        .show(ui, |ui| sidebar(gui, ui));
    CentralPanel::default()
        .frame(Frame::new().fill(theme::BG).inner_margin(Margin::same(20)))
        .show(ui, |ui| {
            top_bar(gui, ui);
            ui.add_space(8.0);
            match gui.view {
                View::Drives => drives_page(gui, ui),
                _ if gui.scan.is_some() => scanning(gui, ui),
                _ if gui.result.is_none() => nothing_scanned(gui, ui),
                View::Overview => overview(gui, ui),
                View::Folders => folders_page(gui, ui),
                View::Files => files_page(gui, ui),
                View::Types => types_page(gui, ui),
                View::Duplicates => duplicates_page(gui, ui),
                View::Errors => errors_page(gui, ui),
            }
        });
    removal_dialog(gui, ui.ctx());
    toast(gui, ui.ctx());
}

fn sidebar(gui: &mut Gui, ui: &mut Ui) {
    let l = gui.lang;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    let p = ui.painter();
    let at = pos2(rect.left() + 18.0, rect.center().y);
    p.circle_stroke(at, 9.0, Stroke::new(5.0, ACCENT));
    p.text(
        pos2(rect.left() + 38.0, rect.center().y),
        Align2::LEFT_CENTER,
        "DiskScope",
        theme::bold(19.0),
        TEXT,
    );
    ui.add_space(16.0);
    ui.spacing_mut().item_spacing.y = 4.0;

    let errors = gui.result.as_ref().map_or(0, |r| r.errors.total())
        + gui.duplicates.as_ref().map_or(0, |r| r.errors.total());
    for (view, glyph, label) in [
        (View::Drives, icon::DRIVE, l.t("Drives", "Sürücüler")),
        (View::Overview, icon::HOME, l.t("Overview", "Genel Bakış")),
        (View::Folders, icon::FOLDER, l.t("Folders", "Klasörler")),
        (
            View::Files,
            icon::FILE,
            l.t("Large Files", "Büyük Dosyalar"),
        ),
        (View::Types, icon::TYPES, l.t("File Types", "Dosya Türleri")),
        (
            View::Duplicates,
            icon::COPY,
            l.t("Duplicates", "Kopya Dosyalar"),
        ),
        (
            View::Errors,
            icon::WARNING,
            l.t("Unreadable", "Okunamayanlar"),
        ),
    ] {
        let active = gui.view == view;
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
        response
            .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
        let p = ui.painter();
        if active || response.hovered() || response.has_focus() {
            p.rect_filled(rect, 8.0, if active { RAISED } else { CARD });
        }
        if active {
            let bar = Rect::from_min_size(rect.min + vec2(0.0, 10.0), vec2(3.0, 18.0));
            p.rect_filled(bar, 2.0, ACCENT);
        }
        let ink = if active { TEXT } else { MUTED };
        let y = rect.center().y;
        let glyph_ink = if active { ACCENT } else { ink };
        p.text(
            pos2(rect.left() + 23.0, y),
            Align2::CENTER_CENTER,
            glyph,
            theme::icons(16.0),
            glyph_ink,
        );
        p.text(
            pos2(rect.left() + 44.0, y),
            Align2::LEFT_CENTER,
            label,
            if active {
                theme::bold(14.0)
            } else {
                theme::font(14.0)
            },
            ink,
        );
        if view == View::Errors && errors > 0 {
            let at = pos2(rect.right() - 10.0, y);
            p.text(
                at,
                Align2::RIGHT_CENTER,
                l.count(errors),
                theme::font(12.0),
                WARN,
            );
        }
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            gui.view = view;
        }
    }

    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        ui.horizontal(|ui| {
            for (lang, name) in [(Lang::Tr, "Türkçe"), (Lang::En, "English")] {
                let on = gui.lang == lang;
                let text = RichText::new(name)
                    .size(12.0)
                    .color(if on { ACCENT } else { MUTED });
                if ui.add(Button::new(text).frame(false)).clicked() {
                    gui.lang = lang;
                }
            }
        });
        note(
            ui,
            l.t("Deletes only what you confirm", "Sen onaylamadan silmez"),
        );
    });
}

fn top_bar(gui: &mut Gui, ui: &mut Ui) {
    let l = gui.lang;
    ui.horizontal(|ui| {
        ui.set_height(40.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if gui.scan.is_some() {
                if button(ui, icon::CANCEL, l.t("Cancel", "İptal"), false).clicked() {
                    gui.cancel();
                }
            } else {
                let label = l.t("Choose folder", "Klasör seç");
                if button(ui, icon::FOLDER, label, gui.result.is_none()).clicked() {
                    gui.pick_folder();
                }
                if gui.result.is_some() {
                    let again = button(ui, icon::REFRESH, l.t("Scan again", "Yeniden tara"), false);
                    if again.on_hover_text("F5").clicked() {
                        gui.rescan();
                    }
                    let save = button(ui, icon::SAVE, l.t("Save report", "Rapor kaydet"), true);
                    egui::Popup::menu(&save).show(|ui| {
                        ui.set_min_width(210.0);
                        for (format, name) in [
                            (
                                ExportFormat::Txt,
                                l.t("Text, easy to read", "Metin, okuması kolay"),
                            ),
                            (ExportFormat::Csv, l.t("CSV, for Excel", "CSV, Excel için")),
                            (
                                ExportFormat::Json,
                                l.t("JSON, for programs", "JSON, programlar için"),
                            ),
                        ] {
                            if ui.button(name).clicked() {
                                gui.export(format);
                                ui.close();
                            }
                        }
                    });
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
                let p = ui.painter().with_clip_rect(rect);
                let title = match (&gui.root, gui.view) {
                    (Some(root), v) if v != View::Drives => text::path(root),
                    _ => l
                        .t("What should be scanned?", "Neresi taransın?")
                        .to_string(),
                };
                let sub = match (&gui.scan, &gui.result) {
                    _ if gui.view == View::Drives => l
                        .t(
                            "Choose a drive, or any folder",
                            "Bir sürücü ya da istediğin bir klasörü seç",
                        )
                        .to_string(),
                    (Some((job, _)), _) if job.cancel.is_cancelled() => {
                        l.t("Cancelling…", "İptal ediliyor…").into()
                    }
                    (Some(_), _) => l.t("Scanning…", "Taranıyor…").into(),
                    (None, Some(r)) => {
                        format!("{}  ·  {}", l.status(r.status), l.duration(r.duration))
                    }
                    (None, None) => String::new(),
                };
                let partial = gui.scan.is_none()
                    && gui.view != View::Drives
                    && gui
                        .result
                        .as_ref()
                        .is_some_and(|r| r.status != Status::Completed);
                let half = rect.height() / 2.0;
                let top = Rect::from_min_size(rect.min, vec2(rect.width(), half + 3.0));
                let bottom = Rect::from_min_max(pos2(rect.left(), top.bottom() + 1.0), rect.max);
                left(&p, top, &title, theme::bold(20.0), TEXT);
                left(
                    &p,
                    bottom,
                    &sub,
                    theme::font(12.5),
                    if partial { WARN } else { MUTED },
                );
            });
        });
    });
}

/// Shown on every result page before the first scan.
fn nothing_scanned(gui: &mut Gui, ui: &mut Ui) {
    let l = gui.lang;
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        heading(ui, l.t("Nothing scanned yet", "Henüz tarama yapılmadı"));
        note(
            ui,
            l.t(
                "This page fills in after a scan. Choose a drive or folder to start.",
                "Bu sayfa taramadan sonra dolar. Başlamak için bir sürücü ya da klasör seç.",
            ),
        );
        ui.add_space(6.0);
        if button(ui, icon::DRIVE, l.t("Choose a drive", "Sürücü seç"), true).clicked() {
            gui.view = View::Drives;
        }
    });
}

fn drives_page(gui: &mut Gui, ui: &mut Ui) {
    let l = gui.lang;
    if gui.drives.is_empty() {
        ui.horizontal(|ui| {
            ui.spinner();
            note(ui, l.t("Looking for drives…", "Sürücüler aranıyor…"));
        });
        return;
    }
    let mut chosen = None;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let gap = 14.0;
        let columns = ((ui.available_width() + gap) / 340.0).floor().max(1.0);
        let width = ((ui.available_width() + gap) / columns - gap).max(60.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            for drive in &gui.drives {
                let sense = if drive.space.is_some() {
                    Sense::click()
                } else {
                    Sense::hover()
                };
                let (rect, response) = ui.allocate_exact_size(vec2(width, 172.0), sense);
                let hot = drive.space.is_some() && response.hovered();
                let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                p.rect(
                    rect,
                    theme::RADIUS,
                    if hot { RAISED } else { CARD },
                    Stroke::new(1.0, if hot { ACCENT } else { BORDER }),
                    StrokeKind::Inside,
                );
                let inner = rect.shrink(18.0);
                p.text(
                    inner.left_top() + vec2(0.0, 4.0),
                    Align2::LEFT_TOP,
                    icon::DRIVE,
                    theme::icons(26.0),
                    ACCENT,
                );
                let letter = text::path(&drive.root);
                let letter = letter.trim_end_matches('\\');
                let name = if drive.label.is_empty() {
                    format!("{} ({letter})", l.t("Local Disk", "Yerel Disk"))
                } else {
                    format!("{} ({letter})", text::sanitize(&drive.label))
                };
                let line = |y: f32, h: f32, x: f32| {
                    Rect::from_min_max(
                        pos2(inner.left() + x, inner.top() + y),
                        pos2(inner.right(), inner.top() + y + h),
                    )
                };
                left(&p, line(0.0, 20.0, 40.0), &name, theme::bold(16.0), TEXT);
                left(
                    &p,
                    line(20.0, 16.0, 40.0),
                    &drive.filesystem,
                    theme::font(12.0),
                    MUTED,
                );
                let Some(space) = drive.space else {
                    let text = l.t("Not ready", "Hazır değil");
                    left(&p, line(56.0, 18.0, 0.0), text, theme::font(13.0), MUTED);
                    continue;
                };
                let share = space.used() as f32 / space.total.max(1) as f32;
                let color = match share {
                    s if s > 0.95 => CRITICAL,
                    s if s > 0.85 => WARN,
                    _ => ACCENT,
                };
                let free = format!("{} {}", l.bytes(space.free), l.t("free", "boş"));
                let used = l.percent(space.used(), space.total);
                let used = match l {
                    Lang::En => format!("{used} full"),
                    Lang::Tr => format!("{used} dolu"),
                };
                left(&p, line(54.0, 26.0, 0.0), &free, theme::bold(20.0), TEXT);
                right(&p, line(56.0, 26.0, 0.0), &used, theme::font(13.0), color);
                meter(&p, line(88.0, 8.0, 0.0), share, color);
                let total = format!("{} / {}", l.bytes(space.used()), l.bytes(space.total));
                left(&p, line(106.0, 16.0, 0.0), &total, theme::font(12.0), MUTED);
                let action = if gui.is_scanned(&drive.root) {
                    l.t("Show result", "Sonucu göster")
                } else {
                    l.t("Click to scan", "Taramak için tıkla")
                };
                right(
                    &p,
                    line(106.0, 16.0, 0.0),
                    action,
                    theme::bold(12.0),
                    ACCENT,
                );
                if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    chosen = Some(drive.root.clone());
                }
            }
        });
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if button(ui, icon::REFRESH, l.t("Refresh", "Yenile"), false).clicked() {
                gui.drives_rx = Some(background(drives::list));
            }
        });
    });
    if let Some(root) = chosen {
        gui.open_root(root);
    }
}

/// Four equally wide number tiles.
fn tiles(ui: &mut Ui, tiles: [(&str, String, String); 4]) {
    let gap = 12.0;
    let width = ((ui.available_width() - 3.0 * gap) / 4.0).max(10.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (label, value, extra) in tiles {
            let (rect, response) = ui.allocate_exact_size(vec2(width, 92.0), Sense::hover());
            let p = ui.painter().with_clip_rect(rect);
            p.rect(
                rect,
                theme::RADIUS,
                CARD,
                Stroke::new(1.0, BORDER),
                StrokeKind::Inside,
            );
            let inner = rect.shrink2(vec2(16.0, 12.0));
            let line = |y: f32, h: f32| {
                Rect::from_min_size(inner.min + vec2(0.0, y), vec2(inner.width(), h))
            };
            left(&p, line(0.0, 16.0), label, theme::font(12.5), MUTED);
            left(&p, line(18.0, 30.0), &value, theme::bold(23.0), TEXT);
            left(&p, line(51.0, 16.0), &extra, theme::font(12.0), MUTED);
            if !extra.is_empty() {
                response.on_hover_text(extra);
            }
        }
    });
}

fn scanning(gui: &mut Gui, ui: &mut Ui) {
    let l = gui.lang;
    let Some((_, progress)) = &gui.scan else {
        return;
    };
    tiles(
        ui,
        [
            (
                l.t("Size found", "Bulunan boyut"),
                l.bytes(progress.bytes),
                String::new(),
            ),
            (
                l.t("Files", "Dosya"),
                l.count(progress.files),
                String::new(),
            ),
            (
                l.t("Folders", "Klasör"),
                l.count(progress.folders),
                String::new(),
            ),
            (
                l.t("Elapsed", "Geçen süre"),
                l.duration(progress.elapsed),
                String::new(),
            ),
        ],
    );
    ui.add_space(6.0);

    // For a whole drive the used space tells roughly how far the scan is.
    let used = gui
        .drives
        .iter()
        .find(|d| Some(&d.root) == gui.root.as_ref())
        .and_then(|d| d.space)
        .map(|s| s.used());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
    match used {
        Some(used) if used > 0 => {
            let share = (progress.bytes as f32 / used as f32).min(0.99);
            meter(ui.painter(), rect, share, ACCENT);
        }
        _ => {
            meter(ui.painter(), rect, 0.0, ACCENT);
            let phase = ui.input(|i| i.time).fract() as f32;
            let start = rect.left() + (rect.width() * 1.25) * phase - rect.width() * 0.25;
            let moving = Rect::from_min_size(
                pos2(start, rect.top()),
                vec2(rect.width() * 0.25, rect.height()),
            )
            .intersect(rect);
            if moving.width() > 0.0 {
                ui.painter().rect_filled(moving, 4.0, ACCENT);
            }
        }
    }
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    left(
        ui.painter(),
        line,
        &progress.current,
        theme::font(12.0),
        MUTED,
    );
    ui.add_space(4.0);
    card(ui, |ui| {
        heading(ui, l.t("Found so far", "Şu ana kadar bulunanlar"));
        let max = progress.top_level.first().map_or(1, |t| t.1.max(1));
        ScrollArea::vertical().auto_shrink(false).show_rows(
            ui,
            34.0,
            progress.top_level.len(),
            |ui, range| {
                for (name, bytes) in &progress.top_level[range] {
                    let (mut r, _, p) = row(ui, 34.0);
                    right(
                        &p,
                        take_right(&mut r, 90.0),
                        &l.bytes(*bytes),
                        theme::font(13.5),
                        TEXT,
                    );
                    let width = (r.width() * 0.4).min(260.0);
                    let bar = take_right(&mut r, width);
                    let bar = Rect::from_center_size(bar.center(), vec2(bar.width(), 6.0));
                    meter(&p, bar, *bytes as f32 / max as f32, ACCENT);
                    left(&p, r, name, theme::font(14.0), TEXT);
                }
            },
        );
    });
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(33));
}

/// Right-click menu. Returns true if the item should be removed.
fn file_menu(response: &egui::Response, path: &Path, l: Lang) -> bool {
    let mut remove = false;
    response.context_menu(|ui| {
        if ui
            .button(l.t("Show in Explorer", "Dosya Gezgini'nde göster"))
            .clicked()
        {
            reveal(path);
            ui.close();
        }
        if ui.button(l.t("Copy path", "Yolu kopyala")).clicked() {
            ui.ctx().copy_text(path.to_string_lossy().into_owned());
            ui.close();
        }
        let label = RichText::new(remove_label(l)).color(CRITICAL);
        if ui.button(label).clicked() {
            remove = true;
            ui.close();
        }
    });
    remove
}

fn remove_label(l: Lang) -> &'static str {
    l.t("Move to Recycle Bin", "Geri Dönüşüm Kutusu'na taşı")
}

fn file_removal(f: &FileEntry) -> Removal {
    Removal {
        path: f.path.clone(),
        bytes: f.size,
        files: None,
        copies: None,
    }
}

fn folder_removal(tree: &FolderTree, id: FolderId) -> Removal {
    Removal {
        path: tree.path(id),
        bytes: tree.get(id).bytes,
        files: Some(tree.get(id).files),
        copies: None,
    }
}

fn removal_dialog(gui: &mut Gui, ctx: &egui::Context) {
    let l = gui.lang;
    let id = egui::Id::unique("removal");
    let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(20);
    if let Some((item, _)) = &gui.removing {
        egui::Modal::new(id).frame(frame).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(l.t(
                    "Moving to the Recycle Bin…",
                    "Geri Dönüşüm Kutusu'na taşınıyor…",
                ));
            });
            note(ui, &text::path(&item.path));
        });
        return;
    }
    let Some(item) = &gui.confirm else { return };
    let (mut yes, mut no) = (false, false);
    let modal = egui::Modal::new(id).frame(frame).show(ctx, |ui| {
        ui.set_width(480.0);
        heading(
            ui,
            l.t(
                "Move this to the Recycle Bin?",
                "Bu, Geri Dönüşüm Kutusu'na taşınsın mı?",
            ),
        );
        ui.add_space(4.0);
        let (glyph, size) = match item.files {
            Some(n) => {
                let files = l.t("files", "dosya");
                let size = format!("{}, {} {files}", l.bytes(item.bytes), l.count(n));
                (icon::FOLDER, size)
            }
            None => (icon::FILE, l.bytes(item.bytes)),
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(glyph).font(theme::icons(18.0)).color(ACCENT));
            let name = item.path.file_name().unwrap_or_default();
            let name = RichText::new(text::path(Path::new(name))).font(theme::bold(15.0));
            ui.add(egui::Label::new(name).wrap());
        });
        ui.label(size);
        let path = RichText::new(text::path(&item.path)).size(12.5).color(MUTED);
        ui.add(egui::Label::new(path).wrap());
        note(
            ui,
            l.t(
                "You can restore it from the Recycle Bin until you empty it.",
                "Kutuyu boşaltana kadar oradan geri alabilirsin.",
            ),
        );
        let warn = |ui: &mut Ui, text: &str| {
            ui.add(egui::Label::new(RichText::new(text).size(13.0).color(WARN)).wrap());
        };
        let below = |names: &[&str]| {
            names
                .iter()
                .filter_map(std::env::var_os)
                .any(|root| item.path.starts_with(root))
        };
        if below(&["ProgramFiles", "ProgramFiles(x86)", "ProgramData"]) {
            warn(
                ui,
                l.t(
                    "This belongs to an installed program, which may stop working. Uninstalling the program is safer.",
                    "Bu, kurulu bir programa ait ve program bozulabilir. Programı kaldırmak daha güvenli.",
                ),
            );
        }
        if below(&["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]) {
            warn(
                ui,
                l.t(
                    "This is in OneDrive, so it also disappears from your other devices.",
                    "Bu OneDrive'da olduğu için diğer cihazlarından da silinir.",
                ),
            );
        }
        ui.add_space(8.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            yes = filled_button(ui, icon::TRASH, remove_label(l), Some(CRITICAL)).clicked();
            no = button(ui, icon::CANCEL, l.t("Keep it", "Vazgeç"), false).clicked();
        });
    });
    if yes {
        gui.start_removal();
    } else if no || modal.should_close() {
        gui.confirm = None;
    }
}

/// File name above its folder.
fn two_lines(p: &egui::Painter, rect: Rect, path: &Path) {
    let name = path
        .file_name()
        .map(|n| text::path(Path::new(n)))
        .unwrap_or_default();
    let dir = path.parent().map(text::path).unwrap_or_default();
    let mid = rect.center().y;
    let top = Rect::from_min_max(pos2(rect.left(), mid - 19.0), pos2(rect.right(), mid + 1.0));
    let bottom = Rect::from_min_max(pos2(rect.left(), mid + 1.0), pos2(rect.right(), mid + 18.0));
    left(p, top, &name, theme::font(14.0), TEXT);
    left(p, bottom, &dir, theme::font(11.5), MUTED);
}

fn overview(gui: &mut Gui, ui: &mut Ui) {
    let l = gui.lang;
    let Some(r) = gui.result.clone() else { return };
    let insights = gui.insights.clone();
    let t = &r.totals;
    let cloud = if t.cloud_files > 0 {
        let text = l.t("only in the cloud", "yalnızca bulutta");
        format!("{} {text}", l.bytes(t.cloud_bytes))
    } else {
        String::new()
    };
    let links = if t.links_skipped > 0 {
        let text = l.t("links not followed", "bağlantı izlenmedi");
        format!("{} {text}", l.count(t.links_skipped))
    } else {
        String::new()
    };
    let space = gui
        .drives
        .iter()
        .find(|d| d.root == r.root)
        .and_then(|d| d.space);
    let last = match space {
        Some(s) => (
            l.t("Free space", "Boş alan"),
            l.bytes(s.free),
            format!("/ {}", l.bytes(s.total)),
        ),
        None => (
            l.t("Largest file", "En büyük dosya"),
            r.largest.first().map_or("-".into(), |f| l.bytes(f.size)),
            r.largest
                .first()
                .map_or(String::new(), |f| text::path(Path::new(f.name()))),
        ),
    };
    let page = ui.available_height();
    let mut open = None;
    let mut remove = None;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        tiles(
            ui,
            [
                (l.t("Total size", "Toplam boyut"), l.bytes(t.bytes), cloud),
                (l.t("Files", "Dosya"), l.count(t.files), String::new()),
                (l.t("Folders", "Klasör"), l.count(t.folders), links),
                last,
            ],
        );
        card(ui, |ui| {
            map_header(gui, ui, &r.tree, &mut open);
            let source = treemap::Source {
                tree: &r.tree,
                files: &r.largest,
                files_in: &insights.files_in,
            };
            let height = (page - 290.0).clamp(300.0, 1200.0);
            match treemap::show(ui, &source, gui.folder, gui.selected, height, l) {
                Some(treemap::Tile::Folder(id)) => open = Some(id),
                Some(treemap::Tile::File(i)) => gui.selected = Some(i),
                _ => {}
            }
            map_details(gui, ui, &r, &mut remove);
        });
        card(ui, |ui| {
            categories_card(ui, &insights.categories, t.bytes, l)
        });
        ui.columns(2, |columns| {
            card(&mut columns[0], |ui| {
                heading(ui, l.t("Folders worth a look", "Bakmaya değer klasörler"));
                note(
                    ui,
                    l.t(
                        "Where most of the space really is",
                        "Alanın asıl toplandığı yerler",
                    ),
                );
                ui.spacing_mut().item_spacing.y = 0.0;
                for &id in &insights.hot_spots {
                    let (mut rect, response, p) = row(ui, 46.0);
                    let bytes = r.tree.get(id).bytes;
                    let bin = response.id.with("remove");
                    let mut del = trash(ui, &mut rect, bin, remove_label(l));
                    let size = take_right(&mut rect, 80.0);
                    right(&p, size, &l.bytes(bytes), theme::bold(13.5), TEXT);
                    let share = take_right(&mut rect, 48.0);
                    let percent = l.percent(bytes, t.bytes);
                    right(&p, share, &percent, theme::font(12.5), MUTED);
                    let glyph = take_left(&mut rect, 18.0);
                    left(&p, glyph, icon::FOLDER, theme::icons(15.0), ACCENT);
                    let path = r.tree.path(id);
                    two_lines(&p, rect, &path);
                    del |= file_menu(&response, &path, l);
                    if del {
                        remove = Some(folder_removal(&r.tree, id));
                    }
                    if response
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(text::path(&path))
                        .clicked()
                    {
                        open = Some(id);
                        gui.view = View::Folders;
                    }
                }
                let missing = 8 - insights.hot_spots.len().min(8);
                ui.add_space(missing as f32 * 46.0);
            });
            card(&mut columns[1], |ui| {
                heading(ui, l.t("Largest files", "En büyük dosyalar"));
                note(
                    ui,
                    l.t("Click to see all of them", "Hepsini görmek için tıkla"),
                );
                ui.spacing_mut().item_spacing.y = 0.0;
                for f in r.largest.iter().take(8) {
                    if file_row(ui, f, l, false, &mut remove) {
                        gui.view = View::Files;
                    }
                }
                let missing = 8 - r.largest.len().min(8);
                ui.add_space(missing as f32 * 46.0);
            });
        });
    });
    if let Some(id) = open {
        gui.open_folder(id);
    }
    if let Some(item) = remove {
        gui.ask_removal(item);
    }
}

/// Title, way back up and position of the map.
fn map_header(gui: &Gui, ui: &mut Ui, tree: &FolderTree, open: &mut Option<FolderId>) {
    let l = gui.lang;
    let parent = tree.parent(gui.folder);
    ui.horizontal(|ui| {
        ui.set_height(34.0);
        ui.label(
            RichText::new(l.t("Where the space goes", "Alan nereye gidiyor?"))
                .font(theme::bold(18.0))
                .color(TEXT),
        );
        ui.add_space(8.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if parent.is_some() && button(ui, icon::UP, l.t("Up", "Yukarı"), false).clicked() {
                *open = parent;
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                breadcrumbs(ui, tree, gui.folder, open);
            });
        });
    });
}

/// Line below the map about the selected file, or else the open folder.
fn map_details(gui: &Gui, ui: &mut Ui, r: &ScanResult, remove: &mut Option<Removal>) {
    let l = gui.lang;
    let folder = r.tree.get(gui.folder);
    let selected = gui.selected.and_then(|i| r.largest.get(i));
    let (path, glyph, info) = match selected {
        Some(f) => {
            let changed = f
                .modified
                .map(|m| text::timestamp(m)[..10].to_string())
                .unwrap_or_default();
            let info = format!(
                "{}  ·  {}  ·  {} {changed}",
                l.bytes(f.size),
                l.percent(f.size, r.totals.bytes),
                l.t("changed", "değiştirilme:"),
            );
            (f.path.clone(), icon::FILE, info)
        }
        None => {
            let info = format!(
                "{}  ·  {}  ·  {} {}  ·  {} {}",
                l.bytes(folder.bytes),
                l.percent(folder.bytes, r.totals.bytes),
                l.count(folder.files),
                l.t("files", "dosya"),
                l.count(folder.folders),
                l.t("folders", "klasör"),
            );
            (r.tree.path(gui.folder), icon::FOLDER, info)
        }
    };
    ui.horizontal(|ui| {
        ui.set_height(42.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let label = l.t("Show in Explorer", "Gezgin'de göster");
            if button(ui, icon::FOLDER, label, false).clicked() {
                reveal(&path);
            }
            // The scanned folder itself stays.
            let item = match selected {
                Some(f) => Some(file_removal(f)),
                None if gui.folder != FolderTree::ROOT => Some(folder_removal(&r.tree, gui.folder)),
                None => None,
            };
            if item.is_some() && button(ui, icon::TRASH, l.t("Remove", "Sil"), false).clicked() {
                *remove = item;
            }
            let (mut rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            left(
                &p,
                take_left(&mut rect, 22.0),
                glyph,
                theme::icons(18.0),
                ACCENT,
            );
            let mid = rect.center().y;
            let top = Rect::from_min_max(rect.min, pos2(rect.right(), mid));
            let bottom = Rect::from_min_max(pos2(rect.left(), mid), rect.max);
            left(&p, top, &text::path(&path), theme::bold(13.5), TEXT);
            left(&p, bottom, &info, theme::font(12.5), MUTED);
        });
    });
}

fn category_color(c: Category) -> egui::Color32 {
    let i = Category::ALL.iter().position(|&x| x == c).unwrap_or(8);
    *theme::SERIES.get(i).unwrap_or(&theme::NEUTRAL)
}

/// One bar split by kind of file, with its legend.
fn categories_card(ui: &mut Ui, list: &[(Category, u64, u64)], total: u64, l: Lang) {
    heading(ui, l.t("What kind of files", "Ne tür dosyalar?"));
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    let mut x = bar.left();
    for &(category, bytes, _) in list {
        let width = bar.width() * (bytes as f64 / total.max(1) as f64) as f32;
        let part = Rect::from_min_max(
            pos2(x, bar.top()),
            pos2((x + width - 2.0).max(x), bar.bottom()),
        );
        x += width;
        if part.width() < 1.0 {
            continue;
        }
        ui.painter()
            .rect_filled(part, 3.0, category_color(category));
        let id = ui.scope_id().with(("category", l.category(category)));
        ui.interact(part, id, Sense::hover()).on_hover_text(format!(
            "{}: {}, {}",
            l.category(category),
            l.bytes(bytes),
            l.percent(bytes, total)
        ));
    }
    ui.add_space(4.0);
    let columns = 3;
    let gap = 24.0;
    let width = ((ui.available_width() - gap * (columns - 1) as f32) / columns as f32).max(60.0);
    for line in list.chunks(columns) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for &(category, bytes, files) in line {
                let (mut rect, response) =
                    ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
                let p = ui.painter();
                let dot = take_left(&mut rect, 10.0);
                let dot = Rect::from_center_size(dot.center(), vec2(10.0, 10.0));
                p.rect_filled(dot, 3.0, category_color(category));
                let share = l.percent(bytes, total);
                right(
                    p,
                    take_right(&mut rect, 44.0),
                    &share,
                    theme::font(12.5),
                    MUTED,
                );
                let size = take_right(&mut rect, 66.0);
                right(p, size, &l.bytes(bytes), theme::bold(13.0), TEXT);
                left(p, rect, l.category(category), theme::font(13.5), TEXT);
                response.on_hover_text(format!(
                    "{}: {} {}",
                    l.category(category),
                    l.count(files),
                    l.t("files", "dosya")
                ));
            }
        });
    }
}

/// Returns true on a click. Double-click shows the file in Explorer.
fn file_row(ui: &mut Ui, f: &FileEntry, l: Lang, date: bool, remove: &mut Option<Removal>) -> bool {
    let (mut rect, response, p) = row(ui, 46.0);
    let mut del = trash(ui, &mut rect, response.id.with("remove"), remove_label(l));
    right(
        &p,
        take_right(&mut rect, 80.0),
        &l.bytes(f.size),
        theme::bold(13.5),
        TEXT,
    );
    if date {
        let when = f.modified.map(|m| text::timestamp(m)[..10].to_string());
        let at = take_right(&mut rect, 90.0);
        right(&p, at, &when.unwrap_or_default(), theme::font(12.5), MUTED);
    }
    two_lines(&p, rect, &f.path);
    del |= file_menu(&response, &f.path, l);
    if del {
        *remove = Some(file_removal(f));
    }
    if date && response.double_clicked() {
        reveal(&f.path);
    }
    let clicked = response.clicked();
    response.on_hover_text(text::path(&f.path));
    clicked
}

fn search_box(ui: &mut Ui, value: &mut String, hint: &str) -> bool {
    ui.add(
        TextEdit::singleline(value)
            .hint_text(hint)
            .desired_width(260.0)
            .margin(Margin::symmetric(10, 7)),
    )
    .changed()
}

/// A file among the folders of the folder list.
fn file_line(ui: &mut Ui, f: &FileEntry, base: u64, l: Lang, remove: &mut Option<Removal>) {
    let (mut rect, response, p) = row(ui, 40.0);
    let mut del = trash(ui, &mut rect, response.id.with("remove"), remove_label(l));
    let size = take_right(&mut rect, 84.0);
    right(&p, size, &l.bytes(f.size), theme::bold(13.5), TEXT);
    let share = take_right(&mut rect, 54.0);
    right(
        &p,
        share,
        &l.percent(f.size, base),
        theme::font(12.5),
        MUTED,
    );
    let width = (rect.width() * 0.25).min(200.0);
    let bar = take_right(&mut rect, width);
    let bar = Rect::from_center_size(bar.center(), vec2(bar.width(), 6.0));
    meter(&p, bar, f.size as f32 / base.max(1) as f32, theme::NEUTRAL);
    left(
        &p,
        take_left(&mut rect, 18.0),
        icon::FILE,
        theme::icons(15.0),
        MUTED,
    );
    left(
        &p,
        rect,
        &text::path(Path::new(f.name())),
        theme::font(14.0),
        TEXT,
    );
    del |= file_menu(&response, &f.path, l);
    if del {
        *remove = Some(file_removal(f));
    }
    if response.double_clicked() {
        reveal(&f.path);
    }
    response.on_hover_text(text::path(&f.path));
}

fn folders_page(gui: &mut Gui, ui: &mut Ui) {
    let l = gui.lang;
    let Some(r) = gui.result.clone() else { return };
    let insights = gui.insights.clone();
    let tree = &r.tree;
    let mut open = None;
    let mut remove = None;
    let parent = tree.parent(gui.folder);

    ui.horizontal(|ui| {
        let up = ui.add_enabled_ui(parent.is_some(), |ui| {
            button(ui, icon::UP, l.t("Up", "Yukarı"), false)
        });
        if up.inner.clicked() {
            open = parent;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let hint = l.t("Search all folders", "Tüm klasörlerde ara");
            if search_box(ui, &mut gui.folder_query, hint) {
                gui.search_folders();
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                breadcrumbs(ui, tree, gui.folder, &mut open);
            });
        });
    });

    let searching = gui.folder_matches.is_some();
    let here = tree.get(gui.folder);
    let (rows, base) = match &gui.folder_matches {
        Some((ids, total)) => {
            let mut text = format!("{} {}", l.count(*total as u64), l.t("matches", "sonuç"));
            if *total > ids.len() {
                let shown = l.count(ids.len() as u64);
                text += &match l {
                    Lang::En => format!(", the {shown} largest are shown"),
                    Lang::Tr => format!(", en büyük {shown} tanesi gösteriliyor"),
                };
            }
            note(ui, &text);
            (ids, r.totals.bytes)
        }
        None => (&gui.folder_rows, here.bytes),
    };

    let mut sort = None;
    ui.horizontal(|ui| {
        ui.set_height(20.0);
        ui.add_space(10.0);
        for (by, name) in [
            (FolderSort::Name, l.t("Name", "Ad")),
            (FolderSort::Size, l.t("Size", "Boyut")),
            (FolderSort::Files, l.t("Files", "Dosya sayısı")),
        ] {
            if sort_header(ui, name, gui.folder_sort == by) {
                sort = Some(by);
            }
            ui.add_space(14.0);
        }
    });
    // Files follow the folders: the large ones by name, the rest as one row.
    let known: &[usize] = match insights.files_in.get(&gui.folder) {
        Some(list) if !searching => list,
        _ => &[],
    };
    let known_bytes: u64 = known.iter().map(|&i| r.largest[i].size).sum();
    let rest_files = here.own_files.saturating_sub(known.len() as u64);
    let rest = usize::from(!searching && rest_files > 0);
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical()
        .id_salt(("folders", gui.folder, searching))
        .auto_shrink(false)
        .show_rows(ui, 40.0, rows.len() + known.len() + rest, |ui, range| {
            for i in range {
                if let Some(&file) = i.checked_sub(rows.len()).and_then(|i| known.get(i)) {
                    file_line(ui, &r.largest[file], here.bytes, l, &mut remove);
                    continue;
                }
                let (mut rect, response, p) = row(ui, 40.0);
                let id = rows.get(i).copied();
                let mut del = false;
                if id.is_some() {
                    let bin = response.id.with("remove");
                    del = trash(ui, &mut rect, bin, remove_label(l));
                } else {
                    take_right(&mut rect, 22.0);
                }
                let (bytes, files) = match id {
                    Some(id) => (tree.get(id).bytes, tree.get(id).files),
                    None => (here.own_bytes.saturating_sub(known_bytes), rest_files),
                };
                right(
                    &p,
                    take_right(&mut rect, 84.0),
                    &l.bytes(bytes),
                    theme::bold(13.5),
                    TEXT,
                );
                let share = l.percent(bytes, base);
                right(
                    &p,
                    take_right(&mut rect, 54.0),
                    &share,
                    theme::font(12.5),
                    MUTED,
                );
                let width = (rect.width() * 0.25).min(200.0);
                let bar = take_right(&mut rect, width);
                let bar = Rect::from_center_size(bar.center(), vec2(bar.width(), 6.0));
                meter(&p, bar, bytes as f32 / base.max(1) as f32, ACCENT);
                let count = format!("{} {}", l.count(files), l.t("files", "dosya"));
                right(
                    &p,
                    take_right(&mut rect, 110.0),
                    &count,
                    theme::font(12.5),
                    MUTED,
                );

                let glyph = if id.is_some() {
                    icon::FOLDER
                } else {
                    icon::FILE
                };
                let ink = if id.is_some() { ACCENT } else { MUTED };
                left(
                    &p,
                    take_left(&mut rect, 18.0),
                    glyph,
                    theme::icons(15.0),
                    ink,
                );
                let Some(id) = id else {
                    let text = if known.is_empty() {
                        l.t(
                            "Files directly in this folder",
                            "Doğrudan bu klasördeki dosyalar",
                        )
                    } else {
                        l.t(
                            "Smaller files in this folder",
                            "Bu klasördeki daha küçük dosyalar",
                        )
                    };
                    left(&p, rect, text, theme::font(14.0), MUTED);
                    continue;
                };
                let folder = tree.get(id);
                if folder.unreadable {
                    let text = l.t("could not be read", "okunamadı");
                    right(
                        &p,
                        take_right(&mut rect, 80.0),
                        text,
                        theme::font(12.0),
                        WARN,
                    );
                }
                if searching {
                    two_lines(&p, rect, &tree.path(id));
                } else {
                    let name = text::sanitize(&folder.name.to_string_lossy());
                    left(&p, rect, &name, theme::font(14.0), TEXT);
                }
                if response.clicked() {
                    open = Some(id);
                }
                // Building a path is only worth it for a menu that is open.
                if response.secondary_clicked() || response.context_menu_opened() {
                    del |= file_menu(&response, &tree.path(id), l);
                }
                if del {
                    remove = Some(folder_removal(tree, id));
                }
                response.on_hover_cursor(CursorIcon::PointingHand);
            }
        });
    if let Some(by) = sort {
        gui.folder_sort = by;
        gui.sort_folders();
    }
    if let Some(id) = open {
        gui.open_folder(id);
    }
    if let Some(item) = remove {
        gui.ask_removal(item);
    }
}

/// Path of links; the middle is left out when it gets long.
fn breadcrumbs(ui: &mut Ui, tree: &FolderTree, at: FolderId, open: &mut Option<FolderId>) {
    let mut chain = vec![at];
    while let Some(parent) = tree.parent(chain[chain.len() - 1]) {
        chain.push(parent);
    }
    chain.reverse();
    let hidden = 1..chain.len().saturating_sub(2).max(1);
    for (i, &id) in chain.iter().enumerate() {
        if i > 0 && (!hidden.contains(&i) || i == hidden.start) {
            let arrow = RichText::new(icon::RIGHT)
                .font(theme::icons(9.0))
                .color(MUTED);
            ui.label(arrow);
        }
        if hidden.contains(&i) {
            if i == hidden.start {
                ui.label(RichText::new("…").color(MUTED));
            }
            continue;
        }
        let name = text::sanitize(&tree.get(id).name.to_string_lossy());
        let short: String = if name.chars().count() > 26 {
            name.chars().take(25).chain(['…']).collect()
        } else {
            name.clone()
        };
        let last = id == at;
        let text = RichText::new(short)
            .font(if last {
                theme::bold(14.0)
            } else {
                theme::font(14.0)
            })
            .color(if last { TEXT } else { MUTED });
        let link = ui.add(Button::new(text).frame(false));
        if link.on_hover_text(name).clicked() && !last {
            *open = Some(id);
        }
    }
}

fn size_choice(ui: &mut Ui, id: &str, value: &mut u64, choices: &[u64], l: Lang) -> bool {
    let label = |n: u64| {
        if n == 0 {
            l.t("Any size", "Tüm boyutlar").to_string()
        } else {
            // "100.0 MB" reads better as "100 MB" here.
            let size = l.bytes(n).replace(".0 ", " ").replace(",0 ", " ");
            match l {
                Lang::En => format!("At least {size}"),
                Lang::Tr => format!("En az {size}"),
            }
        }
    };
    let before = *value;
    ComboBox::from_id_salt(id)
        .selected_text(label(*value))
        .width(150.0)
        .show_ui(ui, |ui| {
            for &c in choices {
                ui.selectable_value(value, c, label(c));
            }
        });
    before != *value
}

fn files_page(gui: &mut Gui, ui: &mut Ui) {
    let l = gui.lang;
    let Some(r) = gui.result.clone() else { return };
    let mut changed = false;
    let mut remove = None;
    ui.horizontal(|ui| {
        let hint = l.t("Search file names", "Dosya adlarında ara");
        changed |= search_box(ui, &mut gui.file_query, hint);
        let sizes = [0, 10 * MB, 100 * MB, 1024 * MB, 10 * 1024 * MB];
        changed |= size_choice(ui, "file-min", &mut gui.file_min, &sizes, l);
        ui.add_space(12.0);
        for (by, name) in [
            (FileSort::Size, l.t("Size", "Boyut")),
            (FileSort::Name, l.t("Name", "Ad")),
            (FileSort::Extension, l.t("Type", "Tür")),
        ] {
            if sort_header(ui, name, gui.file_sort == by) {
                gui.file_sort = by;
                changed = true;
            }
            ui.add_space(8.0);
        }
    });
    if changed {
        gui.update_files();
    }
    let shown = l.count(gui.file_rows.len() as u64);
    let kept = l.count(r.largest.len() as u64);
    let info = match l {
        Lang::En => {
            format!("{shown} of the {kept} largest files. Double-click shows a file in Explorer.")
        }
        Lang::Tr => format!(
            "En büyük {kept} dosyadan {shown} tanesi. Çift tıklayınca dosya, Dosya Gezgini'nde gösterilir."
        ),
    };
    note(ui, &info);
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().auto_shrink(false).show_rows(
        ui,
        46.0,
        gui.file_rows.len(),
        |ui, range| {
            for &i in &gui.file_rows[range] {
                file_row(ui, &r.largest[i], l, true, &mut remove);
            }
        },
    );
    if let Some(item) = remove {
        gui.ask_removal(item);
    }
}

fn types_page(gui: &mut Gui, ui: &mut Ui) {
    let l = gui.lang;
    let Some(r) = gui.result.clone() else { return };
    let total = r.totals.bytes;
    let info = format!(
        "{} {}",
        l.count(r.extensions.len() as u64),
        l.t(
            "file types, largest first",
            "dosya türü, en büyükten küçüğe"
        ),
    );
    note(ui, &info);
    let max = r.extensions.first().map_or(1, |e| e.bytes.max(1));
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().auto_shrink(false).show_rows(
        ui,
        38.0,
        r.extensions.len(),
        |ui, range| {
            for e in &r.extensions[range] {
                let (mut rect, _, p) = row(ui, 38.0);
                right(
                    &p,
                    take_right(&mut rect, 84.0),
                    &l.bytes(e.bytes),
                    theme::bold(13.5),
                    TEXT,
                );
                let share = l.percent(e.bytes, total);
                right(
                    &p,
                    take_right(&mut rect, 54.0),
                    &share,
                    theme::font(12.5),
                    MUTED,
                );
                let count = format!("{} {}", l.count(e.files), l.t("files", "dosya"));
                right(
                    &p,
                    take_right(&mut rect, 120.0),
                    &count,
                    theme::font(12.5),
                    MUTED,
                );
                let name = l.extension(&e.extension);
                left(
                    &p,
                    take_left(&mut rect, 150.0),
                    &name,
                    theme::font(14.0),
                    TEXT,
                );
                let bar = Rect::from_center_size(rect.center(), vec2(rect.width(), 6.0));
                meter(&p, bar, e.bytes as f32 / max as f32, ACCENT);
            }
        },
    );
}

fn duplicates_page(gui: &mut Gui, ui: &mut Ui) {
    let l = gui.lang;
    if let Some((job, progress)) = &gui.duplicate_job {
        let mut stop = false;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                heading(ui, l.phase(progress.phase));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    stop = button(ui, icon::CANCEL, l.t("Cancel", "İptal"), false).clicked();
                });
            });
            let share = progress.bytes_done as f32 / progress.bytes_total.max(1) as f32;
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
            meter(ui.painter(), rect, share, ACCENT);
            let info = format!(
                "{} {}  ·  {} {}  ·  {} / {}  ·  {}",
                l.count(progress.files_seen),
                l.t("files checked", "dosyaya bakıldı"),
                l.count(progress.candidates),
                l.t("candidates", "aday"),
                l.bytes(progress.bytes_done),
                l.bytes(progress.bytes_total),
                l.duration(progress.elapsed),
            );
            note(ui, &info);
            let (line, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
            left(
                ui.painter(),
                line,
                &progress.current,
                theme::font(12.0),
                MUTED,
            );
        });
        if stop {
            job.cancel.cancel();
        }
        return;
    }

    let mut start = false;
    ui.horizontal(|ui| {
        let label = if gui.duplicates.is_some() {
            l.t("Search again", "Yeniden ara")
        } else {
            l.t("Find duplicates", "Kopyaları bul")
        };
        start = button(ui, icon::COPY, label, gui.duplicates.is_none()).clicked();
        let mut sizes = vec![1, 64 * 1024, MB, 10 * MB, 100 * MB];
        if !sizes.contains(&gui.duplicate_min) {
            sizes.push(gui.duplicate_min);
            sizes.sort_unstable();
        }
        size_choice(ui, "dup-min", &mut gui.duplicate_min, &sizes, l);
    });
    if start {
        gui.start_duplicates();
        return;
    }
    let Some(report) = gui.duplicates.clone() else {
        ui.add_space(8.0);
        note(
            ui,
            l.t(
                "Finds files with exactly the same content. Nothing is removed unless you choose it.",
                "İçeriği birebir aynı olan dosyaları bulur. Sen seçmedikçe hiçbir şey silinmez.",
            ),
        );
        return;
    };
    let groups = l.count(report.groups.len() as u64);
    let wasted = l.bytes(report.wasted());
    let mut summary = match l {
        Lang::En => format!("{wasted} could be freed in {groups} groups of identical files"),
        Lang::Tr => format!("{groups} grup kopya dosyada {wasted} boşa harcanıyor"),
    };
    if report.status != Status::Completed {
        summary += &format!("  ·  {}", l.status(report.status));
    }
    heading(ui, &summary);
    if report.cloud_skipped > 0 {
        let n = l.count(report.cloud_skipped);
        let text = l.t(
            "online-only cloud files were skipped",
            "yalnızca bulutta duran dosya atlandı",
        );
        note(ui, &format!("{n} {text}"));
    }

    let mut toggle = None;
    let mut remove = None;
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().auto_shrink(false).show_rows(
        ui,
        44.0,
        gui.duplicate_rows.len(),
        |ui, range| {
            for &line in &gui.duplicate_rows[range] {
                let (mut rect, response, p) = row(ui, 44.0);
                match line {
                    DuplicateRow::Group(g) => {
                        let group = &report.groups[g];
                        let open = gui.open_groups.contains(&g);
                        let glyph = if open { icon::DOWN } else { icon::RIGHT };
                        left(
                            &p,
                            take_left(&mut rect, 16.0),
                            glyph,
                            theme::icons(11.0),
                            ACCENT,
                        );
                        right(
                            &p,
                            take_right(&mut rect, 84.0),
                            &l.bytes(group.wasted()),
                            theme::bold(13.5),
                            TEXT,
                        );
                        let copies = format!(
                            "{} × {}",
                            l.count(group.files.len() as u64),
                            l.bytes(group.size)
                        );
                        right(
                            &p,
                            take_right(&mut rect, 120.0),
                            &copies,
                            theme::font(12.5),
                            MUTED,
                        );
                        let name = group.files[0].path.file_name().unwrap_or_default();
                        left(
                            &p,
                            rect,
                            &text::path(Path::new(name)),
                            theme::font(14.0),
                            TEXT,
                        );
                        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            toggle = Some(g);
                        }
                    }
                    DuplicateRow::File(g, f) | DuplicateRow::Link(g, f, _) => {
                        let file = &report.groups[g].files[f];
                        rect.min.x += 30.0;
                        // Removing one of several hard links would free nothing.
                        let single = file.hard_links.is_empty();
                        let bin = response.id.with("remove");
                        let mut del = single && trash(ui, &mut rect, bin, remove_label(l));
                        let path = if let DuplicateRow::Link(_, _, n) = line {
                            rect.min.x += 24.0;
                            let text =
                                l.t("hard link, uses no space", "sabit bağlantı, yer kaplamaz");
                            right(
                                &p,
                                take_right(&mut rect, 190.0),
                                text,
                                theme::font(12.0),
                                MUTED,
                            );
                            &file.hard_links[n]
                        } else {
                            &file.path
                        };
                        two_lines(&p, rect, path);
                        del |= file_menu(&response, path, l);
                        if del {
                            let group = &report.groups[g];
                            let others = group.files.iter().filter(|o| o.path != file.path);
                            remove = Some(Removal {
                                path: path.clone(),
                                bytes: group.size,
                                files: None,
                                copies: Some(others.map(|o| o.path.clone()).collect()),
                            });
                        }
                        if response.double_clicked() {
                            reveal(path);
                        }
                        response.on_hover_text(text::path(path));
                    }
                }
            }
        },
    );
    if let Some(g) = toggle {
        if !gui.open_groups.remove(&g) {
            gui.open_groups.insert(g);
        }
        gui.list_duplicates();
    }
    if let Some(item) = remove {
        gui.ask_removal(item);
    }
}

fn errors_page(gui: &mut Gui, ui: &mut Ui) {
    let l = gui.lang;
    let scan: Option<&ScanResult> = gui.result.as_deref();
    let logs: Vec<&ErrorLog> = scan
        .map(|r| &r.errors)
        .into_iter()
        .chain(gui.duplicates.as_deref().map(|d| &d.errors))
        .collect();
    let total: u64 = logs.iter().map(|e| e.total()).sum();
    if total == 0 {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(icon::CHECK)
                    .font(theme::icons(18.0))
                    .color(ACCENT),
            );
            ui.label(l.t("Everything could be read.", "Her şey okunabildi."));
        });
        return;
    }
    note(
        ui,
        l.t(
            "These items are missing from the totals. Windows protects some system folders; that is normal.",
            "Bunlar toplamlara dahil değil. Windows bazı sistem klasörlerini korur, bu normaldir.",
        ),
    );
    ui.horizontal_wrapped(|ui| {
        for (kind, n) in logs.iter().flat_map(|e| &e.counts) {
            Frame::new()
                .fill(RAISED)
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::symmetric(12, 5))
                .show(ui, |ui| {
                    let text = format!("{}: {}", l.error_kind(*kind), l.count(*n));
                    ui.label(RichText::new(text).size(12.5));
                });
        }
    });
    let records: Vec<_> = logs.iter().flat_map(|e| &e.records).collect();
    if (records.len() as u64) < total {
        let shown = l.count(records.len() as u64);
        note(
            ui,
            &match l {
                Lang::En => format!("Details of the first {shown} are listed."),
                Lang::Tr => format!("İlk {shown} tanesinin ayrıntısı listeleniyor."),
            },
        );
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical()
        .auto_shrink(false)
        .show_rows(ui, 44.0, records.len(), |ui, range| {
            for e in &records[range] {
                let (mut rect, response, p) = row(ui, 44.0);
                right(
                    &p,
                    take_right(&mut rect, 230.0),
                    l.error_kind(e.kind),
                    theme::font(12.5),
                    WARN,
                );
                two_lines(&p, rect, &e.path);
                response.context_menu(|ui| {
                    if ui.button(l.t("Copy path", "Yolu kopyala")).clicked() {
                        ui.ctx().copy_text(e.path.to_string_lossy().into_owned());
                        ui.close();
                    }
                });
                response.on_hover_text(text::sanitize(&e.message));
            }
        });
}

fn toast(gui: &mut Gui, ctx: &egui::Context) {
    let l = gui.lang;
    let Some(t) = &gui.toast else { return };
    let mut close = false;
    egui::Area::new(egui::Id::unique("toast"))
        .anchor(Align2::RIGHT_BOTTOM, vec2(-20.0, -20.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            Frame::new()
                .fill(RAISED)
                .stroke(Stroke::new(1.0, if t.error { CRITICAL } else { ACCENT }))
                .corner_radius(theme::RADIUS)
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_max_width(420.0);
                    ui.horizontal(|ui| {
                        let (glyph, ink) = if t.error {
                            (icon::WARNING, CRITICAL)
                        } else {
                            (icon::CHECK, ACCENT)
                        };
                        ui.label(RichText::new(glyph).font(theme::icons(16.0)).color(ink));
                        ui.add(egui::Label::new(&t.text).wrap());
                        if let Some(path) = &t.path
                            && ui.button(l.t("Show", "Göster")).clicked()
                        {
                            reveal(path);
                            close = true;
                        }
                    });
                });
        });
    if close {
        gui.toast = None;
    }
}
