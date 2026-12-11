use egui::{Align2, Color32, CornerRadius, Id, Pos2, Rect, RichText, Ui, Vec2};

use crate::actions::{CameraAction, StudioAction};
use crate::app_state::StudioState;
use crate::ui::glass::{self, GlassKind};
use crate::ui::i18n::UiLang;
use crate::ui::icons::{self, Icon};
use crate::ui::panels::{DockSide, PanelId, RailSide};
use crate::ui::theme::{accent, accent_dim, text_muted, text_primary};

use super::{StudioLayout, GAP};

/// The camera capsule at the top of the viewport, opposite the tool rail.
pub fn show_camera_pill(
    ctx: &egui::Context,
    state: &StudioState,
    layout: &StudioLayout,
    has_selection: bool,
) -> StudioAction {
    let mut action = StudioAction::None;
    let (pivot, pos) = camera_pill_anchor(ctx, layout);
    let pill = glass::floating(
        ctx,
        Id::unique("camera_pill"),
        pivot,
        pos,
        GlassKind::Dock,
        None,
        egui::Margin::symmetric(7, 5),
        1.0,
        |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                camera_view_buttons(ui, state, &mut action);
                glass::hairline_v(ui, 26.0);
                camera_action_buttons(ui, state, has_selection, &mut action);
                glass::hairline_v(ui, 26.0);
                camera_nav_popup(ui, state, &mut action);
            });
        },
    );
    let w = pill.response.rect.width();
    ctx.data_mut(|d| d.insert_temp(Id::unique("camera_pill_w"), w));
    action
}

fn camera_pill_anchor(ctx: &egui::Context, layout: &StudioLayout) -> (Align2, Pos2) {
    let free = layout.free;
    let width = ctx
        .data(|d| d.get_temp::<f32>(Id::unique("camera_pill_w")))
        .unwrap_or(300.0);
    let row = |x0: f32| Rect::from_min_size(Pos2::new(x0, free.top()), Vec2::new(width, 40.0));
    let floats: Vec<Rect> = PanelId::ALL
        .iter()
        .map(|&id| layout.frame(id))
        .filter(|f| f.side == DockSide::Float && f.shown > 0.3)
        .map(|f| f.rect.expand(GAP * 0.5))
        .collect();
    if layout.rail == RailSide::Right {
        let mut x = free.left();
        for _ in 0..3 {
            if let Some(r) = floats.iter().find(|r| r.intersects(row(x))) {
                x = r.right() + GAP * 0.5;
            }
        }
        (Align2::LEFT_TOP, Pos2::new(x, free.top()))
    } else {
        let mut x = free.right();
        for _ in 0..3 {
            if let Some(r) = floats.iter().find(|r| r.intersects(row(x - width))) {
                x = r.left() - GAP * 0.5;
            }
        }
        (Align2::RIGHT_TOP, Pos2::new(x, free.top()))
    }
}

fn camera_view_buttons(ui: &mut Ui, state: &StudioState, action: &mut StudioAction) {
    let lang = state.chrome.lang;
    for (cam, label, tip) in [
        (
            CameraAction::Iso,
            lang.tr("等轴", "Iso"),
            lang.tr("等轴视角", "Isometric view"),
        ),
        (
            CameraAction::Xy,
            "XY",
            lang.tr("俯视 XY 平面", "Top view of the XY plane"),
        ),
        (
            CameraAction::Xz,
            "XZ",
            lang.tr("正视 XZ 平面", "Front view of the XZ plane"),
        ),
        (
            CameraAction::Yz,
            "YZ",
            lang.tr("侧视 YZ 平面", "Side view of the YZ plane"),
        ),
    ] {
        if ui
            .add(
                egui::Button::new(RichText::new(label).size(12.0))
                    .frame(false)
                    .min_size(Vec2::new(30.0, 28.0)),
            )
            .on_hover_text(tip)
            .clicked()
        {
            *action = StudioAction::Camera(cam);
        }
    }
    glass::hairline_v(ui, 26.0);
    let ortho_active = state.visuals.orthographic;
    let ortho_btn = egui::Button::new(RichText::new(lang.tr("正交", "Ortho")).size(12.0).color(
        if ortho_active {
            accent()
        } else {
            text_primary()
        },
    ))
    .fill(if ortho_active {
        accent_dim()
    } else {
        Color32::TRANSPARENT
    })
    .corner_radius(CornerRadius::same(10))
    .min_size(Vec2::new(42.0, 28.0));
    if ui
        .add(ortho_btn)
        .on_hover_text(lang.tr(
            "切换正交 / 透视投影 (O)",
            "Toggle orthographic / perspective projection (O)",
        ))
        .clicked()
    {
        *action = StudioAction::Camera(CameraAction::ToggleOrthographic);
    }
}

fn camera_action_buttons(
    ui: &mut Ui,
    state: &StudioState,
    has_selection: bool,
    action: &mut StudioAction,
) {
    let lang = state.chrome.lang;
    let small = |ui: &mut Ui, which: Icon, active: bool, tip: &str| {
        glass::icon_button(ui, 28.0, active, tip, |p, r, c| {
            icons::paint(p, which, r, c)
        })
        .on_hover_text(tip)
        .clicked()
    };
    let shortcut_mode = state.chrome.single_key_shortcuts;
    let fit_tip = shortcut_mode.format_tooltip(lang.tr("自适应取景", "Fit to the free space"), "F");
    if small(ui, Icon::Fit, false, &fit_tip) {
        *action = StudioAction::Camera(CameraAction::Fit);
    }
    let rotate_tip = shortcut_mode.format_tooltip(lang.tr("自动旋转", "Auto-rotate"), "A");
    if small(ui, Icon::AutoRotate, state.chrome.auto_rotate, &rotate_tip) {
        *action = StudioAction::ToggleAutoRotate;
    }
    let follow_tip = if has_selection {
        shortcut_mode.format_tooltip(
            lang.tr("相机跟随选中粒子", "Follow the selected particle"),
            "G",
        )
    } else {
        lang.tr("先点击选中一个粒子", "Click a particle first")
            .to_string()
    };
    let follow = ui.add_enabled_ui(has_selection, |ui| {
        small(ui, Icon::Follow, state.chrome.follow_selected, &follow_tip)
    });
    if follow.inner {
        *action = StudioAction::ToggleFollow;
    }
}

fn step_btn(ui: &mut Ui, label: &str, tip: &str) -> bool {
    ui.add(egui::Button::new(RichText::new(label).size(12.5)).min_size(Vec2::new(34.0, 26.0)))
        .on_hover_text(tip)
        .clicked()
}

fn camera_nav_popup(ui: &mut Ui, state: &StudioState, action: &mut StudioAction) {
    let lang = state.chrome.lang;
    let nav_tip = lang.tr(
        "单步导航：旋转 / 平移 / 缩放 / 切换粒子",
        "Navigate: single-click orbit, pan, zoom & particle selection",
    );
    let nav_resp = glass::icon_button(ui, 28.0, false, nav_tip, |p, r, c| {
        icons::paint(p, Icon::Navigate, r, c)
    })
    .on_hover_text(nav_tip);
    let is_3d = state.sim.effective_config.simulation.three_dimensions;
    egui::Popup::menu(&nav_resp)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(196.0);
            if is_3d {
                nav_orbit_row(ui, lang, action);
                ui.add_space(4.0);
            }
            nav_pan_row(ui, lang, is_3d, action);
            ui.add_space(4.0);
            nav_zoom_and_particle_rows(ui, lang, action);
        });
}

fn nav_orbit_row(ui: &mut Ui, lang: UiLang, action: &mut StudioAction) {
    ui.label(
        RichText::new(lang.tr("旋转 (方向键)", "Orbit (Arrows)"))
            .size(11.5)
            .color(text_muted()),
    );
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if step_btn(ui, "←", lang.tr("向左旋转 (←)", "Orbit left (Left)")) {
            *action = StudioAction::Camera(CameraAction::OrbitStep(-1, 0));
        }
        if step_btn(ui, "→", lang.tr("向右旋转 (→)", "Orbit right (Right)")) {
            *action = StudioAction::Camera(CameraAction::OrbitStep(1, 0));
        }
        if step_btn(ui, "↑", lang.tr("向上旋转 (↑)", "Orbit up (Up)")) {
            *action = StudioAction::Camera(CameraAction::OrbitStep(0, 1));
        }
        if step_btn(ui, "↓", lang.tr("向下旋转 (↓)", "Orbit down (Down)")) {
            *action = StudioAction::Camera(CameraAction::OrbitStep(0, -1));
        }
    });
}

fn nav_pan_row(ui: &mut Ui, lang: UiLang, is_3d: bool, action: &mut StudioAction) {
    ui.label(
        RichText::new(if is_3d {
            lang.tr("平移 (Shift+方向键)", "Pan (Shift+Arrows)")
        } else {
            lang.tr("平移 (方向键)", "Pan (Arrows)")
        })
        .size(11.5)
        .color(text_muted()),
    );
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if step_btn(
            ui,
            "←",
            lang.tr("向左平移 (Shift+←)", "Pan left (Shift+Left)"),
        ) {
            *action = StudioAction::Camera(CameraAction::PanStep(-1, 0));
        }
        if step_btn(
            ui,
            "→",
            lang.tr("向右平移 (Shift+→)", "Pan right (Shift+Right)"),
        ) {
            *action = StudioAction::Camera(CameraAction::PanStep(1, 0));
        }
        if step_btn(ui, "↑", lang.tr("向上平移 (Shift+↑)", "Pan up (Shift+Up)")) {
            *action = StudioAction::Camera(CameraAction::PanStep(0, 1));
        }
        if step_btn(
            ui,
            "↓",
            lang.tr("向下平移 (Shift+↓)", "Pan down (Shift+Down)"),
        ) {
            *action = StudioAction::Camera(CameraAction::PanStep(0, -1));
        }
    });
}

fn nav_zoom_and_particle_rows(ui: &mut Ui, lang: UiLang, action: &mut StudioAction) {
    ui.label(
        RichText::new(lang.tr("缩放 (+ / -)", "Zoom (+ / -)"))
            .size(11.5)
            .color(text_muted()),
    );
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if step_btn(ui, "−", lang.tr("缩小 (-)", "Zoom out (-)")) {
            *action = StudioAction::Camera(CameraAction::ZoomStep(-1));
        }
        if step_btn(ui, "+", lang.tr("放大 (+)", "Zoom in (+)")) {
            *action = StudioAction::Camera(CameraAction::ZoomStep(1));
        }
    });
    ui.separator();
    ui.label(
        RichText::new(lang.tr("选择粒子 (N / Shift+N)", "Particle (N / Shift+N)"))
            .size(11.5)
            .color(text_muted()),
    );
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if step_btn(
            ui,
            lang.tr("‹ 上一个", "‹ Prev"),
            lang.tr("选择上一个粒子 (Shift+N)", "Previous particle (Shift+N)"),
        ) {
            *action = StudioAction::CycleParticle(-1);
        }
        if step_btn(
            ui,
            lang.tr("下一个 ›", "Next ›"),
            lang.tr("选择下一个粒子 (N)", "Next particle (N)"),
        ) {
            *action = StudioAction::CycleParticle(1);
        }
    });
}
