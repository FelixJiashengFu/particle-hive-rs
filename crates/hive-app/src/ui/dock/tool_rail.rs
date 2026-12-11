use egui::{Align2, ComboBox, Id, Pos2, Rect, RichText, Slider};

use crate::actions::StudioAction;
use crate::app_state::{InteractiveTool, StudioState};
use crate::ui::glass::{self, GlassKind, SPRING_PANEL};
use crate::ui::i18n::tool_label;
use crate::ui::icons::{self, Icon};
use crate::ui::panels::RailSide;
use crate::ui::theme::{strong, text_muted, text_secondary};

use super::{StudioLayout, GAP, RAIL_CELL};

/// The tool rail on one side of the viewport, and the brush popover beside it.
pub fn show_tool_rail(
    ctx: &egui::Context,
    state: &mut StudioState,
    layout: &StudioLayout,
) -> (StudioAction, Rect) {
    let lang = state.chrome.lang;
    let mut action = StudioAction::None;
    let free = layout.free;
    let selected = InteractiveTool::ALL
        .iter()
        .position(|&t| t == state.tool.active_tool)
        .unwrap_or(0);
    let on_right = layout.rail == RailSide::Right;
    let rail = glass::floating(
        ctx,
        Id::unique("tool_rail"),
        if on_right {
            Align2::RIGHT_CENTER
        } else {
            Align2::LEFT_CENTER
        },
        Pos2::new(
            if on_right { free.right() } else { free.left() },
            free.center().y,
        ),
        GlassKind::Dock,
        None,
        egui::Margin::same(5),
        1.0,
        |ui| {
            glass::lens_rail(
                ui,
                Id::unique("tool_rail_lens"),
                InteractiveTool::ALL.len(),
                selected,
                RAIL_CELL,
                |p, i, r, c| icons::paint(p, Icon::for_tool(InteractiveTool::ALL[i]), r, c),
                |i| {
                    let t = InteractiveTool::ALL[i];
                    state
                        .chrome
                        .single_key_shortcuts
                        .format_tooltip(tool_label(lang, t), t.shortcut())
                },
            )
        },
    );
    if let Some(i) = rail.inner {
        action = StudioAction::SetTool(InteractiveTool::ALL[i]);
    }
    let rail_rect = rail.response.rect;

    let brush_open = glass::spring(
        ctx,
        Id::unique("brush_popover_shown"),
        if state.tool.active_tool.is_brush() {
            1.0
        } else {
            0.0
        },
        SPRING_PANEL,
    )
    .clamp(0.0, 1.0);
    if brush_open > 0.01 {
        show_brush_popover(ctx, state, rail_rect, on_right, brush_open);
    }
    (action, rail_rect)
}

fn show_brush_popover(
    ctx: &egui::Context,
    state: &mut StudioState,
    rail_rect: Rect,
    on_right: bool,
    brush_open: f32,
) {
    let lang = state.chrome.lang;
    let slide = (1.0 - brush_open) * 12.0;
    glass::floating(
        ctx,
        Id::unique("brush_popover"),
        if on_right {
            Align2::RIGHT_TOP
        } else {
            Align2::LEFT_TOP
        },
        if on_right {
            Pos2::new(rail_rect.left() - GAP + slide, rail_rect.top())
        } else {
            Pos2::new(rail_rect.right() + GAP - slide, rail_rect.top())
        },
        GlassKind::Panel,
        Some(18.0),
        egui::Margin::symmetric(12, 10),
        brush_open,
        |ui| {
            ui.set_width(196.0);
            ui.spacing_mut().slider_width = 120.0;
            ui.label(
                RichText::new(tool_label(lang, state.tool.active_tool))
                    .strong()
                    .size(13.5)
                    .color(strong()),
            );
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(lang.tr("半径", "Radius"))
                        .size(12.0)
                        .color(text_secondary()),
                );
                ui.add(
                    Slider::new(&mut state.tool.brush_radius, 1.0..=100.0)
                        .clamping(egui::SliderClamping::Never),
                );
            });
            if state.tool.active_tool == InteractiveTool::Spawn {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(lang.tr("物种", "Species"))
                            .size(12.0)
                            .color(text_secondary()),
                    );
                    let name = state
                        .sim
                        .effective_config
                        .particles
                        .get(state.tool.spawn_species_idx)
                        .map(|s| s.name.clone())
                        .unwrap_or_else(|| "default".into());
                    ComboBox::from_id_salt("spawn_species_combo")
                        .selected_text(name)
                        .width(110.0)
                        .show_ui(ui, |ui| {
                            for (idx, sp) in state.sim.effective_config.particles.iter().enumerate()
                            {
                                ui.selectable_value(
                                    &mut state.tool.spawn_species_idx,
                                    idx,
                                    &sp.name,
                                );
                            }
                        });
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(lang.tr("强度", "Strength"))
                            .size(12.0)
                            .color(text_secondary()),
                    );
                    ui.add(
                        Slider::new(&mut state.tool.brush_strength, 1.0..=150.0)
                            .clamping(egui::SliderClamping::Never),
                    );
                });
            }
            ui.label(
                RichText::new(lang.tr(
                    "鼠标滚轮调半径 · 触控板双指滑动平移",
                    "Wheel: brush radius · Two-finger slide: pan",
                ))
                .size(11.0)
                .color(text_muted()),
            );
        },
    );
}
