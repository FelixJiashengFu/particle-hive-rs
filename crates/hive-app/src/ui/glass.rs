//! Liquid glass for the studio's egui interface.
//!
//! egui draws text and controls; the glass under them is drawn on the GPU by
//! [`hive_gpu::GlassCompositor`], in the same frame, under every egui layer. Widgets here record
//! the glass they need into a per-frame [`GlassLayer`] kept in egui's memory; the studio takes it
//! at the end of the frame and hands it to the scene paint callback.
//!
//! The look and the motion follow Liquid Glass UI (https://github.com/bilalgursen/liquid-glass,
//! MIT): a lens that travels to the chosen tab on a spring (`SPRINGS.slide`, ω 14, ζ 0.75) and
//! stretches as it goes (`SPRINGS.hoverX`, ω 17, ζ 0.42), the white light of a press on a
//! surface (`LIGHT`: 0.16 on a dark page, rising in about 0.24 s and fading in 0.42 s), and panels
//! of dark frosted glass with a thin white line inside the rim.

use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui,
    Vec2, WidgetInfo,
};
use hive_gpu::{GlassMaterial, GlassPress, GlassShape};
use serde::{Deserialize, Serialize};

use crate::ui::theme::{accent, strong, text_primary, text_secondary, wash};
use crate::ui::themes::{pal, Palette};

/// Springs of the kit: `(omega, zeta)`.
pub const SPRING_SLIDE: (f32, f32) = (14.0, 0.75);
pub const SPRING_STRETCH: (f32, f32) = (17.0, 0.42);
pub const SPRING_PANEL: (f32, f32) = (13.0, 0.82);

/// How the studio's glass looks (persisted between sessions).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlassPrefs {
    /// `false` = Reduce transparency: panels become nearly opaque.
    pub transparency: bool,
    /// × the frost blur of panels (0 = clear glass).
    pub frost: f32,
    /// How much of the dark tint covers panels (0.2..=0.95).
    pub tint: f32,
    /// × the rim bend.
    pub refraction: f32,
    /// How much the rim mirrors the particles next to it.
    pub mirror: f32,
    /// Frost taps per pixel (8..=32; fewer is faster on weak GPUs).
    pub frost_taps: u32,
    /// `false` = Reduce motion: every spring jumps to its target.
    pub motion: bool,
}

impl Default for GlassPrefs {
    fn default() -> Self {
        Self {
            transparency: true,
            frost: 1.0,
            tint: 0.86,
            refraction: 1.0,
            mirror: 0.55,
            frost_taps: 24,
            motion: true,
        }
    }
}

impl GlassPrefs {
    pub fn sanitized(mut self) -> Self {
        let fix =
            |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        let d = Self::default();
        self.frost = fix(self.frost, 0.0, 2.5, d.frost);
        self.tint = fix(self.tint, 0.2, 0.95, d.tint);
        self.refraction = fix(self.refraction, 0.0, 2.5, d.refraction);
        self.mirror = fix(self.mirror, 0.0, 1.5, d.mirror);
        self.frost_taps = self.frost_taps.clamp(8, 32);
        self
    }

    /// The material of a kind of glass under these preferences.
    /// The material of a kind of glass under these preferences, in the current theme's colours.
    pub fn material(&self, kind: GlassKind) -> GlassMaterial {
        self.material_in(kind, &pal())
    }

    /// The material of a kind of glass on a given palette: panels take the theme's tint (dark or
    /// light glass, as Yejian PDF's panels follow their background), lenses lean to the accent.
    pub fn material_in(&self, kind: GlassKind, p: &Palette) -> GlassMaterial {
        let a = p.accent;
        let accent = [
            a.r() as f32 / 255.0,
            a.g() as f32 / 255.0,
            a.b() as f32 / 255.0,
        ];
        let lean = |w: f32| -> [f32; 3] {
            [
                accent[0] + (1.0 - accent[0]) * w,
                accent[1] + (1.0 - accent[1]) * w,
                accent[2] + (1.0 - accent[2]) * w,
            ]
        };
        // Light glass shows slightly more of itself and wears a brighter rim, as on a light page.
        let (cover_shift, line_alpha, shadow) = if p.dark {
            (0.0, 0.16, 0.16)
        } else {
            (0.03, 0.62, 0.2)
        };
        let panel = |cover: f32| {
            let mut m = GlassMaterial::panel_dark();
            m.tint = p.panel_tint;
            m.tint_cover = (cover + cover_shift).clamp(0.15, 0.97);
            m.line = [1.0, 1.0, 1.0, line_alpha];
            m.shadow = shadow;
            m
        };
        let mut m = match kind {
            GlassKind::Panel => panel(self.tint),
            GlassKind::Dock => {
                let mut m = panel((self.tint - 0.03).max(0.15));
                m.frost_px = GlassMaterial::dock_dark().frost_px;
                m.refraction = GlassMaterial::dock_dark().refraction;
                m.line[3] = (line_alpha + 0.04).min(1.0);
                m
            }
            GlassKind::Toast => panel((self.tint + 0.06).min(0.95)),
            GlassKind::Lens => {
                let mut m = GlassMaterial::lens();
                m.tint = lean(if p.dark { 0.55 } else { 0.8 });
                m.tint_cover = if p.dark { 0.14 } else { 0.42 };
                m.line = [1.0, 1.0, 1.0, if p.dark { 0.28 } else { 0.8 }];
                m
            }
            GlassKind::Highlight => GlassMaterial {
                tint: lean(if p.dark { 0.6 } else { 0.85 }),
                tint_cover: if p.dark { 0.24 } else { 0.5 },
                frost_px: 7.0,
                magnify: 0.0,
                line: [1.0, 1.0, 1.0, if p.dark { 0.28 } else { 0.8 }],
                ..GlassMaterial::lens()
            },
        };
        m.frost_px *= self.frost;
        m.refraction *= self.refraction;
        m.mirror = (m.mirror * self.mirror / 0.85).min(1.5);
        if !self.transparency {
            m = m.opaque();
        }
        m
    }
}

/// The kinds of glass the studio draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlassKind {
    /// Large frosted cards (sidebars, inspector, palette).
    Panel,
    /// Floating capsules: the dock, the tool rail, the status bar.
    Dock,
    /// Notifications.
    Toast,
    /// The clear lens that travels between tabs and tools.
    Lens,
    /// A frosted lens for the chosen row of a list, where text must stay easy to read.
    Highlight,
}

#[derive(Debug, Clone, Copy)]
struct GlassItem {
    rect: Rect,
    radius: f32,
    kind: GlassKind,
    opacity: f32,
    press: Option<(Pos2, f32)>,
    /// Lenses ride on the panels they sit in, whatever order they were recorded in.
    z: u8,
}

/// The glass of one frame, in points, in the order it is drawn (later on top).
#[derive(Debug, Clone, Default)]
pub struct GlassLayer {
    items: Vec<GlassItem>,
}

impl GlassLayer {
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The shapes in physical pixels, ready for the compositor.
    pub fn to_shapes(&self, prefs: &GlassPrefs, pixels_per_point: f32) -> Vec<GlassShape> {
        let ppp = pixels_per_point.max(0.25);
        let mut items: Vec<&GlassItem> = self.items.iter().collect();
        items.sort_by_key(|it| it.z);
        items
            .into_iter()
            .filter(|it| it.opacity > 0.003 && it.rect.is_positive())
            .map(|it| {
                let r = it.rect;
                let mut shape = GlassShape::new(
                    [r.min.x * ppp, r.min.y * ppp, r.max.x * ppp, r.max.y * ppp],
                    it.radius * ppp,
                    prefs.material(it.kind),
                );
                shape.opacity = it.opacity.clamp(0.0, 1.0);
                if let Some((at, amount)) = it.press {
                    // LIGHT: as wide as 0.9 × the glass's longer side, 36..180 px.
                    let reach = (r.width().max(r.height()) * 0.9).clamp(36.0, 180.0);
                    shape.press = Some(GlassPress {
                        offset_px: [(at.x - r.center().x) * ppp, (at.y - r.center().y) * ppp],
                        radius_px: reach * ppp,
                        amount: amount.clamp(0.0, 1.0),
                    });
                }
                shape
            })
            .collect()
    }
}

fn layer_id() -> Id {
    Id::unique("hive_glass_layer")
}

fn prefs_id() -> Id {
    Id::unique("hive_glass_prefs")
}

/// Starts a frame: forgets last frame's glass and publishes the preferences to widgets.
pub fn begin_frame(ctx: &egui::Context, prefs: GlassPrefs) {
    ctx.data_mut(|d| {
        d.insert_temp(layer_id(), GlassLayer::default());
        d.insert_temp(prefs_id(), prefs);
    });
}

/// Takes the glass recorded this frame.
pub fn take_layer(ctx: &egui::Context) -> GlassLayer {
    ctx.data_mut(|d| d.remove_temp::<GlassLayer>(layer_id()))
        .unwrap_or_default()
}

pub fn prefs(ctx: &egui::Context) -> GlassPrefs {
    ctx.data(|d| d.get_temp::<GlassPrefs>(prefs_id()))
        .unwrap_or_default()
}

/// Records a glass surface (points).
pub fn push(ctx: &egui::Context, rect: Rect, radius: f32, kind: GlassKind, opacity: f32) {
    push_lit(ctx, rect, radius, kind, opacity, None);
}

/// Records a glass surface lit by a press at `press.0` with strength `press.1`.
pub fn push_lit(
    ctx: &egui::Context,
    rect: Rect,
    radius: f32,
    kind: GlassKind,
    opacity: f32,
    press: Option<(Pos2, f32)>,
) {
    let item = GlassItem {
        rect,
        radius,
        kind,
        opacity,
        press: press.filter(|(_, a)| *a > 0.002),
        z: match kind {
            GlassKind::Lens | GlassKind::Highlight => 1,
            _ => 0,
        },
    };
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<GlassLayer>(layer_id())
            .items
            .push(item)
    });
}

/// A damped spring (`x'' = -2ζω x' - ω² (x - target)`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    started: bool,
}

impl Spring {
    pub fn at(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            started: true,
        }
    }

    /// Advances by `dt` seconds towards `target`; returns the new value.
    pub fn step(&mut self, target: f32, (omega, zeta): (f32, f32), dt: f32) -> f32 {
        if !self.started || !target.is_finite() {
            *self = Self::at(if target.is_finite() { target } else { 0.0 });
            return self.value;
        }
        let dt = dt.clamp(0.0, 0.1);
        let substeps = ((dt * 240.0).ceil() as usize).clamp(1, 32);
        let h = dt / substeps as f32;
        for _ in 0..substeps {
            let accel = -2.0 * zeta * omega * self.velocity - omega * omega * (self.value - target);
            self.velocity += accel * h;
            self.value += self.velocity * h;
        }
        if self.is_settled(target) {
            self.value = target;
            self.velocity = 0.0;
        }
        self.value
    }

    pub fn is_settled(&self, target: f32) -> bool {
        (self.value - target).abs() < 1e-3 && self.velocity.abs() < 1e-2
    }
}

/// A spring kept in egui's memory under `id`, moved towards `target` once per frame.
/// Under Reduce motion it is always at its target.
pub fn spring(ctx: &egui::Context, id: Id, target: f32, params: (f32, f32)) -> f32 {
    let motion = prefs(ctx).motion;
    let dt = ctx.input(|i| i.stable_dt).min(1.0 / 20.0);
    let mut s = ctx.data_mut(|d| *d.get_temp_mut_or_default::<Spring>(id));
    let value = if motion {
        s.step(target, params, dt)
    } else {
        s = Spring::at(target);
        target
    };
    if !s.is_settled(target) {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, s));
    value
}

/// Sets a spring's value without moving it (e.g. to start a pulse).
pub fn spring_kick(ctx: &egui::Context, id: Id, value: f32) {
    ctx.data_mut(|d| d.insert_temp(id, Spring::at(value)));
    ctx.request_repaint();
}

/// The light of a press on a surface: 1 when pressed, then sinking back. Returns its amount
/// (`LIGHT.strengthDark` × the press) for the glass.
pub fn press_light(ctx: &egui::Context, id: Id, pressed_now: bool) -> f32 {
    let pid = id.with("press_light");
    if pressed_now {
        spring_kick(ctx, pid, 1.0);
    }
    let v = spring(ctx, pid, 0.0, (9.0, 1.0));
    (v * 0.45).clamp(0.0, 1.0)
}

/// Registers AccessKit metadata for a labeled interactive control (WCAG 2.2 SC 4.1.2 / G10).
pub fn a11y_label(resp: &egui::Response, role: Role, label: impl Into<String>) {
    let label = label.into();
    let enabled = resp.enabled();
    resp.widget_info(move || WidgetInfo::labeled(role, enabled, &label));
}

/// Registers AccessKit metadata for a selectable or toggleable control (WCAG 2.2 SC 4.1.2 / G10).
pub fn a11y_selected(resp: &egui::Response, role: Role, selected: bool, label: impl Into<String>) {
    let label = label.into();
    let enabled = resp.enabled();
    resp.widget_info(move || WidgetInfo::selected(role, enabled, selected, &label));
}

/// Attaches an accessible name to `resp` via AccessKit without overwriting its native widget
/// role, value, or numeric bounds (WCAG 2.2 SC 4.1.2 / G10 / G135 / ARIA14).
pub fn a11y_name(resp: &egui::Response, name: impl Into<String>) {
    let name = name.into();
    resp.ctx.accesskit_node_builder(resp.id, |node| {
        node.set_label(name);
    });
}

/// Attaches AccessKit live-region metadata to `resp` without moving keyboard focus
/// (WCAG 2.2 SC 4.1.3 / ARIA19 / ARIA22).
///
/// When `assertive` is `true`, emits `Role::Alert` with `Live::Assertive`; otherwise emits
/// `Role::Status` with `Live::Polite`. Marks the node `live_atomic` and caches the last
/// announced summary in `egui` temporary data keyed by `resp.id`. Returns `true` when the
/// summary string changed since the previous frame.
pub fn a11y_live_region(resp: &egui::Response, assertive: bool, summary: &str) -> bool {
    let cache_id = resp.id.with("a11y_live_last_summary");
    let (cached_label, changed) = resp.ctx.data_mut(|d| {
        let entry = d.get_temp_mut_or_default::<String>(cache_id);
        let changed = entry.as_str() != summary;
        if changed {
            entry.clear();
            entry.push_str(summary);
        }
        (entry.clone(), changed)
    });
    resp.ctx.accesskit_node_builder(resp.id, |node| {
        if assertive {
            node.set_role(Role::Alert);
            node.set_live(egui::accesskit::Live::Assertive);
        } else {
            node.set_role(Role::Status);
            node.set_live(egui::accesskit::Live::Polite);
        }
        node.set_live_atomic();
        node.set_label(cached_label);
    });
    changed
}

/// Returns `(core, halo)` colors for a high-contrast keyboard focus ring that stays legible on
/// both dark and light liquid-glass themes as well as over accent borders and gradient swatches.
pub fn focus_ring_colors() -> (Color32, Color32) {
    if pal().dark {
        (
            Color32::from_rgb(245, 249, 255),
            Color32::from_rgba_unmultiplied(10, 14, 22, 220),
        )
    } else {
        (
            Color32::from_rgb(16, 20, 28),
            Color32::from_rgba_unmultiplied(255, 255, 255, 235),
        )
    }
}

/// Paints a theme-aware keyboard focus ring around a rounded rectangle when `resp.has_focus()`
/// is true (WCAG 2.2 SC 2.4.7 / G195).
pub fn paint_focus_ring_rect(
    painter: &egui::Painter,
    resp: &egui::Response,
    rect: Rect,
    radius: f32,
) {
    if !resp.has_focus() {
        return;
    }
    let (core, halo) = focus_ring_colors();
    let rounding = CornerRadius::same(radius.clamp(0.0, 255.0).round() as u8);
    painter.rect_stroke(rect, rounding, Stroke::new(3.5, halo), StrokeKind::Middle);
    painter.rect_stroke(rect, rounding, Stroke::new(1.75, core), StrokeKind::Middle);
}

/// Paints a theme-aware keyboard focus ring around a circle when `resp.has_focus()` is true
/// (WCAG 2.2 SC 2.4.7 / G195).
pub fn paint_focus_ring_circle(
    painter: &egui::Painter,
    resp: &egui::Response,
    center: Pos2,
    radius: f32,
) {
    if !resp.has_focus() {
        return;
    }
    let (core, halo) = focus_ring_colors();
    painter.circle_stroke(center, radius, Stroke::new(3.5, halo));
    painter.circle_stroke(center, radius, Stroke::new(1.75, core));
}

/// A segmented control whose selection is a glass lens that travels on a spring.
/// Returns `true` when the selection changed.
pub fn lens_tabs(ui: &mut Ui, id: Id, labels: &[&str], selected: &mut usize) -> bool {
    let n = labels.len().max(1);
    let height = 30.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(rect.expand(4.0));
    painter.rect_filled(rect, CornerRadius::same((height * 0.5) as u8), wash(10));
    let font = FontId::proportional(13.0);
    let seg_w = rect.width() / n as f32;
    let mut changed = false;
    let mut pressed_at = None;
    let mut resps = Vec::with_capacity(labels.len());
    for i in 0..labels.len() {
        let seg = Rect::from_min_size(
            Pos2::new(rect.left() + seg_w * i as f32, rect.top()),
            Vec2::new(seg_w, height),
        );
        let resp = ui
            .interact(seg, id.with(("tab", i)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.clicked() {
            pressed_at = resp.interact_pointer_pos();
            if *selected != i {
                *selected = i;
                changed = true;
            }
        }
        resps.push((seg, resp));
    }
    *selected = (*selected).min(n - 1);
    let target_x = rect.left() + seg_w * *selected as f32;
    let ctx = ui.ctx().clone();
    let x = spring(&ctx, id.with("lens_x"), target_x, SPRING_SLIDE);
    // The lens stretches while it travels and settles back like a drop.
    let travel = (x - target_x).abs();
    let w = spring(
        &ctx,
        id.with("lens_w"),
        seg_w + (travel * 0.35).min(seg_w * 0.6),
        SPRING_STRETCH,
    );
    let lens = Rect::from_min_size(
        Pos2::new(x + (seg_w - w) * 0.5, rect.top()),
        Vec2::new(w, height),
    )
    .shrink(2.0)
    .intersect(rect);
    let light = press_light(&ctx, id, pressed_at.is_some());
    let light_at = pressed_at.unwrap_or(lens.center());
    push_lit(
        &ctx,
        lens,
        lens.height() * 0.5,
        GlassKind::Lens,
        1.0,
        Some((light_at, light)),
    );
    for (i, label) in labels.iter().enumerate() {
        let center = Pos2::new(rect.left() + seg_w * (i as f32 + 0.5), rect.center().y);
        let near_lens = 1.0 - ((center.x - lens.center().x).abs() / seg_w).clamp(0.0, 1.0);
        let col = lerp_color(text_secondary(), strong(), near_lens);
        painter.text(center, Align2::CENTER_CENTER, *label, font.clone(), col);
        if let Some((seg, resp)) = resps.get(i) {
            a11y_selected(resp, Role::Tab, *selected == i, *label);
            paint_focus_ring_rect(
                &painter,
                resp,
                seg.shrink(1.0),
                (height * 0.5 - 1.0).max(2.0),
            );
        }
    }
    changed
}

/// A vertical rail of icon buttons with the same travelling lens. Returns the clicked index.
pub fn lens_rail(
    ui: &mut Ui,
    id: Id,
    count: usize,
    selected: usize,
    cell: f32,
    mut paint_item: impl FnMut(&egui::Painter, usize, Rect, Color32),
    mut hover_text: impl FnMut(usize) -> String,
) -> Option<usize> {
    let count = count.max(1);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(cell, cell * count as f32), Sense::hover());
    let painter = ui.painter_at(rect.expand(4.0));
    let mut clicked = None;
    let mut pressed_at = None;
    let mut hovered = None;
    let mut resps = Vec::with_capacity(count);
    for i in 0..count {
        let r = Rect::from_min_size(
            Pos2::new(rect.left(), rect.top() + cell * i as f32),
            Vec2::splat(cell),
        );
        let label = hover_text(i);
        let resp = ui
            .interact(r, id.with(("rail", i)), Sense::click())
            .on_hover_text(&label);
        if resp.hovered() {
            hovered = Some(i);
        }
        if resp.clicked() {
            clicked = Some(i);
            pressed_at = resp.interact_pointer_pos();
        }
        resps.push((r, resp, label));
    }
    let sel = clicked.unwrap_or(selected).min(count - 1);
    let ctx = ui.ctx().clone();
    let target_y = rect.top() + cell * sel as f32;
    let y = spring(&ctx, id.with("rail_y"), target_y, SPRING_SLIDE);
    let travel = (y - target_y).abs();
    let h = spring(
        &ctx,
        id.with("rail_h"),
        cell + (travel * 0.35).min(cell * 0.6),
        SPRING_STRETCH,
    );
    let lens = Rect::from_min_size(
        Pos2::new(rect.left(), y + (cell - h) * 0.5),
        Vec2::new(cell, h),
    )
    .shrink(3.0)
    .intersect(rect);
    let light = press_light(&ctx, id, pressed_at.is_some());
    push_lit(
        &ctx,
        lens,
        lens.width().min(lens.height()) * 0.5,
        GlassKind::Lens,
        1.0,
        Some((pressed_at.unwrap_or(lens.center()), light)),
    );
    for (i, (r, resp, label)) in resps.iter().enumerate() {
        let near = 1.0 - ((r.center().y - lens.center().y).abs() / cell).clamp(0.0, 1.0);
        let mut col = lerp_color(text_secondary(), strong(), near);
        if hovered == Some(i) && near < 0.5 {
            col = text_primary();
        }
        paint_item(&painter, i, r.shrink(cell * 0.27), col);
        a11y_selected(resp, Role::RadioButton, sel == i, label.as_str());
        paint_focus_ring_rect(&painter, resp, r.shrink(1.5), (cell * 0.5 - 1.5).max(2.0));
    }
    clicked
}

/// A floating glass card: records its glass and runs `add_contents` inside it.
/// The card is an [`egui::Area`] above the viewport, so it takes the pointer from the scene.
#[allow(clippy::too_many_arguments)]
pub fn card<R>(
    ctx: &egui::Context,
    id: Id,
    order: egui::Order,
    rect: Rect,
    radius: f32,
    kind: GlassKind,
    opacity: f32,
    padding: egui::Margin,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    push(ctx, rect, radius, kind, opacity);
    egui::Area::new(id)
        .order(order)
        .fixed_pos(rect.min)
        .constrain(false)
        .show(ctx, |ui| {
            ui.set_opacity(opacity.clamp(0.0, 1.0));
            // Claim the whole card first, so widgets added afterwards sit on top of it.
            let _ = ui.allocate_rect(rect, Sense::hover());
            let inner = rect - padding;
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(inner)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            child.set_clip_rect(rect.shrink(1.0));
            add_contents(&mut child)
        })
}

/// A floating glass surface sized by its contents and placed by `pivot` at `pos`; its glass is
/// recorded once its size is known. `radius = None` makes a capsule.
#[allow(clippy::too_many_arguments)]
pub fn floating<R>(
    ctx: &egui::Context,
    id: Id,
    pivot: Align2,
    pos: Pos2,
    kind: GlassKind,
    radius: Option<f32>,
    margin: egui::Margin,
    opacity: f32,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let inner = egui::Area::new(id)
        .order(egui::Order::Middle)
        .pivot(pivot)
        .fixed_pos(pos)
        .constrain(false)
        .show(ctx, |ui| {
            ui.set_opacity(opacity.clamp(0.0, 1.0));
            egui::Frame::NONE
                .inner_margin(margin)
                .show(ui, add_contents)
                .inner
        });
    let rect = inner.response.rect;
    let r = radius
        .unwrap_or(rect.height() * 0.5)
        .min(rect.height() * 0.5);
    push(ctx, rect, r, kind, opacity);
    inner
}

/// A small icon button for glass toolbars: no fill at rest, a faint white wash on hover, the
/// accent when `active`. Requires a non-empty accessible `label` for screen readers.
pub fn icon_button(
    ui: &mut Ui,
    size: f32,
    active: bool,
    label: &str,
    paint: impl FnOnce(&egui::Painter, Rect, Color32),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    a11y_selected(&resp, Role::Button, active, label);
    let painter = ui.painter_at(rect.expand(4.0));
    let wash = if resp.is_pointer_button_down_on() {
        wash(34)
    } else if resp.hovered() {
        wash(20)
    } else if active {
        wash(14)
    } else {
        Color32::TRANSPARENT
    };
    if wash != Color32::TRANSPARENT {
        painter.rect_filled(rect, CornerRadius::same((size * 0.5) as u8), wash);
    }
    let col = if active {
        accent()
    } else if resp.hovered() {
        strong()
    } else {
        text_primary()
    };
    paint(&painter, rect.shrink(size * 0.26), col);
    paint_focus_ring_circle(&painter, &resp, rect.center(), size * 0.5 + 1.0);
    resp
}

/// Like [`icon_button`], with a hover tooltip matching the accessible label.
pub fn icon_button_labeled(
    ui: &mut Ui,
    size: f32,
    active: bool,
    label: &str,
    paint: impl FnOnce(&egui::Painter, Rect, Color32),
) -> egui::Response {
    icon_button(ui, size, active, label, paint).on_hover_text(label)
}

/// A hairline separator for glass toolbars.
pub fn hairline_v(ui: &mut Ui, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(9.0, height), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(rect.center().x, rect.top() + height * 0.2),
            Pos2::new(rect.center().x, rect.bottom() - height * 0.2),
        ],
        Stroke::new(1.0, wash(28)),
    );
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        l(a.r(), b.r()),
        l(a.g(), b.g()),
        l(a.b(), b.b()),
        l(a.a(), b.a()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_settles_on_target_and_overshoots_when_underdamped() {
        let mut s = Spring::at(0.0);
        let mut peak: f32 = 0.0;
        for _ in 0..240 {
            peak = peak.max(s.step(1.0, SPRING_STRETCH, 1.0 / 60.0));
        }
        assert!(peak > 1.05, "ζ = 0.42 should overshoot, peak {peak}");
        assert_eq!(s.value, 1.0);
        assert!(s.is_settled(1.0));

        let mut slide = Spring::at(0.0);
        let mut slide_peak: f32 = 0.0;
        for _ in 0..240 {
            slide_peak = slide_peak.max(slide.step(1.0, SPRING_SLIDE, 1.0 / 60.0));
        }
        assert!(slide_peak < peak, "ζ = 0.75 overshoots less than ζ = 0.42");
    }

    #[test]
    fn spring_survives_huge_and_invalid_steps() {
        let mut s = Spring::at(0.0);
        let v = s.step(10.0, SPRING_SLIDE, 5.0);
        assert!(v.is_finite());
        let v = s.step(f32::NAN, SPRING_SLIDE, 0.016);
        assert_eq!(v, 0.0);
    }

    #[test]
    fn prefs_sanitize_and_reduce_transparency() {
        let p = GlassPrefs {
            frost: f32::NAN,
            tint: 7.0,
            frost_taps: 99,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(p.frost, GlassPrefs::default().frost);
        assert_eq!(p.tint, 0.95);
        assert_eq!(p.frost_taps, 32);

        let opaque = GlassPrefs {
            transparency: false,
            ..Default::default()
        };
        assert!(opaque.material(GlassKind::Panel).tint_cover >= 0.94);
        let default_panel = GlassPrefs::default().material(GlassKind::Panel).tint_cover;
        assert!((0.83..0.9).contains(&default_panel));
        assert!(GlassPrefs::default().material(GlassKind::Dock).tint_cover >= 0.83);
    }

    #[test]
    fn layer_converts_points_to_pixels_and_skips_invisible_glass() {
        let ctx = egui::Context::default();
        begin_frame(&ctx, GlassPrefs::default());
        let r = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(100.0, 40.0));
        push(&ctx, r, 20.0, GlassKind::Dock, 1.0);
        push(&ctx, r, 20.0, GlassKind::Dock, 0.0);
        push_lit(&ctx, r, 20.0, GlassKind::Lens, 1.0, Some((r.center(), 0.5)));
        // A lens recorded before the dock it sits in is still drawn over it.
        let mut items = take_layer(&ctx).items;
        items.rotate_right(1);
        let layer = GlassLayer { items };
        assert_eq!(layer.len(), 3);
        let shapes = layer.to_shapes(&GlassPrefs::default(), 2.0);
        assert_eq!(shapes.len(), 2, "the transparent one is dropped");
        assert_eq!(shapes[0].rect, [20.0, 40.0, 220.0, 120.0]);
        assert_eq!(shapes[0].radius, 40.0);
        assert!(shapes[0].press.is_none());
        let press = shapes[1].press.expect("press light");
        assert_eq!(press.offset_px, [0.0, 0.0]);
        assert!(take_layer(&ctx).is_empty(), "taking empties the layer");
    }

    #[test]
    fn lens_tabs_emits_accesskit_metadata_and_focus_ring() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let tab_id = Id::unique("test_tabs");
        let mut selected = 1usize;

        // First frame: render and verify AccessKit nodes.
        let mut out = ctx.run_ui(Default::default(), |ui| {
            lens_tabs(ui, tab_id, &["Presets", "Params", "YAML"], &mut selected);
        });
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("accesskit update");
        let tabs: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Tab)
            .collect();
        assert_eq!(tabs.len(), 3);
        for (idx, expected) in ["Presets", "Params", "YAML"].iter().enumerate() {
            let (_, node) = tabs
                .iter()
                .find(|(_, n)| n.label() == Some(*expected))
                .unwrap_or_else(|| panic!("missing tab `{expected}`"));
            let want_toggled = if idx == 1 {
                egui::accesskit::Toggled::True
            } else {
                egui::accesskit::Toggled::False
            };
            assert_eq!(node.toggled(), Some(want_toggled));
        }

        // Focus the first tab and verify extra focus-ring strokes are emitted on dark & light.
        let unfocused_shapes = out.shapes.len();
        ctx.memory_mut(|m| m.request_focus(tab_id.with(("tab", 0usize))));
        let mut focused_out = ctx.run_ui(Default::default(), |ui| {
            lens_tabs(ui, tab_id, &["Presets", "Params", "YAML"], &mut selected);
        });
        focused_out.textures_delta.clear();
        assert!(
            focused_out.shapes.len() > unfocused_shapes,
            "focused tab should paint focus-ring strokes"
        );
    }

    #[test]
    fn lens_rail_and_icon_button_emit_accesskit_metadata() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let rail_id = Id::unique("test_rail");
        let labels = ["Orbit (1)", "Inspect (2)", "Attract (3)"];

        let mut out = ctx.run_ui(Default::default(), |ui| {
            lens_rail(
                ui,
                rail_id,
                labels.len(),
                2,
                36.0,
                |_p, _i, _r, _c| {},
                |i| labels[i].to_string(),
            );
            let _ = icon_button(ui, 32.0, true, "Play (Space)", |_p, _r, _c| {});
            let _ = icon_button(ui, 32.0, false, "Reset (R)", |_p, _r, _c| {});
        });
        out.textures_delta.clear();

        let update = out
            .platform_output
            .accesskit_update
            .expect("accesskit update");

        for (idx, expected) in labels.iter().enumerate() {
            let (_, node) = update
                .nodes
                .iter()
                .find(|(_, n)| n.role() == Role::RadioButton && n.label() == Some(*expected))
                .unwrap_or_else(|| panic!("missing rail node `{expected}`"));
            let want = if idx == 2 {
                egui::accesskit::Toggled::True
            } else {
                egui::accesskit::Toggled::False
            };
            assert_eq!(node.toggled(), Some(want));
        }

        let (_, play) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some("Play (Space)"))
            .expect("missing Play icon_button");
        assert_eq!(play.toggled(), Some(egui::accesskit::Toggled::True));

        let (_, reset) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some("Reset (R)"))
            .expect("missing Reset icon_button");
        assert_eq!(reset.toggled(), Some(egui::accesskit::Toggled::False));
    }

    #[test]
    fn focus_ring_colors_differ_between_dark_and_light_palettes() {
        use crate::ui::themes::{set_pal, Accent, Palette};

        set_pal(Palette::new(
            true,
            Accent::Blue.color(true),
            [0.05, 0.06, 0.09],
        ));
        let (dark_core, dark_halo) = focus_ring_colors();

        set_pal(Palette::new(
            false,
            Accent::Blue.color(false),
            [0.95, 0.96, 0.98],
        ));
        let (light_core, light_halo) = focus_ring_colors();

        assert_ne!(dark_core, dark_halo);
        assert_ne!(light_core, light_halo);
        assert_ne!(dark_core, light_core);
    }

    #[test]
    fn a11y_live_region_emits_alert_and_status_with_change_caching() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();

        let run_frame = |assertive: bool, summary: &str| {
            let mut changed = false;
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let id = ui.make_persistent_id("test_live_region");
                let resp = ui.interact(
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 20.0)),
                    id,
                    Sense::hover(),
                );
                changed = a11y_live_region(&resp, assertive, summary);
            });
            out.textures_delta.clear();
            let update = out
                .platform_output
                .accesskit_update
                .expect("accesskit update");
            (changed, update)
        };

        // 1. Polite status on first frame -> changed = true
        let (changed1, update1) = run_frame(false, "Running");
        assert!(changed1);
        let (id1, node1) = update1
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Status)
            .expect("status live region");
        assert_eq!(node1.live(), Some(egui::accesskit::Live::Polite));
        assert!(node1.is_live_atomic());
        assert_eq!(node1.label(), Some("Running"));

        // 2. Identical summary on next frame -> changed = false, label preserved
        let (changed2, update2) = run_frame(false, "Running");
        assert!(!changed2);
        let (id2, node2) = update2
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Status)
            .expect("status live region");
        assert_eq!(id2, id1);
        assert_eq!(node2.label(), Some("Running"));

        // 3. Assertive alert with new summary -> changed = true, Role::Alert + Live::Assertive
        let (changed3, update3) = run_frame(true, "GPU fault");
        assert!(changed3);
        let (id3, node3) = update3
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Alert)
            .expect("alert live region");
        assert_eq!(id3, id1);
        assert_eq!(node3.live(), Some(egui::accesskit::Live::Assertive));
        assert!(node3.is_live_atomic());
        assert_eq!(node3.label(), Some("GPU fault"));
    }

    #[test]
    fn a11y_name_preserves_slider_role_and_numeric_value() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut val = 42.0f32;
        let mut text = String::from("lj");

        let mut out = ctx.run_ui(Default::default(), |ui| {
            let slider_resp = ui.add(egui::Slider::new(&mut val, 0.0..=100.0).show_value(false));
            a11y_name(&slider_resp, "Timeline frame");
            let edit_resp = ui.add(egui::TextEdit::singleline(&mut text));
            a11y_name(&edit_resp, "Search presets");
        });
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("accesskit update");

        let (_, slider) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Slider)
            .expect("slider node");
        assert_eq!(slider.label(), Some("Timeline frame"));
        assert_eq!(slider.numeric_value(), Some(42.0));

        let (_, edit) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::TextInput)
            .expect("text input node");
        assert_eq!(edit.label(), Some("Search presets"));
    }
}
