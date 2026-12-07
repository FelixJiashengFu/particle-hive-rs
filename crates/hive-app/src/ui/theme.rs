use std::sync::Arc;

use egui::{
    epaint::CornerRadius, Color32, FontData, FontDefinitions, FontFamily, Frame, Margin, Stroke,
    TextStyle, Ui, Vec2,
};

use crate::app_state::sample_colormap_rgb;
use crate::cli::ColormapChoice;
use crate::ui::i18n::UiLang;

// Dark Scientific Studio Palette
pub const BG_OBSIDIAN: Color32 = Color32::from_rgb(9, 13, 20);
pub const BG_PANEL: Color32 = Color32::from_rgb(15, 22, 33);
pub const BG_CARD: Color32 = Color32::from_rgb(21, 30, 44);
pub const BG_WIDGET: Color32 = Color32::from_rgb(28, 39, 58);
pub const BG_WIDGET_HOVER: Color32 = Color32::from_rgb(38, 52, 76);

pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(38, 51, 72);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(58, 78, 108);

pub const ACCENT_CYAN: Color32 = Color32::from_rgb(56, 189, 248);
pub const ACCENT_CYAN_DIM: Color32 = Color32::from_rgba_premultiplied(14, 58, 82, 220);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(245, 158, 11);
pub const ACCENT_AMBER_DIM: Color32 = Color32::from_rgba_premultiplied(78, 48, 8, 220);
pub const ACCENT_EMERALD: Color32 = Color32::from_rgb(16, 185, 129);
pub const ACCENT_EMERALD_DIM: Color32 = Color32::from_rgba_premultiplied(8, 66, 48, 220);
pub const ACCENT_ROSE: Color32 = Color32::from_rgb(244, 63, 94);
pub const ACCENT_ROSE_DIM: Color32 = Color32::from_rgba_premultiplied(76, 18, 32, 220);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(226, 232, 240);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(148, 163, 184);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(100, 116, 139);

const CJK_FONT_CANDIDATES: &[&str] = &[
    // Windows
    r"C:\Windows\Fonts\msyh.ttc",
    r"C:\Windows\Fonts\msyhbd.ttc",
    r"C:\Windows\Fonts\Deng.ttf",
    r"C:\Windows\Fonts\simhei.ttf",
    r"C:\Windows\Fonts\simsun.ttc",
    // macOS
    "/System/Library/Fonts/PingFang.ttc",
    "/System/Library/Fonts/STHeiti Medium.ttc",
    "/System/Library/Fonts/Hiragino Sans GB.ttc",
    "/Library/Fonts/Arial Unicode.ttf",
    // Linux
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
];

/// Probes OS CJK font paths and installs the first available font as a fallback for both
/// `Proportional` and `Monospace` while preserving egui's built-in Latin/Monospace fonts first.
pub fn install_cjk_fonts(ctx: &egui::Context) -> Option<&'static str> {
    for &path in CJK_FONT_CANDIDATES {
        if let Ok(bytes) = std::fs::read(path) {
            if bytes.is_empty() {
                continue;
            }
            let mut fonts = FontDefinitions::default();
            fonts.font_data.insert(
                "cjk_fallback".to_owned(),
                Arc::new(FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .push("cjk_fallback".to_owned());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("cjk_fallback".to_owned());
            ctx.set_fonts(fonts);
            log::info!("Loaded CJK fallback font from `{path}`");
            return Some(path);
        }
    }
    log::warn!("No OS CJK fallback font found; Chinese glyphs may rely on system font provider");
    None
}

/// Applies the Dark Scientific Studio theme across egui's Dark visuals, spacing, and CJK fallback fonts.
pub fn apply_studio_theme(ctx: &egui::Context) {
    let _ = install_cjk_fonts(ctx);
    ctx.set_theme(egui::Theme::Dark);

    let mut visuals = egui::Visuals::dark();
    visuals.dark_mode = true;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.weak_text_color = Some(TEXT_SECONDARY);
    visuals.hyperlink_color = ACCENT_CYAN;
    visuals.warn_fg_color = ACCENT_AMBER;
    visuals.error_fg_color = ACCENT_ROSE;

    visuals.panel_fill = BG_PANEL;
    visuals.window_fill = BG_CARD;
    visuals.extreme_bg_color = BG_OBSIDIAN;
    visuals.faint_bg_color = BG_CARD;
    visuals.text_edit_bg_color = Some(BG_OBSIDIAN);

    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(6);
    visuals.window_stroke = Stroke::new(1.0, BORDER_SUBTLE);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 56);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT_CYAN);

    visuals.widgets.noninteractive.bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_SECONDARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(5);

    visuals.widgets.inactive.bg_fill = BG_WIDGET;
    visuals.widgets.inactive.weak_bg_fill = BG_WIDGET;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(5);

    visuals.widgets.hovered.bg_fill = BG_WIDGET_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_WIDGET_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT_CYAN);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(5);

    visuals.widgets.active.bg_fill = ACCENT_CYAN_DIM;
    visuals.widgets.active.weak_bg_fill = ACCENT_CYAN_DIM;
    visuals.widgets.active.bg_stroke = Stroke::new(1.5, ACCENT_CYAN);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(5);

    visuals.widgets.open.bg_fill = BG_WIDGET_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, ACCENT_CYAN);
    visuals.widgets.open.corner_radius = CornerRadius::same(5);

    ctx.set_visuals_of(egui::Theme::Dark, visuals);

    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = Vec2::new(6.0, 5.0);
        style.spacing.button_padding = Vec2::new(8.0, 4.0);
        style.spacing.slider_width = 138.0;
        style.text_styles.insert(
            TextStyle::Monospace,
            egui::FontId::new(12.0, FontFamily::Monospace),
        );
        style.text_styles.insert(
            TextStyle::Small,
            egui::FontId::new(11.0, FontFamily::Proportional),
        );
    });
}

/// Framed card container matching the dark scientific studio aesthetic.
pub fn card_frame(selected: bool) -> Frame {
    Frame::new()
        .fill(BG_CARD)
        .stroke(Stroke::new(
            if selected { 1.5 } else { 1.0 },
            if selected { ACCENT_CYAN } else { BORDER_SUBTLE },
        ))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(8))
}

/// Draws a crisp uppercase section header with a subtle bottom hairline.
pub fn section_header(ui: &mut Ui, title: &str) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(title.to_uppercase())
                .size(11.0)
                .strong()
                .color(ACCENT_CYAN),
        );
    });
    ui.separator();
}

/// Draws a compact pill badge (`2D`, `3D`, `(*)`, `PBC`, etc.).
pub fn pill_badge(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, fg.linear_multiply(0.45)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(text)
                    .size(10.5)
                    .strong()
                    .monospace()
                    .color(fg),
            );
        });
}

/// Draws a continuous multi-stop scientific colormap gradient bar with min/max labels.
pub fn colormap_legend_bar(ui: &mut Ui, colormap: ColormapChoice, lang: UiLang) {
    let desired = Vec2::new(ui.available_width().max(120.0), 16.0);
    let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
    let painter = ui.painter_at(rect);

    let steps = 48;
    for i in 0..steps {
        let t0 = i as f32 / steps as f32;
        let t1 = (i + 1) as f32 / steps as f32;
        let rgb = sample_colormap_rgb(colormap, 0.5 * (t0 + t1));
        let col = Color32::from_rgb(
            (rgb[0] * 255.0).round() as u8,
            (rgb[1] * 255.0).round() as u8,
            (rgb[2] * 255.0).round() as u8,
        );
        let x0 = rect.left() + t0 * rect.width();
        let x1 = rect.left() + t1 * rect.width() + 0.5;
        painter.rect_filled(
            egui::Rect::from_min_max(egui::pos2(x0, rect.top()), egui::pos2(x1, rect.bottom())),
            0.0,
            col,
        );
    }
    painter.rect_stroke(
        rect,
        CornerRadius::same(3),
        Stroke::new(1.0, BORDER_STRONG),
        egui::StrokeKind::Inside,
    );

    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(lang.tr("最小值 (0.0)", "min (0.0)"))
                .size(10.0)
                .monospace()
                .color(TEXT_MUTED),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(lang.tr("最大值 (1.0)", "max (1.0)"))
                    .size(10.0)
                    .monospace()
                    .color(TEXT_MUTED),
            );
        });
    });
}
