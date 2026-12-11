//! The Appearance tab: thirty themes on painted swatch cards (filtered by group, as in Yejian
//! PDF's background picker), accents, light/dark panels, a custom backdrop and the glass.

use egui::{
    epaint::{Mesh, Vertex, WHITE_UV},
    Color32, CornerRadius, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Slider, Stroke, Ui,
    Vec2,
};
use hive_gpu::BackdropPattern;

use crate::app_state::{SingleKeyShortcutMode, StudioState};
use crate::ui::glass;
use crate::ui::i18n::UiLang;
use crate::ui::theme::{
    accent, compact_button, labeled_row, section_header, strong, text_muted, text_secondary, wash,
};
use crate::ui::themes::{
    color32, find_theme, Accent, AppearanceState, CustomBackdrop, ThemeGroup, ThemePreset, UiTone,
    CUSTOM_THEME_ID, THEMES,
};
use crate::ui::toasts::{ToastPrefs, MAX_TIMEOUT_SCALE, MIN_TIMEOUT_SCALE};
use crate::ui::visuals_tab::srgb_edit;

/// The name of a pattern in the custom backdrop editor.
pub fn pattern_label(p: BackdropPattern, lang: UiLang) -> &'static str {
    use BackdropPattern as P;
    match p {
        P::None => lang.tr("无", "None"),
        P::Grid => lang.tr("网格", "Grid"),
        P::Linen => lang.tr("亚麻织纹", "Linen"),
        P::PaperGrain => lang.tr("纸纹", "Paper grain"),
        P::Marble => lang.tr("大理石", "Marble"),
        P::WoodDesk => lang.tr("木纹", "Wood"),
        P::Terrazzo => lang.tr("水磨石", "Terrazzo"),
        P::Charcoal => lang.tr("炭笔", "Charcoal"),
        P::StarrySky => lang.tr("星空", "Stars"),
        P::Candlelight => lang.tr("烛光", "Candlelight"),
        P::RainWindow => lang.tr("雨痕", "Rain"),
        P::Tundra => lang.tr("薄雾", "Mist"),
        P::Sunset => lang.tr("落日", "Sunset"),
        P::BlankSpace => lang.tr("留白", "Blank space"),
    }
}

pub fn theme_name(t: &ThemePreset, lang: UiLang) -> &'static str {
    lang.tr(t.name_zh, t.name_en)
}

/// Renders the Appearance tab.
pub fn show_appearance_tab(ui: &mut Ui, state: &mut StudioState) {
    let lang = state.chrome.lang;
    ScrollArea::vertical()
        .id_salt("appearance_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            section_header(ui, lang.tr("界面字体", "Interface font"));
            ui.horizontal_wrapped(|ui| {
                for face in super::themes::InterfaceFont::ALL {
                    if ui
                        .selectable_value(
                            &mut state.appearance.interface_font,
                            face,
                            face.label(lang),
                        )
                        .changed()
                    {
                        ui.ctx().request_repaint();
                    }
                }
            });
            ui.label(
                RichText::new("粒子 · Particles · Частинки")
                    .size(17.0)
                    .color(strong()),
            );
            ui.add_space(4.0);
            section_header(ui, lang.tr("主题与背景", "Theme & backdrop"));
            filter_chips(ui, lang, &mut state.chrome.theme_filter);
            ui.add_space(4.0);
            theme_grid(ui, lang, &mut state.appearance, state.chrome.theme_filter);

            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let current = match find_theme(&state.appearance.theme_id) {
                    Some(t) if state.appearance.theme_id != CUSTOM_THEME_ID => {
                        format!(
                            "{} · {}",
                            theme_name(t, lang),
                            lang.tr(t.desc_zh, t.desc_en)
                        )
                    }
                    _ => lang.tr("自定义背景", "Custom backdrop").to_string(),
                };
                ui.add(
                    egui::Label::new(RichText::new(current).size(11.5).color(text_secondary()))
                        .truncate(),
                );
            });
            ui.horizontal(|ui| {
                if compact_button(ui, lang.tr("🎲 随机主题", "🎲 Surprise me"))
                    .on_hover_text(lang.tr("随机换一个内置主题", "Pick a random built-in theme"))
                    .clicked()
                {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.subsec_nanos() as usize)
                        .unwrap_or(7);
                    let cur = THEMES
                        .iter()
                        .position(|t| t.id == state.appearance.theme_id)
                        .unwrap_or(0);
                    // Never the same one twice in a row.
                    let next = (cur + 1 + now % (THEMES.len() - 1)) % THEMES.len();
                    state.appearance.theme_id = THEMES[next].id.to_string();
                }
                if compact_button(ui, lang.tr("恢复默认", "Reset"))
                    .on_hover_text(lang.tr(
                        "回到深空主题、跟随主题的强调色",
                        "Back to Deep Space with the theme's accent",
                    ))
                    .clicked()
                {
                    let custom = state.appearance.custom;
                    state.appearance = AppearanceState {
                        custom,
                        ..Default::default()
                    };
                }
            });

            section_header(ui, lang.tr("强调色与面板", "Accent & panels"));
            accent_row(ui, lang, &mut state.appearance);
            ui.add_space(4.0);
            labeled_row(ui, lang.tr("面板明暗", "Panels"), |ui, _label_id| {
                for (tone, label) in [
                    (UiTone::Auto, lang.tr("跟随背景", "Match")),
                    (UiTone::Dark, lang.tr("深色", "Dark")),
                    (UiTone::Light, lang.tr("浅色", "Light")),
                ] {
                    ui.selectable_value(&mut state.appearance.tone, tone, label);
                }
            });
            labeled_row(ui, lang.tr("纹理强度", "Texture"), |ui, label_id| {
                ui.add(Slider::new(
                    &mut state.appearance.pattern_strength,
                    0.0..=2.0,
                ))
                .labelled_by(label_id)
                .on_hover_text(lang.tr(
                    "纹理与氛围图案的浓淡（×）",
                    "How strongly textures and atmospheres show (×)",
                ));
            });
            labeled_row(ui, lang.tr("柔光强度", "Glow"), |ui, label_id| {
                ui.add(Slider::new(&mut state.appearance.glow_strength, 0.0..=2.0))
                    .labelled_by(label_id);
            });

            section_header(ui, lang.tr("自定义背景", "Custom backdrop"));
            custom_editor(ui, lang, &mut state.appearance);

            section_header(ui, lang.tr("液态玻璃", "Liquid glass"));
            glass_editor(ui, lang, state);

            section_header(ui, lang.tr("通知", "Notifications"));
            notifications_editor(ui, lang, &mut state.chrome.toast_prefs);
            ui.add_space(8.0);
        });
}

fn filter_chips(ui: &mut Ui, lang: UiLang, filter: &mut Option<ThemeGroup>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        let chip = |ui: &mut Ui, label: &str, on: bool| -> bool {
            let fg = if on { strong() } else { text_secondary() };
            let fill = if on {
                let a = accent();
                Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), 70)
            } else {
                wash(10)
            };
            ui.add(
                egui::Button::new(RichText::new(label).size(12.0).color(fg))
                    .fill(fill)
                    .stroke(Stroke::new(1.0, if on { accent() } else { wash(18) }))
                    .corner_radius(11),
            )
            .clicked()
        };
        if chip(ui, lang.tr("全部", "All"), filter.is_none()) {
            *filter = None;
        }
        for g in ThemeGroup::ALL {
            if chip(ui, g.label(lang), *filter == Some(g)) {
                *filter = Some(g);
            }
        }
    });
}

fn theme_grid(ui: &mut Ui, lang: UiLang, a: &mut AppearanceState, filter: Option<ThemeGroup>) {
    let themes: Vec<&ThemePreset> = THEMES
        .iter()
        .filter(|t| filter.is_none_or(|g| t.group == g))
        .collect();
    let cols = if ui.available_width() > 420.0 { 4 } else { 3 };
    let gap = 7.0;
    let w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).max(60.0);
    let h = w * 0.52 + 22.0;
    for chunk in themes.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for t in chunk {
                let selected = a.theme_id == t.id;
                let backdrop = CustomBackdrop::from_preset(t);
                let resp = swatch_card(
                    ui,
                    Vec2::new(w, h),
                    &backdrop,
                    theme_name(t, lang),
                    t.dark,
                    selected,
                    t.group as usize * 31 + t.id.len(),
                );
                if resp.on_hover_text(lang.tr(t.desc_zh, t.desc_en)).clicked() {
                    a.theme_id = t.id.to_string();
                }
            }
        });
        ui.add_space(gap - ui.spacing().item_spacing.y);
    }
    if filter.is_none() {
        // The custom backdrop has a card of its own, at the end.
        ui.horizontal(|ui| {
            let selected = a.theme_id == CUSTOM_THEME_ID;
            let custom = a.custom;
            let resp = swatch_card(
                ui,
                Vec2::new(w, h),
                &custom,
                lang.tr("自定义", "Custom"),
                custom.is_dark(),
                selected,
                99,
            );
            if resp
                .on_hover_text(lang.tr("下方可编辑的自定义背景", "The backdrop you edit below"))
                .clicked()
            {
                a.theme_id = CUSTOM_THEME_ID.to_string();
            }
        });
    }
}

/// A theme card: the backdrop painted in miniature (gradient, glow and a hint of its pattern),
/// its name, and a dot saying whether its panels are light or dark.
fn swatch_card(
    ui: &mut Ui,
    size: Vec2,
    b: &CustomBackdrop,
    name: &str,
    dark: bool,
    selected: bool,
    seed: usize,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    glass::a11y_selected(&resp, egui::Role::RadioButton, selected, name);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let painter = ui.painter_at(rect.expand(4.0));
    let preview = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.bottom() - 20.0));
    let radius = 9.0;
    painter.add(gradient_rounded_rect(preview, radius, b.stops));
    // Glow: a few soft discs.
    if b.glow[3] > 0.01 {
        let c = preview.center_top() + Vec2::new(0.0, preview.height() * 0.32);
        for k in 0..5 {
            let t = k as f32 / 5.0;
            let a = b.glow[3] * 0.32 * (1.0 - t);
            painter.circle_filled(
                c,
                preview.height() * (0.18 + 0.16 * k as f32),
                Color32::from_rgba_unmultiplied(
                    (b.glow[0] * 255.0) as u8,
                    (b.glow[1] * 255.0) as u8,
                    (b.glow[2] * 255.0) as u8,
                    (a * 255.0) as u8,
                ),
            );
        }
    }
    let inner = ui.painter_at(preview.shrink(2.5));
    paint_pattern_hint(&inner, preview.shrink(2.5), b, seed);

    let hovered = resp.hovered();
    let rim = if selected {
        Stroke::new(2.0, accent())
    } else if hovered {
        Stroke::new(1.2, wash(60))
    } else {
        Stroke::new(1.0, wash(26))
    };
    painter.rect_stroke(
        preview,
        CornerRadius::same(radius as u8),
        rim,
        egui::StrokeKind::Inside,
    );
    if selected {
        let c = Pos2::new(preview.right() - 10.0, preview.top() + 10.0);
        painter.circle_filled(c, 7.5, accent());
        let ink = if accent().intensity() > 0.6 {
            Color32::from_rgb(12, 14, 18)
        } else {
            Color32::WHITE
        };
        painter.add(Shape::line(
            vec![
                c + Vec2::new(-3.2, 0.2),
                c + Vec2::new(-0.8, 2.6),
                c + Vec2::new(3.4, -2.4),
            ],
            Stroke::new(1.6, ink),
        ));
    }
    // Name and polarity.
    let label_y = preview.bottom() + 10.0;
    let dot = Pos2::new(rect.left() + 5.0, label_y);
    painter.circle(
        dot,
        3.6,
        color32(b.stops[1]),
        Stroke::new(
            1.0,
            if dark {
                wash(80)
            } else {
                Color32::from_black_alpha(90)
            },
        ),
    );
    painter.text(
        Pos2::new(rect.left() + 12.0, label_y),
        egui::Align2::LEFT_CENTER,
        name,
        egui::FontId::proportional(11.5),
        if selected { strong() } else { text_secondary() },
    );
    glass::paint_focus_ring_rect(&painter, &resp, rect.expand(0.5), radius + 1.0);
    resp
}

/// A rounded rectangle filled with a three-stop vertical gradient (convex: a triangle fan).
fn gradient_rounded_rect(rect: Rect, radius: f32, stops: [[f32; 3]; 3]) -> Shape {
    let r = radius.min(rect.height() * 0.5).min(rect.width() * 0.5);
    let color_at = |y: f32| -> Color32 {
        let t = ((y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let (a, b, k) = if t < 0.5 {
            (stops[0], stops[1], t * 2.0)
        } else {
            (stops[1], stops[2], (t - 0.5) * 2.0)
        };
        color32([
            a[0] + (b[0] - a[0]) * k,
            a[1] + (b[1] - a[1]) * k,
            a[2] + (b[2] - a[2]) * k,
        ])
    };
    let mut outline: Vec<Pos2> = Vec::with_capacity(32);
    let corners = [
        (
            Pos2::new(rect.right() - r, rect.top() + r),
            -std::f32::consts::FRAC_PI_2,
        ),
        (Pos2::new(rect.right() - r, rect.bottom() - r), 0.0),
        (
            Pos2::new(rect.left() + r, rect.bottom() - r),
            std::f32::consts::FRAC_PI_2,
        ),
        (
            Pos2::new(rect.left() + r, rect.top() + r),
            std::f32::consts::PI,
        ),
    ];
    for (i, (c, a0)) in corners.iter().enumerate() {
        for k in 0..=6 {
            let a = a0 + std::f32::consts::FRAC_PI_2 * k as f32 / 6.0;
            outline.push(*c + Vec2::new(a.cos(), a.sin()) * r);
        }
        // Points at mid-height on the sides, so the middle stop lands exactly there.
        if i == 0 {
            outline.push(Pos2::new(rect.right(), rect.center().y));
        } else if i == 2 {
            outline.push(Pos2::new(rect.left(), rect.center().y));
        }
    }
    let mut mesh = Mesh::default();
    let center = rect.center();
    mesh.vertices.push(Vertex {
        pos: center,
        uv: WHITE_UV,
        color: color_at(center.y),
    });
    for p in &outline {
        mesh.vertices.push(Vertex {
            pos: *p,
            uv: WHITE_UV,
            color: color_at(p.y),
        });
    }
    let n = outline.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    Shape::mesh(mesh)
}

/// A tiny deterministic generator for pattern hints.
struct Lcg(u32);
impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// A few strokes that say which pattern a backdrop has; not the shader, just its gist.
fn paint_pattern_hint(p: &egui::Painter, r: Rect, b: &CustomBackdrop, seed: usize) {
    use BackdropPattern as P;
    let strength = b.pattern_color[3];
    if strength < 0.02 {
        return;
    }
    let col = |a: f32| {
        Color32::from_rgba_unmultiplied(
            (b.pattern_color[0] * 255.0) as u8,
            (b.pattern_color[1] * 255.0) as u8,
            (b.pattern_color[2] * 255.0) as u8,
            ((a * strength).clamp(0.0, 1.0) * 255.0) as u8,
        )
    };
    let mut rng = Lcg((seed as u32).wrapping_mul(2_654_435_761).wrapping_add(17));
    let pt = |rng: &mut Lcg| {
        Pos2::new(
            r.left() + rng.next() * r.width(),
            r.top() + rng.next() * r.height(),
        )
    };
    match b.pattern_kind() {
        P::None | P::BlankSpace => {}
        P::Grid => {
            let step = 9.0;
            let mut x = r.left() + step;
            while x < r.right() {
                p.line_segment(
                    [Pos2::new(x, r.top()), Pos2::new(x, r.bottom())],
                    Stroke::new(0.6, col(0.7)),
                );
                x += step;
            }
            let mut y = r.top() + step;
            while y < r.bottom() {
                p.line_segment(
                    [Pos2::new(r.left(), y), Pos2::new(r.right(), y)],
                    Stroke::new(0.6, col(0.7)),
                );
                y += step;
            }
        }
        P::Linen => {
            let mut y = r.top() + 2.0;
            while y < r.bottom() {
                p.line_segment(
                    [Pos2::new(r.left(), y), Pos2::new(r.right(), y)],
                    Stroke::new(0.7, col(0.55)),
                );
                y += 3.0;
            }
            let mut x = r.left() + 2.0;
            while x < r.right() {
                p.line_segment(
                    [Pos2::new(x, r.top()), Pos2::new(x, r.bottom())],
                    Stroke::new(0.5, col(0.35)),
                );
                x += 4.0;
            }
        }
        P::PaperGrain => {
            for _ in 0..60 {
                let a = pt(&mut rng);
                let d = Vec2::new(rng.next() - 0.5, rng.next() - 0.5) * 7.0;
                p.line_segment([a, a + d], Stroke::new(0.6, col(0.6)));
            }
        }
        P::Marble => {
            for k in 0..3 {
                let y0 = r.top() + r.height() * (0.2 + 0.3 * k as f32);
                let pts: Vec<Pos2> = (0..=24)
                    .map(|i| {
                        let t = i as f32 / 24.0;
                        Pos2::new(
                            r.left() + t * r.width(),
                            y0 + (t * 9.0 + k as f32).sin() * 5.0 + (t * 23.0).sin() * 1.5,
                        )
                    })
                    .collect();
                p.add(Shape::line(pts, Stroke::new(0.9, col(0.85))));
            }
        }
        P::WoodDesk => {
            let mut y = r.top() + 3.0;
            let mut k = 0.0;
            while y < r.bottom() {
                let pts: Vec<Pos2> = (0..=20)
                    .map(|i| {
                        let t = i as f32 / 20.0;
                        Pos2::new(r.left() + t * r.width(), y + (t * 6.0 + k).sin() * 1.6)
                    })
                    .collect();
                p.add(Shape::line(pts, Stroke::new(1.0, col(0.9))));
                y += 5.0;
                k += 1.3;
            }
        }
        P::Terrazzo => {
            for _ in 0..22 {
                let c = pt(&mut rng);
                let tone = 0.55 + rng.next() * 0.45;
                p.circle_filled(c, 1.0 + rng.next() * 2.2, col(tone));
            }
        }
        P::Charcoal => {
            for _ in 0..5 {
                let c = pt(&mut rng);
                p.circle_filled(c, 6.0 + rng.next() * 10.0, col(0.35));
            }
        }
        P::StarrySky => {
            for _ in 0..34 {
                let c = pt(&mut rng);
                let big = rng.next();
                p.circle_filled(c, 0.5 + big * big * 1.4, col(0.6 + big * 0.4));
            }
        }
        P::Candlelight => {
            let c = Pos2::new(r.center().x, r.bottom() - r.height() * 0.15);
            for k in 0..6 {
                p.circle_filled(c, 4.0 + 6.0 * k as f32, col(0.26 * (1.0 - k as f32 / 6.0)));
            }
            p.circle_filled(c, 2.2, col(1.0));
        }
        P::RainWindow => {
            for _ in 0..16 {
                let a = pt(&mut rng);
                let len = 4.0 + rng.next() * 12.0;
                p.line_segment([a, a + Vec2::new(0.4, len)], Stroke::new(0.8, col(0.75)));
                p.circle_filled(a + Vec2::new(0.4, len), 1.1, col(0.9));
            }
        }
        P::Tundra => {
            for k in 0..4 {
                let y = r.top() + r.height() * (0.35 + 0.17 * k as f32);
                p.rect_filled(
                    Rect::from_min_max(Pos2::new(r.left(), y), Pos2::new(r.right(), y + 3.0)),
                    1.5,
                    col(0.3),
                );
            }
        }
        P::Sunset => {
            let horizon = r.top() + r.height() * 0.72;
            let c = Pos2::new(r.center().x, horizon);
            for k in 0..5 {
                p.circle_filled(c, 5.0 + 5.0 * k as f32, col(0.22 * (1.0 - k as f32 / 5.0)));
            }
            p.circle_filled(c, 5.0, col(1.0));
            p.rect_filled(
                Rect::from_min_max(Pos2::new(r.left(), horizon), r.max),
                0.0,
                Color32::from_black_alpha(60),
            );
        }
    }
}

fn accent_row(ui: &mut Ui, lang: UiLang, a: &mut AppearanceState) {
    let dark = a.is_dark();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for acc in Accent::ALL {
            let col = if acc == Accent::Auto {
                let theme_accent = find_theme(&a.theme_id)
                    .map(|t| t.accent)
                    .unwrap_or_default();
                theme_accent.color(dark)
            } else {
                acc.color(dark)
            };
            let label = acc.label(lang);
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
            let resp = resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(label);
            let p = ui.painter_at(rect.expand(4.0));
            let on = a.accent == acc;
            p.circle_filled(rect.center(), 8.5, col);
            if acc == Accent::Auto {
                p.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "A",
                    egui::FontId::proportional(10.5),
                    if col.intensity() > 0.55 {
                        Color32::from_rgb(16, 18, 22)
                    } else {
                        Color32::WHITE
                    },
                );
            }
            if on {
                p.circle_stroke(rect.center(), 11.2, Stroke::new(2.0, col));
            } else if resp.hovered() {
                p.circle_stroke(rect.center(), 11.0, Stroke::new(1.0, wash(60)));
            }
            if resp.clicked() {
                a.accent = acc;
            }
            let selected_now = a.accent == acc;
            glass::a11y_selected(&resp, egui::Role::RadioButton, selected_now, label);
            glass::paint_focus_ring_circle(&p, &resp, rect.center(), 12.5);
        }
    });
}

fn custom_editor(ui: &mut Ui, lang: UiLang, a: &mut AppearanceState) {
    let mut b = a.backdrop();
    let mut changed = false;
    ui.label(
        RichText::new(lang.tr(
            "改动任何一项即从当前主题派生出“自定义”背景",
            "Changing anything here starts a custom backdrop from the current theme",
        ))
        .size(11.0)
        .color(text_muted()),
    );
    for (i, label) in [
        lang.tr("顶部", "Top"),
        lang.tr("中部", "Middle"),
        lang.tr("底部", "Bottom"),
    ]
    .into_iter()
    .enumerate()
    {
        labeled_row(ui, label, |ui, _label_id| {
            changed |= srgb_edit(ui, &mut b.stops[i]);
            if i == 0
                && compact_button(ui, lang.tr("单色", "Flat"))
                    .on_hover_text(lang.tr("三段都用中部颜色", "Use the middle colour everywhere"))
                    .clicked()
            {
                b.stops = [b.stops[1]; 3];
                changed = true;
            }
        });
    }
    labeled_row(ui, lang.tr("柔光", "Glow"), |ui, label_id| {
        let mut rgb = [b.glow[0], b.glow[1], b.glow[2]];
        if srgb_edit(ui, &mut rgb) {
            b.glow[..3].copy_from_slice(&rgb);
            changed = true;
        }
        changed |= ui
            .add(Slider::new(&mut b.glow[3], 0.0..=0.6).show_value(false))
            .labelled_by(label_id)
            .changed();
    });
    labeled_row(ui, lang.tr("图案", "Pattern"), |ui, label_id| {
        let mut kind = b.pattern_kind();
        egui::ComboBox::from_id_salt("custom_pattern")
            .selected_text(pattern_label(kind, lang))
            .width(120.0)
            .show_ui(ui, |ui| {
                for k in BackdropPattern::ALL {
                    changed |= ui
                        .selectable_value(&mut kind, k, pattern_label(k, lang))
                        .changed();
                }
            })
            .response
            .labelled_by(label_id);
        if changed {
            b.pattern = BackdropPattern::ALL
                .iter()
                .position(|k| *k == kind)
                .unwrap_or(0) as u8;
        }
    });
    if b.pattern_kind() != BackdropPattern::None {
        labeled_row(
            ui,
            lang.tr("图案颜色", "Pattern colour"),
            |ui, label_id| {
                let mut rgb = [b.pattern_color[0], b.pattern_color[1], b.pattern_color[2]];
                if srgb_edit(ui, &mut rgb) {
                    b.pattern_color[..3].copy_from_slice(&rgb);
                    changed = true;
                }
                changed |= ui
                    .add(Slider::new(&mut b.pattern_color[3], 0.0..=1.0).show_value(false))
                    .labelled_by(label_id)
                    .changed();
            },
        );
    }
    if changed {
        a.begin_custom();
        a.custom = b.sanitized();
    }
}

fn glass_editor(ui: &mut Ui, lang: UiLang, state: &mut StudioState) {
    let mut reduce = !state.chrome.glass.transparency;
    if ui
        .checkbox(&mut reduce, lang.tr("降低透明度", "Reduce transparency"))
        .on_hover_text(lang.tr(
            "面板几乎不透明，文字对比度最高",
            "Nearly opaque panels for the highest text contrast",
        ))
        .changed()
    {
        state.chrome.glass.transparency = !reduce;
    }
    let mut reduce_motion = !state.chrome.glass.motion;
    if ui
        .checkbox(&mut reduce_motion, lang.tr("减弱动态效果", "Reduce motion"))
        .on_hover_text(lang.tr(
            "关闭弹簧动画与相机滑行",
            "Turns off springs and camera glides",
        ))
        .changed()
    {
        state.chrome.glass.motion = !reduce_motion;
    }
    labeled_row(
        ui,
        lang.tr("单键快捷键", "Single-key"),
        |ui, _label_id| {
            let tip = lang.tr(
            "控制单字符全局快捷键（避免语音输入或误触触发）；Ctrl/⌘+K、F1、Esc 始终可用",
            "Controls single-character global shortcuts (prevents accidental or speech-input triggers); Ctrl/⌘+K, F1 and Esc always stay active",
        );
            for mode in SingleKeyShortcutMode::ALL {
                ui.selectable_value(
                    &mut state.chrome.single_key_shortcuts,
                    mode,
                    mode.label(lang),
                )
                .on_hover_text(tip);
            }
        },
    );
    ui.add_enabled_ui(state.chrome.glass.transparency, |ui| {
        labeled_row(ui, lang.tr("磨砂", "Frost"), |ui, label_id| {
            ui.add(Slider::new(&mut state.chrome.glass.frost, 0.0..=2.5))
                .labelled_by(label_id);
        });
        labeled_row(ui, lang.tr("着色浓度", "Tint"), |ui, label_id| {
            ui.add(Slider::new(&mut state.chrome.glass.tint, 0.2..=0.95))
                .labelled_by(label_id);
        });
        labeled_row(ui, lang.tr("边缘折射", "Refraction"), |ui, label_id| {
            ui.add(Slider::new(&mut state.chrome.glass.refraction, 0.0..=2.5))
                .labelled_by(label_id);
        });
        labeled_row(ui, lang.tr("边缘映射", "Rim mirror"), |ui, label_id| {
            ui.add(Slider::new(&mut state.chrome.glass.mirror, 0.0..=1.5))
                .labelled_by(label_id);
        });
        labeled_row(ui, lang.tr("磨砂采样", "Frost taps"), |ui, label_id| {
            ui.add(Slider::new(&mut state.chrome.glass.frost_taps, 8..=32))
                .labelled_by(label_id)
                .on_hover_text(lang.tr(
                    "每像素采样数：越少越快（弱 GPU 推荐 12）",
                    "Taps per pixel: fewer is faster (12 on weak GPUs)",
                ));
        });
    });
    ui.label(
        RichText::new(lang.tr(
            "着色器移植自 Liquid Glass UI (MIT)；配色灵感来自 Yejian PDF",
            "Shader ported from Liquid Glass UI (MIT); colours after Yejian PDF",
        ))
        .size(10.5)
        .color(text_muted()),
    );
}

fn notifications_editor(ui: &mut Ui, lang: UiLang, prefs: &mut ToastPrefs) {
    ui.checkbox(
        &mut prefs.auto_dismiss,
        lang.tr("自动关闭通知", "Auto-dismiss notifications"),
    )
    .on_hover_text(lang.tr(
        "关闭后，所有通知将保持显示直到手动关闭或按 Esc",
        "When off, all notifications stay visible until dismissed or cleared with Esc",
    ));
    ui.checkbox(
        &mut prefs.persist_errors,
        lang.tr("错误通知保持显示", "Keep error notices until dismissed"),
    )
    .on_hover_text(lang.tr(
        "错误提示不会自动消失，需点击关闭按钮或按 Esc",
        "Error notifications stay on screen until closed or dismissed with Esc",
    ));
    ui.add_enabled_ui(prefs.auto_dismiss, |ui| {
        labeled_row(ui, lang.tr("停留时长", "Duration"), |ui, label_id| {
            ui.add(
                Slider::new(
                    &mut prefs.timeout_scale,
                    MIN_TIMEOUT_SCALE..=MAX_TIMEOUT_SCALE,
                )
                .suffix("×")
                .fixed_decimals(1),
            )
            .labelled_by(label_id)
            .on_hover_text(lang.tr(
                "通知自动消失时间的倍率（1×–10×）",
                "Multiplier for notification auto-dismiss duration (1×–10×)",
            ));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_has_a_label_and_every_card_paints() {
        for k in BackdropPattern::ALL {
            assert!(!pattern_label(k, UiLang::Zh).is_empty());
            assert!(!pattern_label(k, UiLang::En).is_empty());
        }
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            for (i, t) in THEMES.iter().enumerate() {
                let b = CustomBackdrop::from_preset(t);
                let _ = swatch_card(ui, Vec2::new(100.0, 74.0), &b, t.name_en, t.dark, i == 0, i);
            }
        });
        assert!(!out.shapes.is_empty());
        out.textures_delta.clear();
    }

    #[test]
    fn gradient_card_mesh_is_a_closed_fan() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 50.0));
        let Shape::Mesh(mesh) = gradient_rounded_rect(
            rect,
            9.0,
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        ) else {
            panic!("a mesh");
        };
        let n = mesh.vertices.len() - 1;
        assert_eq!(mesh.indices.len(), n * 3);
        assert!(mesh
            .vertices
            .iter()
            .all(|v| rect.expand(0.01).contains(v.pos)));
        // Top is red, bottom is blue.
        let top = mesh
            .vertices
            .iter()
            .min_by(|a, b| a.pos.y.total_cmp(&b.pos.y))
            .unwrap();
        let bottom = mesh
            .vertices
            .iter()
            .max_by(|a, b| a.pos.y.total_cmp(&b.pos.y))
            .unwrap();
        assert!(top.color.r() > 200 && bottom.color.b() > 200);
    }

    #[test]
    fn swatch_card_and_accent_row_emit_accesskit_metadata() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut appearance = AppearanceState {
            accent: Accent::Jade,
            ..Default::default()
        };

        let mut out = ctx.run_ui(Default::default(), |ui| {
            let t0 = &THEMES[0];
            let t1 = &THEMES[1];
            let b0 = CustomBackdrop::from_preset(t0);
            let b1 = CustomBackdrop::from_preset(t1);
            let _ = swatch_card(
                ui,
                Vec2::new(100.0, 74.0),
                &b0,
                t0.name_en,
                t0.dark,
                true,
                0,
            );
            let _ = swatch_card(
                ui,
                Vec2::new(100.0, 74.0),
                &b1,
                t1.name_en,
                t1.dark,
                false,
                1,
            );
            accent_row(ui, UiLang::En, &mut appearance);
        });
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("accesskit update");

        let (_, card0) = update
            .nodes
            .iter()
            .find(|(_, n)| {
                n.role() == egui::Role::RadioButton && n.label() == Some(THEMES[0].name_en)
            })
            .expect("missing first swatch_card node");
        assert_eq!(card0.toggled(), Some(egui::accesskit::Toggled::True));

        let (_, card1) = update
            .nodes
            .iter()
            .find(|(_, n)| {
                n.role() == egui::Role::RadioButton && n.label() == Some(THEMES[1].name_en)
            })
            .expect("missing second swatch_card node");
        assert_eq!(card1.toggled(), Some(egui::accesskit::Toggled::False));

        let (_, jade) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == egui::Role::RadioButton && n.label() == Some("Jade"))
            .expect("missing Jade accent node");
        assert_eq!(jade.toggled(), Some(egui::accesskit::Toggled::True));

        // Verify Chinese localization for accent_row as well.
        let mut zh_out = ctx.run_ui(Default::default(), |ui| {
            accent_row(ui, UiLang::Zh, &mut appearance);
        });
        zh_out.textures_delta.clear();
        let zh_update = zh_out
            .platform_output
            .accesskit_update
            .expect("zh accesskit update");
        assert!(zh_update.nodes.iter().any(|(_, n)| {
            n.role() == egui::Role::RadioButton
                && n.label() == Some("翡翠")
                && n.toggled() == Some(egui::accesskit::Toggled::True)
        }));
    }

    #[test]
    fn custom_pattern_combo_and_sliders_link_accesskit_labels() {
        let preset = &hive_core::builtin_presets()[0];
        let mut state =
            StudioState::from_yaml(preset.yaml, None, None, 1, UiLang::En).expect("preset");
        let ctx = egui::Context::default();
        ctx.enable_accesskit();

        let mut out = ctx.run_ui(Default::default(), |ui| {
            show_appearance_tab(ui, &mut state);
        });
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("accesskit update");

        let label_for = |node: &egui::accesskit::Node| -> Option<String> {
            node.labelled_by().iter().find_map(|id| {
                update
                    .nodes
                    .iter()
                    .find(|(nid, _)| nid == id)
                    .and_then(|(_, l)| l.value().or_else(|| l.label()))
                    .map(ToOwned::to_owned)
            })
        };

        let combo_labels: Vec<String> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::Role::ComboBox)
            .filter_map(|(_, n)| label_for(n))
            .collect();
        assert!(
            combo_labels.iter().any(|l| l == "Pattern"),
            "missing custom_pattern ComboBox label in {combo_labels:?}"
        );

        let slider_labels: Vec<String> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::Role::Slider)
            .filter_map(|(_, n)| label_for(n))
            .collect();
        for expected in ["Texture", "Glow", "Frost", "Duration"] {
            assert!(
                slider_labels.iter().any(|l| l == expected),
                "missing appearance Slider label `{expected}` in {slider_labels:?}"
            );
        }
    }
}
