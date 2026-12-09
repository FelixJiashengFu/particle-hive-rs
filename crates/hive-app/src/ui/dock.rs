//! The floating glass chrome around the viewport: the three capsules of the top bar, the tool
//! rail with its travelling lens, the brush popover, the camera capsule and the status bar.
//! Everything floats over a full-window scene, so the glass always has particles to bend.

use egui::{Align2, Color32, ComboBox, Id, Pos2, Rect, RichText, Slider, Ui, Vec2};
use hive_core::builtin_presets;

use crate::actions::{CameraAction, StudioAction};
use crate::app_state::{InteractiveTool, StudioState};
use crate::ui::glass::{self, GlassKind, SPRING_PANEL};
use crate::ui::i18n::{preset_text, tool_label};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{
    ACCENT, ACCENT_AMBER, ACCENT_EMERALD, ACCENT_ROSE, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

pub const MARGIN: f32 = 12.0;
pub const BAR_HEIGHT: f32 = 44.0;
pub const GAP: f32 = 10.0;
const RAIL_CELL: f32 = 38.0;

/// Where everything goes this frame (points).
#[derive(Debug, Clone, Copy)]
pub struct StudioLayout {
    pub screen: Rect,
    /// Side cards and how far they are shown (0..=1; they slide out on a spring).
    pub left: Rect,
    pub left_shown: f32,
    pub right: Rect,
    pub right_shown: f32,
    /// The part of the viewport no card covers.
    pub free: Rect,
}

impl StudioLayout {
    pub fn compute(ctx: &egui::Context, screen: Rect, state: &StudioState) -> Self {
        let left_shown = glass::spring(
            ctx,
            Id::unique("left_card_shown"),
            if state.left_panel_open { 1.0 } else { 0.0 },
            SPRING_PANEL,
        )
        .clamp(0.0, 1.0);
        let right_shown = glass::spring(
            ctx,
            Id::unique("right_card_shown"),
            if state.right_panel_open { 1.0 } else { 0.0 },
            SPRING_PANEL,
        )
        .clamp(0.0, 1.0);
        Self::from_parts(
            screen,
            state.left_width,
            state.right_width,
            left_shown,
            right_shown,
        )
    }

    pub fn from_parts(
        screen: Rect,
        left_width: f32,
        right_width: f32,
        left_shown: f32,
        right_shown: f32,
    ) -> Self {
        let top = screen.top() + MARGIN + BAR_HEIGHT + GAP;
        let bottom = (screen.bottom() - MARGIN).max(top + 40.0);
        // On a narrow window the cards give way so the viewport keeps at least 280 points.
        let budget = (screen.width() - 2.0 * MARGIN - 2.0 * GAP - 280.0).max(200.0);
        let want = left_width * left_shown + right_width * right_shown;
        let squeeze = if want > budget { budget / want } else { 1.0 };
        let lw = left_width * squeeze;
        let rw = right_width * squeeze;
        let left = Rect::from_min_max(
            Pos2::new(
                screen.left() + MARGIN - (lw + MARGIN + 24.0) * (1.0 - left_shown),
                top,
            ),
            Pos2::new(
                screen.left() + MARGIN + lw - (lw + MARGIN + 24.0) * (1.0 - left_shown),
                bottom,
            ),
        );
        let right = Rect::from_min_max(
            Pos2::new(
                screen.right() - MARGIN - rw + (rw + MARGIN + 24.0) * (1.0 - right_shown),
                top,
            ),
            Pos2::new(
                screen.right() - MARGIN + (rw + MARGIN + 24.0) * (1.0 - right_shown),
                bottom,
            ),
        );
        let free_left = screen.left() + MARGIN + (lw + GAP) * left_shown;
        let free_right = screen.right() - MARGIN - (rw + GAP) * right_shown;
        let free = Rect::from_min_max(
            Pos2::new(free_left, top),
            Pos2::new(free_right.max(free_left + 40.0), bottom),
        );
        Self {
            screen,
            left,
            left_shown,
            right,
            right_shown,
            free,
        }
    }

    /// The free space as a share of the screen: `(centre, size)` for camera framing.
    pub fn free_region_normalized(&self) -> ([f32; 2], [f32; 2]) {
        let s = self.screen;
        let f = self.free;
        (
            [
                (f.center().x - s.left()) / s.width().max(1.0),
                (f.center().y - s.top()) / s.height().max(1.0),
            ],
            [
                f.width() / s.width().max(1.0),
                f.height() / s.height().max(1.0),
            ],
        )
    }
}

fn bar_pill<R>(
    ctx: &egui::Context,
    id: &str,
    pivot: Align2,
    pos: Pos2,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    glass::floating(
        ctx,
        Id::unique(id),
        pivot,
        pos,
        GlassKind::Dock,
        None,
        egui::Margin::symmetric(8, 6),
        1.0,
        |ui| {
            ui.horizontal(|ui| {
                ui.set_height(BAR_HEIGHT - 12.0);
                ui.spacing_mut().item_spacing.x = 4.0;
                add(ui)
            })
            .inner
        },
    )
}

fn icon(ui: &mut Ui, which: Icon, active: bool, tip: &str) -> bool {
    glass::icon_button(ui, 32.0, active, |p, r, c| icons::paint(p, which, r, c))
        .on_hover_text(tip)
        .clicked()
}

fn text_button(ui: &mut Ui, text: &str, tip: &str) -> bool {
    ui.add(egui::Button::new(RichText::new(text).size(12.5)).corner_radius(14))
        .on_hover_text(tip)
        .clicked()
}

/// The top bar: playback on the left, the preset and files in the middle, search and
/// language on the right.
pub fn show_top_bar(
    ctx: &egui::Context,
    state: &mut StudioState,
    layout: &StudioLayout,
) -> StudioAction {
    let mut action = StudioAction::None;
    let lang = state.lang;
    let s = layout.screen;
    let y = s.top() + MARGIN;

    bar_pill(
        ctx,
        "dock_left",
        Align2::LEFT_TOP,
        Pos2::new(s.left() + MARGIN, y),
        |ui| {
            if icon(
                ui,
                Icon::SidebarLeft,
                state.left_panel_open,
                lang.tr("左侧面板  [", "Left panel  ["),
            ) {
                action = StudioAction::ToggleLeft;
            }
            glass::hairline_v(ui, 30.0);
            let (which, tip) = if state.paused {
                (Icon::Play, lang.tr("运行 (Space)", "Play (Space)"))
            } else {
                (Icon::Pause, lang.tr("暂停 (Space)", "Pause (Space)"))
            };
            if icon(ui, which, !state.paused, tip) {
                action = StudioAction::TogglePlay;
            }
            if icon(
                ui,
                Icon::Step,
                false,
                lang.tr("单步推进 (.)", "Step one pass (.)"),
            ) {
                action = StudioAction::StepOnce;
            }
            if icon(
                ui,
                Icon::Reset,
                false,
                lang.tr("重置模拟 (R)", "Reset simulation (R)"),
            ) {
                action = StudioAction::ResetSim;
            }
            let recording = state.recording.is_some();
            let rec_tip = if recording {
                lang.tr("停止录制", "Stop recording")
            } else {
                lang.tr("录制 PNG 帧序列", "Record a PNG frame sequence")
            };
            let rec = glass::icon_button(ui, 32.0, recording, |p, r, c| {
                if recording {
                    icons::paint(p, Icon::Stop, r, ACCENT_ROSE);
                } else {
                    icons::paint(p, Icon::Record, r, c.gamma_multiply(0.9));
                }
            })
            .on_hover_text(rec_tip);
            if rec.clicked() {
                action = StudioAction::ToggleRecording;
            }
            glass::hairline_v(ui, 30.0);
            ui.label(
                RichText::new(lang.tr("步/帧", "Passes"))
                    .size(11.5)
                    .color(TEXT_SECONDARY),
            );
            let mut passes = state.effective_config.simulation.passes_per_frame;
            ui.spacing_mut().slider_width = 96.0;
            if ui
                .add(Slider::new(&mut passes, 1..=200).show_value(true))
                .on_hover_text(
                    lang.tr("每帧推进的模拟步数", "Simulation passes per rendered frame"),
                )
                .changed()
            {
                state.overrides.sim.passes_per_frame = Some(passes);
                state.recompute_effective();
                action = StudioAction::PassesChanged;
            }
        },
    );

    bar_pill(
        ctx,
        "dock_center",
        Align2::CENTER_TOP,
        Pos2::new(s.center().x, y),
        |ui| {
            let current = state
                .active_preset_id
                .as_deref()
                .and_then(|id| builtin_presets().iter().find(|p| p.id == id))
                .map(|p| preset_text(lang, p.id, p.name, p.summary).0)
                .unwrap_or_else(|| lang.tr("自定义 YAML", "Custom YAML"));
            ui.add_space(4.0);
            ComboBox::from_id_salt("dock_preset_combo")
                .selected_text(RichText::new(current).strong().size(13.0))
                .width(250.0)
                .height(420.0)
                .show_ui(ui, |ui| {
                    for p in builtin_presets() {
                        let selected = state.active_preset_id.as_deref() == Some(p.id);
                        let (title, summary) = preset_text(lang, p.id, p.name, p.summary);
                        if ui
                            .selectable_label(selected, title)
                            .on_hover_text(summary)
                            .clicked()
                        {
                            action = StudioAction::SelectPreset(p);
                        }
                    }
                });
            glass::hairline_v(ui, 30.0);
            if text_button(
                ui,
                lang.tr("打开", "Open"),
                lang.tr("打开 YAML 配置 (Ctrl+O)", "Open YAML (Ctrl+O)"),
            ) {
                action = StudioAction::OpenYaml;
            }
            if text_button(
                ui,
                lang.tr("保存", "Save"),
                lang.tr("保存 YAML 配置 (Ctrl+S)", "Save YAML (Ctrl+S)"),
            ) {
                action = StudioAction::SaveYaml;
            }
            ui.menu_button(
                RichText::new(lang.tr("导出 ▾", "Export ▾")).size(12.5),
                |ui| {
                    for (act, label) in [
                        (
                            StudioAction::SavePng,
                            lang.tr("场景 PNG (1920×1080)", "Scene PNG (1920×1080)"),
                        ),
                        (
                            StudioAction::SaveStudioScreenshot,
                            lang.tr(
                                "工作室截图 (Ctrl+Shift+S)",
                                "Studio screenshot (Ctrl+Shift+S)",
                            ),
                        ),
                        (StudioAction::ExportXyz, "Extended XYZ (.xyz)"),
                        (
                            StudioAction::ExportCsv,
                            lang.tr("热力学 CSV (.csv)", "Thermodynamics CSV (.csv)"),
                        ),
                        (
                            StudioAction::ExportJson,
                            lang.tr("汇总 JSON (.json)", "Summary JSON (.json)"),
                        ),
                    ] {
                        if ui.button(label).clicked() {
                            action = act;
                            ui.close();
                        }
                    }
                },
            );
        },
    );

    bar_pill(
        ctx,
        "dock_right",
        Align2::RIGHT_TOP,
        Pos2::new(s.right() - MARGIN, y),
        |ui| {
            let search = ui
                .add(
                    egui::Button::new(
                        RichText::new(format!("⌕  {}   Ctrl K", lang.tr("搜索", "Search")))
                            .size(12.5)
                            .color(TEXT_SECONDARY),
                    )
                    .corner_radius(14),
                )
                .on_hover_text(lang.tr(
                    "命令面板：预设、工具与操作",
                    "Command palette: presets, tools and actions",
                ));
            if search.clicked() {
                action = StudioAction::OpenPalette;
            }
            if icon(
                ui,
                Icon::Help,
                state.help_open,
                lang.tr("键盘快捷键 (F1)", "Keyboard shortcuts (F1)"),
            ) {
                action = StudioAction::ToggleHelp;
            }
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(lang.toggle_label())
                            .strong()
                            .size(12.0)
                            .color(ACCENT),
                    )
                    .corner_radius(14),
                )
                .on_hover_text(lang.tr(
                    "切换界面语言 (中文 / English)",
                    "Switch UI language (中文 / English)",
                ))
                .clicked()
            {
                action = StudioAction::ToggleLanguage;
            }
            glass::hairline_v(ui, 30.0);
            if icon(
                ui,
                Icon::SidebarRight,
                state.right_panel_open,
                lang.tr("右侧面板  ]", "Right panel  ]"),
            ) {
                action = StudioAction::ToggleRight;
            }
        },
    );

    action
}

/// The tool rail on the left edge of the viewport, and the brush popover beside it.
pub fn show_tool_rail(
    ctx: &egui::Context,
    state: &mut StudioState,
    layout: &StudioLayout,
) -> (StudioAction, Rect) {
    let lang = state.lang;
    let mut action = StudioAction::None;
    let free = layout.free;
    let selected = InteractiveTool::ALL
        .iter()
        .position(|&t| t == state.active_tool)
        .unwrap_or(0);
    let rail = glass::floating(
        ctx,
        Id::unique("tool_rail"),
        Align2::LEFT_CENTER,
        Pos2::new(free.left(), free.center().y),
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
                    format!("{}  ({})", tool_label(lang, t), t.shortcut())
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
        if state.active_tool.is_brush() {
            1.0
        } else {
            0.0
        },
        SPRING_PANEL,
    )
    .clamp(0.0, 1.0);
    if brush_open > 0.01 {
        glass::floating(
            ctx,
            Id::unique("brush_popover"),
            Align2::LEFT_TOP,
            Pos2::new(
                rail_rect.right() + GAP - (1.0 - brush_open) * 12.0,
                rail_rect.top(),
            ),
            GlassKind::Panel,
            Some(18.0),
            egui::Margin::symmetric(12, 10),
            brush_open,
            |ui| {
                ui.set_width(196.0);
                ui.spacing_mut().slider_width = 120.0;
                ui.label(
                    RichText::new(tool_label(lang, state.active_tool))
                        .strong()
                        .size(13.5)
                        .color(Color32::WHITE),
                );
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(lang.tr("半径", "Radius"))
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                    );
                    ui.add(
                        Slider::new(&mut state.brush_radius, 1.0..=100.0)
                            .clamping(egui::SliderClamping::Never),
                    );
                });
                if state.active_tool == InteractiveTool::Spawn {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(lang.tr("物种", "Species"))
                                .size(12.0)
                                .color(TEXT_SECONDARY),
                        );
                        let name = state
                            .effective_config
                            .particles
                            .get(state.spawn_species_idx)
                            .map(|s| s.name.clone())
                            .unwrap_or_else(|| "default".into());
                        ComboBox::from_id_salt("spawn_species_combo")
                            .selected_text(name)
                            .width(110.0)
                            .show_ui(ui, |ui| {
                                for (idx, sp) in state.effective_config.particles.iter().enumerate()
                                {
                                    ui.selectable_value(
                                        &mut state.spawn_species_idx,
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
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            Slider::new(&mut state.brush_strength, 1.0..=150.0)
                                .clamping(egui::SliderClamping::Never),
                        );
                    });
                }
                ui.label(
                    RichText::new(lang.tr(
                        "滚轮调节半径 · 右键旋转/平移",
                        "Scroll: radius · RMB: orbit/pan",
                    ))
                    .size(11.0)
                    .color(TEXT_MUTED),
                );
            },
        );
    }
    (action, rail_rect)
}

/// The camera capsule at the top right of the viewport.
pub fn show_camera_pill(
    ctx: &egui::Context,
    state: &StudioState,
    layout: &StudioLayout,
    has_selection: bool,
) -> StudioAction {
    let lang = state.lang;
    let mut action = StudioAction::None;
    let free = layout.free;
    glass::floating(
        ctx,
        Id::unique("camera_pill"),
        Align2::RIGHT_TOP,
        Pos2::new(free.right(), free.top()),
        GlassKind::Dock,
        None,
        egui::Margin::symmetric(7, 5),
        1.0,
        |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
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
                        action = StudioAction::Camera(cam);
                    }
                }
                glass::hairline_v(ui, 26.0);
                let small = |ui: &mut Ui, which: Icon, active: bool, tip: &str| {
                    glass::icon_button(ui, 28.0, active, |p, r, c| icons::paint(p, which, r, c))
                        .on_hover_text(tip)
                        .clicked()
                };
                if small(
                    ui,
                    Icon::Fit,
                    false,
                    lang.tr("自适应取景 (F)", "Fit to the free space (F)"),
                ) {
                    action = StudioAction::Camera(CameraAction::Fit);
                }
                if small(
                    ui,
                    Icon::AutoRotate,
                    state.auto_rotate,
                    lang.tr("自动旋转 (A)", "Auto-rotate (A)"),
                ) {
                    action = StudioAction::ToggleAutoRotate;
                }
                let follow_tip = if has_selection {
                    lang.tr("相机跟随选中粒子 (G)", "Follow the selected particle (G)")
                } else {
                    lang.tr("先点击选中一个粒子", "Click a particle first")
                };
                let follow = ui.add_enabled_ui(has_selection, |ui| {
                    small(ui, Icon::Follow, state.follow_selected, follow_tip)
                });
                if follow.inner {
                    action = StudioAction::ToggleFollow;
                }
            });
        },
    );
    action
}

/// Live numbers for the status bar.
#[derive(Debug, Clone, Copy, Default)]
pub struct Telemetry {
    pub step: u64,
    pub time: f64,
    pub count: usize,
    pub temperature: Option<f32>,
    /// Relative drift of the total energy since the last reset, when the run is microcanonical.
    pub energy_drift: Option<f64>,
}

/// The status capsule at the bottom of the viewport.
pub fn show_status_bar(
    ctx: &egui::Context,
    state: &StudioState,
    layout: &StudioLayout,
    t: Telemetry,
) -> Rect {
    let lang = state.lang;
    let free = layout.free;
    let wide = free.width() > 760.0;
    glass::floating(
        ctx,
        Id::unique("status_bar"),
        Align2::CENTER_BOTTOM,
        Pos2::new(free.center().x, free.bottom()),
        GlassKind::Dock,
        None,
        egui::Margin::symmetric(14, 6),
        1.0,
        |ui| {
            ui.horizontal(|ui| {
                ui.set_height(22.0);
                ui.spacing_mut().item_spacing.x = 10.0;
                let (dot, label) = if let Some(rec) = &state.recording {
                    (ACCENT_ROSE, format!("REC {}", rec.frames_written))
                } else if state.paused {
                    (ACCENT_AMBER, lang.tr("已暂停", "Paused").to_string())
                } else {
                    (ACCENT_EMERALD, lang.tr("运行中", "Running").to_string())
                };
                let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, dot);
                ui.label(RichText::new(label).size(12.0).strong().color(TEXT_PRIMARY));
                let mono = |s: String| {
                    RichText::new(s)
                        .size(12.0)
                        .monospace()
                        .color(TEXT_SECONDARY)
                };
                ui.label(mono(format!("{:.0} FPS", state.fps_smoothed)));
                if wide {
                    ui.label(mono(format!(
                        "{:.0} {}",
                        state.sims_per_sec,
                        lang.tr("步/秒", "steps/s")
                    )));
                }
                ui.label(mono(format!("N {}", t.count)));
                ui.label(mono(format!("{} {}", lang.tr("步", "step"), t.step)));
                ui.label(mono(format!("t {:.3}", t.time)));
                if let Some(temp) = t.temperature {
                    ui.label(mono(format!("T {temp:.3}")));
                }
                if let Some(drift) = t.energy_drift {
                    let col = if drift.abs() < 0.01 {
                        ACCENT_EMERALD
                    } else {
                        ACCENT_AMBER
                    };
                    ui.label(
                        RichText::new(format!("ΔE/E₀ {:+.3}%", drift * 100.0))
                            .size(12.0)
                            .monospace()
                            .color(col),
                    )
                    .on_hover_text(lang.tr(
                        "微正则 (NVE) 运行自上次重置以来的总能量相对漂移",
                        "Relative drift of the total energy since the last reset (NVE runs)",
                    ));
                }
                let dim = if state.effective_config.simulation.three_dimensions {
                    "3D"
                } else {
                    "2D"
                };
                ui.label(
                    RichText::new(dim)
                        .size(11.5)
                        .strong()
                        .monospace()
                        .color(ACCENT),
                );
            });
        },
    )
    .response
    .rect
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Rect {
        Rect::from_min_size(Pos2::ZERO, Vec2::new(1480.0, 920.0))
    }

    #[test]
    fn layout_leaves_free_space_between_open_cards() {
        let l = StudioLayout::from_parts(screen(), 340.0, 360.0, 1.0, 1.0);
        assert!((l.left.left() - MARGIN).abs() < 1e-3);
        assert!((l.right.right() - (1480.0 - MARGIN)).abs() < 1e-3);
        assert!((l.free.left() - (l.left.right() + GAP)).abs() < 1e-3);
        assert!((l.free.right() - (l.right.left() - GAP)).abs() < 1e-3);
        assert!(l.free.top() > BAR_HEIGHT);
        let (c, s) = l.free_region_normalized();
        assert!(c[0] > 0.0 && c[0] < 1.0 && s[0] < 1.0);
    }

    #[test]
    fn hidden_cards_slide_off_screen_and_free_the_viewport() {
        let l = StudioLayout::from_parts(screen(), 340.0, 360.0, 0.0, 0.0);
        assert!(l.left.right() < 0.0);
        assert!(l.right.left() > 1480.0);
        assert!((l.free.left() - MARGIN).abs() < 1e-3);
        assert!((l.free.right() - (1480.0 - MARGIN)).abs() < 1e-3);
    }

    #[test]
    fn narrow_windows_squeeze_the_cards_but_keep_a_viewport() {
        let narrow = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0));
        let l = StudioLayout::from_parts(narrow, 500.0, 500.0, 1.0, 1.0);
        assert!(l.free.width() >= 279.0, "free {}", l.free.width());
        assert!(l.left.width() < 500.0);
    }
}
