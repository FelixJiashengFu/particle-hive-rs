use std::sync::Arc;

use egui::{
    epaint::CornerRadius, Color32, FontData, FontDefinitions, FontFamily, Frame, Margin, Stroke,
    TextStyle, Ui, Vec2,
};

use crate::app_state::sample_colormap_rgb;
use crate::cli::ColormapChoice;
use crate::ui::i18n::UiLang;

// Liquid Glass Studio palette: dark glass over a deep navy scene, white text, one cool accent.
// (`BG_OBSIDIAN` is the window's clear colour and the screenshot fallback.)
pub const BG_OBSIDIAN: Color32 = Color32::from_rgb(9, 12, 19);

/// The one accent: a cool glass blue.
pub const ACCENT: Color32 = Color32::from_rgb(110, 200, 255);
pub const ACCENT_CYAN: Color32 = ACCENT;
pub const ACCENT_CYAN_DIM: Color32 = Color32::from_rgba_premultiplied(22, 52, 72, 150);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(255, 196, 92);
pub const ACCENT_AMBER_DIM: Color32 = Color32::from_rgba_premultiplied(70, 50, 18, 150);
pub const ACCENT_EMERALD: Color32 = Color32::from_rgb(72, 222, 160);
pub const ACCENT_EMERALD_DIM: Color32 = Color32::from_rgba_premultiplied(16, 60, 44, 150);
pub const ACCENT_ROSE: Color32 = Color32::from_rgb(255, 112, 132);
pub const ACCENT_ROSE_DIM: Color32 = Color32::from_rgba_premultiplied(76, 22, 32, 150);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(236, 241, 248);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(170, 182, 200);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(122, 136, 158);

/// A white wash for controls on glass (premultiplied).
pub const fn white_wash(alpha: u8) -> Color32 {
    Color32::from_rgba_premultiplied(alpha, alpha, alpha, alpha)
}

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

/// Applies the Liquid Glass Studio theme: translucent controls meant to sit on glass, large
/// radii, white text, CJK fallback fonts.
pub fn apply_studio_theme(ctx: &egui::Context) {
    let _ = install_cjk_fonts(ctx);
    ctx.set_theme(egui::Theme::Dark);

    let mut visuals = egui::Visuals::dark();
    visuals.dark_mode = true;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.weak_text_color = Some(TEXT_SECONDARY);
    visuals.hyperlink_color = ACCENT;
    visuals.warn_fg_color = ACCENT_AMBER;
    visuals.error_fg_color = ACCENT_ROSE;

    // Panels and cards are glass drawn under egui: egui itself paints no panel background.
    visuals.panel_fill = Color32::TRANSPARENT;
    // Popups, menus and tooltips float above the glass: dark, nearly opaque, rounded.
    visuals.window_fill = Color32::from_rgba_premultiplied(18, 23, 33, 244);
    visuals.extreme_bg_color = Color32::from_rgba_premultiplied(5, 7, 11, 150);
    visuals.faint_bg_color = white_wash(8);
    visuals.text_edit_bg_color = Some(Color32::from_rgba_premultiplied(4, 6, 10, 160));

    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.menu_corner_radius = CornerRadius::same(12);
    visuals.window_stroke = Stroke::new(1.0, white_wash(30));
    visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    visuals.popup_shadow = visuals.window_shadow;

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(110, 200, 255, 70);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.slider_trailing_fill = true;
    visuals.handle_shape = egui::style::HandleShape::Circle;

    let radius = CornerRadius::same(9);
    visuals.widgets.noninteractive.bg_fill = Color32::TRANSPARENT;
    visuals.widgets.noninteractive.weak_bg_fill = white_wash(6);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, white_wash(22));
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_SECONDARY);
    visuals.widgets.noninteractive.corner_radius = radius;

    visuals.widgets.inactive.bg_fill = white_wash(18);
    visuals.widgets.inactive.weak_bg_fill = white_wash(14);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, white_wash(14));
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = radius;

    visuals.widgets.hovered.bg_fill = white_wash(30);
    visuals.widgets.hovered.weak_bg_fill = white_wash(26);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, white_wash(46));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = radius;
    visuals.widgets.hovered.expansion = 1.0;

    visuals.widgets.active.bg_fill = Color32::from_rgba_premultiplied(40, 74, 98, 200);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgba_premultiplied(40, 74, 98, 200);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    visuals.widgets.active.corner_radius = radius;

    visuals.widgets.open.bg_fill = white_wash(30);
    visuals.widgets.open.weak_bg_fill = white_wash(26);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, white_wash(46));
    visuals.widgets.open.corner_radius = radius;

    ctx.set_visuals_of(egui::Theme::Dark, visuals);

    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = Vec2::new(7.0, 6.0);
        style.spacing.button_padding = Vec2::new(10.0, 4.0);
        style.spacing.slider_width = 140.0;
        style.spacing.interact_size.y = 22.0;
        style.spacing.menu_margin = Margin::same(8);
        style.spacing.window_margin = Margin::same(10);
        style.spacing.combo_width = 120.0;
        style.text_styles.insert(
            TextStyle::Body,
            egui::FontId::new(13.5, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Button,
            egui::FontId::new(13.5, FontFamily::Proportional),
        );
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

/// A card inside a glass panel: a faint white wash and hairline (the accent when selected).
pub fn card_frame(selected: bool) -> Frame {
    Frame::new()
        .fill(if selected {
            white_wash(18)
        } else {
            white_wash(9)
        })
        .stroke(Stroke::new(
            1.0,
            if selected {
                ACCENT.gamma_multiply(0.85)
            } else {
                white_wash(16)
            },
        ))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(11, 9))
}

/// A quiet uppercase section header, as glass sidebars title their groups.
pub fn section_header(ui: &mut Ui, title: &str) {
    ui.add_space(8.0);
    ui.label(
        egui::RichText::new(title.to_uppercase())
            .size(10.5)
            .strong()
            .extra_letter_spacing(0.6)
            .color(TEXT_MUTED),
    );
    ui.add_space(2.0);
}

/// A compact pill badge (`2D`, `3D`, `(*)`, `PBC`, …).
pub fn pill_badge(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, fg.linear_multiply(0.35)))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(7, 1))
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

/// Formats a legend bound compactly (`0.0123`, `12.3`, `1.2e4`).
pub fn format_legend_value(v: f32) -> String {
    if !v.is_finite() {
        return "–".to_string();
    }
    let a = v.abs();
    if a != 0.0 && !(1e-3..1e4).contains(&a) {
        format!("{v:.2e}")
    } else if a >= 100.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.3}")
    }
}

/// A rounded scientific colormap bar, with the data range it currently spans under it
/// (`range = None`: the shader's automatic 0..1 normalisation, labelled as such).
pub fn colormap_legend_bar(
    ui: &mut Ui,
    colormap: ColormapChoice,
    lang: UiLang,
    range: Option<(f32, f32)>,
) {
    let desired = Vec2::new(ui.available_width().max(120.0), 14.0);
    let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
    let painter = ui.painter_at(rect);

    let steps = 64;
    let mut mesh = egui::Mesh::default();
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let rgb = sample_colormap_rgb(colormap, t);
        let col = Color32::from_rgb(
            (rgb[0] * 255.0).round() as u8,
            (rgb[1] * 255.0).round() as u8,
            (rgb[2] * 255.0).round() as u8,
        );
        let x = rect.left() + t * rect.width();
        mesh.colored_vertex(egui::pos2(x, rect.top()), col);
        mesh.colored_vertex(egui::pos2(x, rect.bottom()), col);
        if i > 0 {
            let b = (2 * i) as u32;
            mesh.add_triangle(b - 2, b - 1, b);
            mesh.add_triangle(b - 1, b + 1, b);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
    // Round the ends by painting the panel's darkness over the corners' outside.
    painter.rect_stroke(
        rect,
        CornerRadius::same(7),
        Stroke::new(1.0, white_wash(40)),
        egui::StrokeKind::Inside,
    );

    let (lo, hi) = match range {
        Some((lo, hi)) => (format_legend_value(lo), format_legend_value(hi)),
        None => ("0".to_string(), "1".to_string()),
    };
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(format!("{} {lo}", lang.tr("最小", "min")))
                .size(10.5)
                .monospace()
                .color(TEXT_MUTED),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(format!("{hi} {}", lang.tr("最大", "max")))
                    .size(10.5)
                    .monospace()
                    .color(TEXT_MUTED),
            );
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legend_values_are_compact_and_safe() {
        assert_eq!(format_legend_value(0.0), "0.000");
        assert_eq!(format_legend_value(1.23456), "1.235");
        assert_eq!(format_legend_value(123.456), "123.5");
        assert_eq!(format_legend_value(12345.0), "1.23e4");
        assert_eq!(format_legend_value(0.000_12), "1.20e-4");
        assert_eq!(format_legend_value(f32::NAN), "–");
    }
}
