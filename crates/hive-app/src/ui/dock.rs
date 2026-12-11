//! The floating glass chrome around the viewport: the three capsules of the top bar, the tool
//! rail with its travelling lens, the brush popover, the camera capsule and the status bar.
//! Everything floats over a full-window scene, so the glass always has particles to bend.

use egui::{Align2, Color32, ComboBox, CornerRadius, Id, Pos2, Rect, RichText, Slider, Ui, Vec2};
use hive_core::{builtin_presets, MAX_PASSES_PER_FRAME};

use crate::actions::{CameraAction, StudioAction};
use crate::app_state::{InteractiveTool, SingleKeyShortcutMode, StudioState};
use crate::history::PlaybackMode;
use crate::ui::glass::{self, GlassKind, SPRING_PANEL};
use crate::ui::i18n::{preset_text, tool_label, UiLang};
use crate::ui::icons::{self, Icon};
use crate::ui::panels::{DockLayout, DockSide, LayoutPreset, PanelId, RailSide};
use crate::ui::theme::{
    self, accent, accent_dim, amber, emerald, labeled_combo_box, rose, strong, text_muted,
    text_primary, text_secondary,
};

pub const MARGIN: f32 = 12.0;
pub const BAR_HEIGHT: f32 = 44.0;
pub const GAP: f32 = 10.0;
const RAIL_CELL: f32 = 38.0;

/// Where everything goes this frame: the dockable panels' geometry.
pub type StudioLayout = DockLayout;

fn panel_action_label(id: PanelId, lang: UiLang, zh: &str, en: &str) -> String {
    format!("{}: {}", id.label(lang), lang.tr(zh, en))
}

fn panel_reset_label(id: PanelId, lang: UiLang, kind: DockSide) -> String {
    let panel = id.label(lang);
    match (lang, kind) {
        (UiLang::En, DockSide::Left | DockSide::Right) => format!("Reset {panel} width"),
        (UiLang::En, DockSide::Top | DockSide::Bottom) => format!("Reset {panel} height"),
        (UiLang::En, DockSide::Float) => format!("Reset {panel} floating size"),
        (UiLang::Zh, DockSide::Left | DockSide::Right) => format!("重置{panel}宽度"),
        (UiLang::Zh, DockSide::Top | DockSide::Bottom) => format!("重置{panel}高度"),
        (UiLang::Zh, DockSide::Float) => format!("重置{panel}浮动尺寸"),
        (UiLang::Uk, DockSide::Left | DockSide::Right) => {
            panel_action_label(id, lang, "重置面板宽度", "Reset panel width")
        }
        (UiLang::Uk, DockSide::Top | DockSide::Bottom) => {
            panel_action_label(id, lang, "重置面板高度", "Reset panel height")
        }
        (UiLang::Uk, DockSide::Float) => {
            panel_action_label(id, lang, "重置浮动尺寸", "Reset floating size")
        }
    }
}

/// The Layout menu: ready-made arrangements, where each panel docks, and the rail's side.
fn layout_menu(ui: &mut Ui, state: &mut StudioState, action: &mut StudioAction) {
    let lang = state.chrome.lang;
    let resp = glass::icon_button(
        ui,
        32.0,
        false,
        lang.tr("布局菜单", "Layout menu"),
        |p, r, c| icons::paint(p, Icon::Layout, r, c),
    )
    .on_hover_text(lang.tr(
        "布局：拖动面板顶部的把手可停靠到任意边缘",
        "Layout: drag a panel by its grip to dock it to any edge",
    ));
    egui::Popup::menu(&resp)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(260.0);
            ui.label(
                RichText::new(lang.tr("预设布局", "Arrangements"))
                    .size(11.5)
                    .color(text_muted()),
            );
            for preset in LayoutPreset::ALL {
                if ui.button(preset.label(lang)).clicked() {
                    *action = StudioAction::ApplyLayout(preset);
                    ui.close();
                }
            }
            ui.separator();
            for id in PanelId::ALL {
                ui.label(RichText::new(id.label(lang)).size(11.5).color(text_muted()));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let current = state.chrome.panels.get(id).side;
                    for side in [
                        DockSide::Left,
                        DockSide::Right,
                        DockSide::Top,
                        DockSide::Bottom,
                        DockSide::Float,
                    ] {
                        let short = match side {
                            DockSide::Left => lang.tr("左", "Left"),
                            DockSide::Right => lang.tr("右", "Right"),
                            DockSide::Top => lang.tr("上", "Top"),
                            DockSide::Bottom => lang.tr("下", "Bottom"),
                            DockSide::Float => lang.tr("浮动", "Float"),
                        };
                        if ui
                            .selectable_label(current == side, short)
                            .on_hover_text(side.label(lang))
                            .clicked()
                        {
                            *action = StudioAction::DockPanel(id, side);
                        }
                    }
                });
                let place = *state.chrome.panels.get(id);
                let step_min = Vec2::new(24.0, 24.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    match place.side {
                        DockSide::Left | DockSide::Right => {
                            ui.label(
                                RichText::new(format!(
                                    "{} {:.0}",
                                    lang.tr("宽度", "Width"),
                                    place.width
                                ))
                                .size(11.0)
                                .color(text_secondary()),
                            );
                            if theme::labeled_compact_button(
                                ui,
                                "−",
                                &panel_action_label(
                                    id,
                                    lang,
                                    "变窄 (Alt+←)",
                                    "Narrower (Alt+Left)",
                                ),
                                step_min,
                            )
                            .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, -1, 0);
                            }
                            if theme::labeled_compact_button(
                                ui,
                                "+",
                                &panel_action_label(id, lang, "加宽 (Alt+→)", "Wider (Alt+Right)"),
                                step_min,
                            )
                            .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, 1, 0);
                            }
                            if theme::labeled_compact_button(
                                ui,
                                lang.tr("重置", "Reset"),
                                &panel_reset_label(id, lang, place.side),
                                step_min,
                            )
                            .clicked()
                            {
                                *action = StudioAction::ResetPanelSize(id);
                            }
                        }
                        DockSide::Top | DockSide::Bottom => {
                            ui.label(
                                RichText::new(format!(
                                    "{} {:.0}",
                                    lang.tr("高度", "Height"),
                                    place.height
                                ))
                                .size(11.0)
                                .color(text_secondary()),
                            );
                            if theme::labeled_compact_button(
                                ui,
                                "−",
                                &panel_action_label(id, lang, "变矮 (Alt+↓)", "Shorter (Alt+Down)"),
                                step_min,
                            )
                            .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, 0, -1);
                            }
                            if theme::labeled_compact_button(
                                ui,
                                "+",
                                &panel_action_label(id, lang, "加高 (Alt+↑)", "Taller (Alt+Up)"),
                                step_min,
                            )
                            .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, 0, 1);
                            }
                            if theme::labeled_compact_button(
                                ui,
                                lang.tr("重置", "Reset"),
                                &panel_reset_label(id, lang, place.side),
                                step_min,
                            )
                            .clicked()
                            {
                                *action = StudioAction::ResetPanelSize(id);
                            }
                        }
                        DockSide::Float => {
                            ui.label(
                                RichText::new(format!(
                                    "{} {:.0}",
                                    lang.tr("宽", "W"),
                                    place.float_size[0]
                                ))
                                .size(11.0)
                                .color(text_secondary()),
                            );
                            if theme::labeled_compact_button(
                                ui,
                                "−",
                                &panel_action_label(
                                    id,
                                    lang,
                                    "变窄 (Alt+←)",
                                    "Narrower (Alt+Left)",
                                ),
                                step_min,
                            )
                            .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, -1, 0);
                            }
                            if theme::labeled_compact_button(
                                ui,
                                "+",
                                &panel_action_label(id, lang, "加宽 (Alt+→)", "Wider (Alt+Right)"),
                                step_min,
                            )
                            .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, 1, 0);
                            }
                            ui.label(
                                RichText::new(format!(
                                    "{} {:.0}",
                                    lang.tr("高", "H"),
                                    place.float_size[1]
                                ))
                                .size(11.0)
                                .color(text_secondary()),
                            );
                            if theme::labeled_compact_button(
                                ui,
                                "−",
                                &panel_action_label(id, lang, "变矮 (Alt+↓)", "Shorter (Alt+Down)"),
                                step_min,
                            )
                            .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, 0, -1);
                            }
                            if theme::labeled_compact_button(
                                ui,
                                "+",
                                &panel_action_label(id, lang, "加高 (Alt+↑)", "Taller (Alt+Up)"),
                                step_min,
                            )
                            .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, 0, 1);
                            }
                            if theme::labeled_compact_button(
                                ui,
                                lang.tr("重置", "Reset"),
                                &panel_reset_label(id, lang, place.side),
                                step_min,
                            )
                            .clicked()
                            {
                                *action = StudioAction::ResetPanelSize(id);
                            }
                        }
                    }
                });
            }
            if state.chrome.panels.shares_edge() {
                let step_min = Vec2::new(24.0, 24.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(
                        RichText::new(format!(
                            "{} {:.0}%",
                            lang.tr("分割比例", "Split"),
                            state.chrome.panels.split * 100.0
                        ))
                        .size(11.5)
                        .color(text_muted()),
                    );
                    if theme::labeled_compact_button(
                        ui,
                        "−",
                        lang.tr("减小工作台占比 (Alt+,)", "Decrease workbench share (Alt+,)"),
                        step_min,
                    )
                    .clicked()
                    {
                        *action = StudioAction::AdjustSplit(-1);
                    }
                    if theme::labeled_compact_button(
                        ui,
                        "+",
                        lang.tr("增大工作台占比 (Alt+.)", "Increase workbench share (Alt+.)"),
                        step_min,
                    )
                    .clicked()
                    {
                        *action = StudioAction::AdjustSplit(1);
                    }
                    if theme::labeled_compact_button(
                        ui,
                        lang.tr("重置", "Reset"),
                        lang.tr("重置分割比例为 50%", "Reset split ratio to 50%"),
                        step_min,
                    )
                    .clicked()
                    {
                        *action = StudioAction::ResetSplit;
                    }
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(lang.tr("工具栏", "Tool rail"))
                        .size(11.5)
                        .color(text_muted()),
                );
                ui.selectable_value(
                    &mut state.chrome.panels.rail,
                    RailSide::Left,
                    lang.tr("左", "Left"),
                );
                ui.selectable_value(
                    &mut state.chrome.panels.rail,
                    RailSide::Right,
                    lang.tr("右", "Right"),
                );
            });
            ui.label(
                RichText::new(lang.tr(
                    "提示：也可用 Alt+方向键 调整面板尺寸，Alt+, / Alt+. 调整分割比例",
                    "Tip: use Alt+Arrows to resize panels and Alt+, / Alt+. to adjust split",
                ))
                .size(10.5)
                .color(text_muted()),
            );
        });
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
    glass::icon_button(ui, 32.0, active, tip, |p, r, c| {
        icons::paint(p, which, r, c)
    })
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
    let lang = state.chrome.lang;
    let shortcut_mode = state.chrome.single_key_shortcuts;
    let s = layout.screen;
    let y = s.top() + MARGIN;

    bar_pill(
        ctx,
        "dock_left",
        Align2::LEFT_TOP,
        Pos2::new(s.left() + MARGIN, y),
        |ui| {
            let workbench_tip = shortcut_mode.format_tooltip(
                lang.tr("工作台面板（预设/参数/退火/YAML）", "Workbench panel"),
                "[",
            );
            if icon(
                ui,
                Icon::SidebarLeft,
                state.chrome.panels.workbench.open,
                &workbench_tip,
            ) {
                action = StudioAction::ToggleLeft;
            }
            glass::hairline_v(ui, 30.0);
            let back_tip = if shortcut_mode == SingleKeyShortcutMode::Enabled {
                shortcut_mode.format_tooltip(lang.tr("后退一帧", "Step back"), ",")
            } else {
                lang.tr("后退一帧", "Step back").to_string()
            };
            if icon(ui, Icon::StepBack, false, &back_tip) {
                action = StudioAction::StepBack;
            }
            let (which, tip) = if state.sim.paused {
                (
                    Icon::Play,
                    shortcut_mode.format_tooltip(lang.tr("运行", "Play"), "Space"),
                )
            } else {
                (
                    Icon::Pause,
                    shortcut_mode.format_tooltip(lang.tr("暂停", "Pause"), "Space"),
                )
            };
            if icon(ui, which, !state.sim.paused, &tip) {
                action = StudioAction::TogglePlay;
            }
            let step_tip =
                shortcut_mode.format_tooltip(lang.tr("单步推进 / 前进一帧", "Step forward"), ".");
            if icon(ui, Icon::Step, false, &step_tip) {
                action = StudioAction::StepOnce;
            }
            let reset_tip =
                shortcut_mode.format_tooltip(lang.tr("重置模拟", "Reset simulation"), "R");
            if icon(ui, Icon::Reset, false, &reset_tip) {
                action = StudioAction::ResetSim;
            }
            let recording = state.chrome.recording.is_some();
            let rec_tip = if recording {
                lang.tr("停止录制", "Stop recording")
            } else {
                lang.tr("录制 PNG 帧序列", "Record a PNG frame sequence")
            };
            let rec = glass::icon_button(ui, 32.0, recording, rec_tip, |p, r, c| {
                if recording {
                    icons::paint(p, Icon::Stop, r, rose());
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
                    .color(text_secondary()),
            );
            let mut passes = state.sim.effective_config.simulation.passes_per_frame;
            ui.spacing_mut().slider_width = 96.0;
            if ui
                .add(Slider::new(&mut passes, 1..=MAX_PASSES_PER_FRAME).show_value(true))
                .on_hover_text(
                    lang.tr("每帧推进的模拟步数", "Simulation passes per rendered frame"),
                )
                .changed()
            {
                state.sim.overrides.sim.passes_per_frame = Some(passes);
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
                .sim
                .active_preset_id
                .as_deref()
                .and_then(|id| builtin_presets().iter().find(|p| p.id == id))
                .map(|p| preset_text(lang, p.id, p.name, p.summary).0)
                .unwrap_or_else(|| lang.tr("自定义 YAML", "Custom YAML"));
            ui.add_space(4.0);
            let preset_combo_resp = ComboBox::from_id_salt("dock_preset_combo")
                .selected_text(RichText::new(current).strong().size(13.0))
                .width(250.0)
                .height(420.0)
                .show_ui(ui, |ui| {
                    for p in builtin_presets() {
                        let selected = state.sim.active_preset_id.as_deref() == Some(p.id);
                        let (title, summary) = preset_text(lang, p.id, p.name, p.summary);
                        if ui
                            .selectable_label(selected, title)
                            .on_hover_text(summary)
                            .clicked()
                        {
                            action = StudioAction::SelectPreset(p);
                        }
                    }
                })
                .response;
            glass::a11y_name(
                &preset_combo_resp,
                format!("{}: {current}", lang.tr("预设", "Preset")),
            );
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
                        (
                            StudioAction::ExportBundle,
                            lang.tr("完整分析包（目录）", "Analytics bundle (folder)"),
                        ),
                        (
                            StudioAction::ExportBundle,
                            lang.tr("完整分析包（目录）", "Analytics bundle (folder)"),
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
                            .color(text_secondary()),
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
                state.chrome.help_open,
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
                            .color(accent()),
                    )
                    .corner_radius(14),
                )
                .on_hover_text(lang.tr(
                    "切换界面语言 (中文 / English / Українська)",
                    "Switch UI language (中文 / English / Українська)",
                ))
                .clicked()
            {
                action = StudioAction::ToggleLanguage;
            }
            if icon(
                ui,
                Icon::Appearance,
                false,
                lang.tr(
                    "外观：主题、背景与强调色",
                    "Appearance: themes, backdrop and accent",
                ),
            ) {
                action = StudioAction::OpenAppearance;
            }
            layout_menu(ui, state, &mut action);
            glass::hairline_v(ui, 30.0);
            let inspector_tip = shortcut_mode.format_tooltip(
                lang.tr("检视器面板（视觉/分析/外观）", "Inspector panel"),
                "]",
            );
            if icon(
                ui,
                Icon::SidebarRight,
                state.chrome.panels.inspector.open,
                &inspector_tip,
            ) {
                action = StudioAction::ToggleRight;
            }
        },
    );

    action
}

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
                        let name = state
                            .sim
                            .effective_config
                            .particles
                            .get(state.tool.spawn_species_idx)
                            .map(|s| s.name.clone())
                            .unwrap_or_else(|| "default".into());
                        labeled_combo_box(
                            ui,
                            RichText::new(lang.tr("物种", "Species"))
                                .size(12.0)
                                .color(text_secondary()),
                            "spawn_species_combo",
                            name,
                            Some(110.0),
                            |ui| {
                                for (idx, sp) in
                                    state.sim.effective_config.particles.iter().enumerate()
                                {
                                    ui.selectable_value(
                                        &mut state.tool.spawn_species_idx,
                                        idx,
                                        &sp.name,
                                    );
                                }
                            },
                        );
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
    (action, rail_rect)
}

/// The camera capsule at the top of the viewport, opposite the tool rail.
pub fn show_camera_pill(
    ctx: &egui::Context,
    state: &StudioState,
    layout: &StudioLayout,
    has_selection: bool,
) -> StudioAction {
    let lang = state.chrome.lang;
    let mut action = StudioAction::None;
    let free = layout.free;
    // Opposite the tool rail, so the two never meet on a short scene, and clear of floating
    // panels in its row (it steps along the row past them).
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
    let (pivot, pos) = if layout.rail == RailSide::Right {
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
    };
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
                let ortho_active = state.visuals.orthographic;
                let ortho_btn =
                    egui::Button::new(RichText::new(lang.tr("正交", "Ortho")).size(12.0).color(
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
                    action = StudioAction::Camera(CameraAction::ToggleOrthographic);
                }
                glass::hairline_v(ui, 26.0);
                let small = |ui: &mut Ui, which: Icon, active: bool, tip: &str| {
                    glass::icon_button(ui, 28.0, active, tip, |p, r, c| {
                        icons::paint(p, which, r, c)
                    })
                    .on_hover_text(tip)
                    .clicked()
                };
                let shortcut_mode = state.chrome.single_key_shortcuts;
                let fit_tip = shortcut_mode
                    .format_tooltip(lang.tr("自适应取景", "Fit to the free space"), "F");
                if small(ui, Icon::Fit, false, &fit_tip) {
                    action = StudioAction::Camera(CameraAction::Fit);
                }
                let rotate_tip =
                    shortcut_mode.format_tooltip(lang.tr("自动旋转", "Auto-rotate"), "A");
                if small(ui, Icon::AutoRotate, state.chrome.auto_rotate, &rotate_tip) {
                    action = StudioAction::ToggleAutoRotate;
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
                    action = StudioAction::ToggleFollow;
                }
                glass::hairline_v(ui, 26.0);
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
                        let step_btn = |ui: &mut Ui, label: &str, tip: &str| {
                            theme::labeled_compact_button(
                                ui,
                                RichText::new(label).size(12.5),
                                tip,
                                Vec2::new(34.0, 26.0),
                            )
                            .clicked()
                        };
                        if is_3d {
                            ui.label(
                                RichText::new(lang.tr("旋转 (方向键)", "Orbit (Arrows)"))
                                    .size(11.5)
                                    .color(text_muted()),
                            );
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if step_btn(ui, "←", lang.tr("向左旋转 (←)", "Orbit left (Left)"))
                                {
                                    action = StudioAction::Camera(CameraAction::OrbitStep(-1, 0));
                                }
                                if step_btn(ui, "→", lang.tr("向右旋转 (→)", "Orbit right (Right)"))
                                {
                                    action = StudioAction::Camera(CameraAction::OrbitStep(1, 0));
                                }
                                if step_btn(ui, "↑", lang.tr("向上旋转 (↑)", "Orbit up (Up)"))
                                {
                                    action = StudioAction::Camera(CameraAction::OrbitStep(0, 1));
                                }
                                if step_btn(ui, "↓", lang.tr("向下旋转 (↓)", "Orbit down (Down)"))
                                {
                                    action = StudioAction::Camera(CameraAction::OrbitStep(0, -1));
                                }
                            });
                            ui.add_space(4.0);
                        }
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
                                action = StudioAction::Camera(CameraAction::PanStep(-1, 0));
                            }
                            if step_btn(
                                ui,
                                "→",
                                lang.tr("向右平移 (Shift+→)", "Pan right (Shift+Right)"),
                            ) {
                                action = StudioAction::Camera(CameraAction::PanStep(1, 0));
                            }
                            if step_btn(ui, "↑", lang.tr("向上平移 (Shift+↑)", "Pan up (Shift+Up)"))
                            {
                                action = StudioAction::Camera(CameraAction::PanStep(0, 1));
                            }
                            if step_btn(
                                ui,
                                "↓",
                                lang.tr("向下平移 (Shift+↓)", "Pan down (Shift+Down)"),
                            ) {
                                action = StudioAction::Camera(CameraAction::PanStep(0, -1));
                            }
                        });
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(lang.tr("缩放 (+ / -)", "Zoom (+ / -)"))
                                .size(11.5)
                                .color(text_muted()),
                        );
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if step_btn(ui, "−", lang.tr("缩小 (-)", "Zoom out (-)")) {
                                action = StudioAction::Camera(CameraAction::ZoomStep(-1));
                            }
                            if step_btn(ui, "+", lang.tr("放大 (+)", "Zoom in (+)")) {
                                action = StudioAction::Camera(CameraAction::ZoomStep(1));
                            }
                        });
                        ui.separator();
                        ui.label(
                            RichText::new(
                                lang.tr("选择粒子 (N / Shift+N)", "Particle (N / Shift+N)"),
                            )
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
                                action = StudioAction::CycleParticle(-1);
                            }
                            if step_btn(
                                ui,
                                lang.tr("下一个 ›", "Next ›"),
                                lang.tr("选择下一个粒子 (N)", "Next particle (N)"),
                            ) {
                                action = StudioAction::CycleParticle(1);
                            }
                        });
                    });
            });
        },
    );
    let w = pill.response.rect.width();
    ctx.data_mut(|d| d.insert_temp(Id::unique("camera_pill_w"), w));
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
    pub timeline: TimelineInfo,
}

/// Timeline state shown in the bottom capsule.
#[derive(Debug, Clone, Copy, Default)]
pub struct TimelineInfo {
    pub mode: PlaybackMode,
    pub frame_index: usize,
    pub frame_count: usize,
    pub bytes_used: usize,
    pub max_bytes: usize,
}

/// Reserve the same leading column for both lines of the status capsule.
fn status_indicator(ui: &mut Ui, dot: Color32, label: RichText) -> egui::Response {
    let spacing = ui.spacing().item_spacing.x;
    ui.spacing_mut().item_spacing.x = 6.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, dot);
    ui.spacing_mut().item_spacing.x = spacing;
    ui.label(label)
}

/// The status capsule at the bottom of the viewport, with the history timeline above it.
pub fn show_status_bar(
    ctx: &egui::Context,
    state: &StudioState,
    layout: &StudioLayout,
    t: Telemetry,
) -> (StudioAction, Rect) {
    let lang = state.chrome.lang;
    let free = layout.free;
    let wide = free.width() > 760.0;
    let mut action = StudioAction::None;
    let tl = t.timeline;
    let rect = glass::floating(
        ctx,
        Id::unique("status_bar"),
        Align2::CENTER_BOTTOM,
        Pos2::new(free.center().x, free.bottom()),
        GlassKind::Dock,
        None,
        egui::Margin::symmetric(14, 6),
        1.0,
        |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                if tl.frame_count > 0 {
                    timeline_row(ui, state, &tl, wide, &mut action);
                }
                let status_row_id = ui.make_persistent_id("status_bar_row");
                ui.scope_builder(egui::UiBuilder::new().scope_id(status_row_id), |ui| {
                    ui.horizontal(|ui| {
                        ui.set_height(22.0);
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let (dot, label, live_summary, is_alert) = if state.chrome.gpu_fault {
                            let text = lang
                                .tr("GPU 故障 · 按重置恢复", "GPU fault · Reset to recover")
                                .to_string();
                            (rose(), text.clone(), text, true)
                        } else if let Some(rec) = &state.chrome.recording {
                            (
                                rose(),
                                format!("REC {}", rec.frames_written),
                                lang.tr("正在录制", "Recording").to_string(),
                                false,
                            )
                        } else if state.sim.paused {
                            let text = lang.tr("已暂停", "Paused");
                            let summary = if tl.mode == PlaybackMode::Replay {
                                lang.tr("回放已暂停", "Replay paused")
                            } else {
                                text
                            };
                            (amber(), text.to_string(), summary.to_string(), false)
                        } else if tl.mode == PlaybackMode::Replay {
                            let text = lang.tr("回放中", "Replaying").to_string();
                            (accent(), text.clone(), text, false)
                        } else {
                            let text = lang.tr("运行中", "Running").to_string();
                            (emerald(), text.clone(), text, false)
                        };
                        let indicator_resp = status_indicator(
                            ui,
                            dot,
                            RichText::new(label)
                                .size(12.0)
                                .strong()
                                .color(text_primary()),
                        );
                        glass::a11y_live_region(&indicator_resp, is_alert, &live_summary);
                        let mono = |s: String| {
                            RichText::new(s)
                                .size(12.0)
                                .monospace()
                                .color(text_secondary())
                        };
                        ui.label(mono(format!("{:.0} FPS", state.timing.fps_smoothed)));
                        if wide && tl.mode == PlaybackMode::Live {
                            ui.label(mono(format!(
                                "{:.0} {}",
                                state.timing.sims_per_sec,
                                lang.tr("步/秒", "steps/s")
                            )));
                        }
                        crate::ui::math::formula_styled(
                            ui,
                            &format!("N={}", t.count),
                            12.0,
                            text_secondary(),
                        );
                        ui.label(mono(format!("{} {}", lang.tr("步", "step"), t.step)));
                        crate::ui::math::formula_styled(
                            ui,
                            &format!("t={:.3}", t.time),
                            12.0,
                            text_secondary(),
                        );
                        if let Some(temp) = t.temperature {
                            crate::ui::math::formula_styled(
                                ui,
                                &format!("T={temp:.3}"),
                                12.0,
                                text_secondary(),
                            );
                        }
                        if let Some(drift) = t.energy_drift {
                            let col = if drift.abs() < 0.01 {
                                emerald()
                            } else {
                                amber()
                            };
                            crate::ui::math::formula_styled(
                            ui,
                            &format!(r"\frac{{\Delta E}}{{E_0}}={:+.3}\%", drift * 100.0),
                            12.0,
                            col,
                        )
                        .on_hover_text(lang.tr(
                            "微正则 (NVE) 运行自上次重置以来的总能量相对漂移",
                            "Relative drift of the total energy since the last reset (NVE runs)",
                        ));
                        }
                        if wide && tl.bytes_used > 0 {
                            let mb = tl.bytes_used as f64 / (1024.0 * 1024.0);
                            let cap_mb = tl.max_bytes as f64 / (1024.0 * 1024.0);
                            ui.label(
                                RichText::new(format!("{mb:.1}/{cap_mb:.0} MB"))
                                    .size(11.0)
                                    .monospace()
                                    .color(text_muted()),
                            )
                            .on_hover_text(lang.tr(
                                "快照环形缓冲区已用内存 / 上限",
                                "Snapshot ring buffer memory used / cap",
                            ));
                        }
                        let dim = if state.sim.effective_config.simulation.three_dimensions {
                            "3D"
                        } else {
                            "2D"
                        };
                        ui.label(
                            RichText::new(dim)
                                .size(11.5)
                                .strong()
                                .monospace()
                                .color(accent()),
                        );
                    });
                });
            });
        },
    )
    .response
    .rect;
    (action, rect)
}

/// History transport: mode badge, step back / play / step forward, scrubber and "Resume live".
fn timeline_row(
    ui: &mut Ui,
    state: &StudioState,
    tl: &TimelineInfo,
    wide: bool,
    action: &mut StudioAction,
) {
    let lang = state.chrome.lang;
    ui.horizontal(|ui| {
        ui.set_height(24.0);
        ui.spacing_mut().item_spacing.x = 6.0;
        let is_replay = tl.mode == PlaybackMode::Replay;
        let (badge_col, badge_text) = if is_replay {
            (amber(), lang.tr("回放", "Replay"))
        } else {
            (emerald(), lang.tr("实时", "Live"))
        };
        status_indicator(
            ui,
            badge_col,
            RichText::new(badge_text)
                .size(11.0)
                .strong()
                .monospace()
                .color(badge_col),
        );
        glass::hairline_v(ui, 18.0);

        let back_tip = lang.tr("后退一帧 (,)", "Step back (,)");
        if glass::icon_button(ui, 24.0, false, back_tip, |p, r, c| {
            icons::paint(p, Icon::StepBack, r, c)
        })
        .on_hover_text(back_tip)
        .clicked()
        {
            *action = StudioAction::StepBack;
        }

        let paused = state.sim.paused;
        let play_icon = if paused { Icon::Play } else { Icon::Pause };
        let play_tip = if paused {
            lang.tr("播放 (Space)", "Play (Space)")
        } else {
            lang.tr("暂停 (Space)", "Pause (Space)")
        };
        if glass::icon_button(ui, 24.0, !paused, play_tip, |p, r, c| {
            icons::paint(p, play_icon, r, c)
        })
        .on_hover_text(play_tip)
        .clicked()
        {
            *action = StudioAction::TogglePlay;
        }

        let fwd_tip = lang.tr("前进一帧 (.)", "Step forward (.)");
        if glass::icon_button(ui, 24.0, false, fwd_tip, |p, r, c| {
            icons::paint(p, Icon::Step, r, c)
        })
        .on_hover_text(fwd_tip)
        .clicked()
        {
            *action = StudioAction::StepOnce;
        }

        let max_frame = tl.frame_count.max(1);
        let mut frame_1based = (tl.frame_index + 1).clamp(1, max_frame);
        ui.spacing_mut().slider_width = if wide { 220.0 } else { 130.0 };
        let slider_resp = ui
            .add_enabled(
                max_frame > 1,
                Slider::new(&mut frame_1based, 1..=max_frame).show_value(false),
            )
            .on_hover_text(lang.tr(
                "拖动时间轴查看历史帧",
                "Scrub timeline across buffered frames",
            ));
        glass::a11y_name(&slider_resp, lang.tr("时间轴进度", "Timeline frame"));
        if slider_resp.changed() {
            *action = StudioAction::SeekFrame(frame_1based.saturating_sub(1));
        }
        ui.label(
            RichText::new(format!("{frame_1based} / {max_frame}"))
                .size(11.5)
                .monospace()
                .strong()
                .color(text_primary()),
        );

        if is_replay
            && ui
                .add(
                    egui::Button::new(
                        RichText::new(lang.tr("恢复实时", "Resume Live"))
                            .size(11.5)
                            .strong()
                            .color(emerald()),
                    )
                    .corner_radius(12),
                )
                .on_hover_text(lang.tr(
                    "从当前历史帧继续实时 GPU 模拟并截断后续帧",
                    "Continue live GPU simulation from this frame (truncating future frames)",
                ))
                .clicked()
        {
            *action = StudioAction::ReturnToLive;
        }
    });
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use crate::app_state::RecordingState;

    use super::*;

    fn test_state(lang: UiLang) -> StudioState {
        let preset = builtin_presets()
            .iter()
            .find(|p| p.id == "01_ideal_gas")
            .unwrap_or(&builtin_presets()[0]);
        StudioState::from_yaml(preset.yaml, Some(preset.id.into()), None, 1, lang)
            .expect("valid preset state")
    }

    fn pointer_click_input(screen: Rect, pos: Pos2, pressed: bool) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(screen),
            events: vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        }
    }

    fn run_open_popup<F>(
        ctx: &egui::Context,
        screen: Rect,
        trigger_label: &str,
        mut render: F,
    ) -> egui::accesskit::TreeUpdate
    where
        F: FnMut(&egui::Context),
    {
        // Warmup frame so egui Areas settle their layout and emit AccessKit nodes.
        let mut warmup = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| render(ui.ctx()),
        );
        warmup.textures_delta.clear();

        // Frame 2: locate trigger button via AccessKit bounds.
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| render(ui.ctx()),
        );
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("frame 2 accesskit update");
        let (_, trigger_node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(trigger_label))
            .unwrap_or_else(|| {
                let found: Vec<_> = update
                    .nodes
                    .iter()
                    .filter_map(|(_, n)| n.label().map(|l| (n.role(), l)))
                    .collect();
                panic!("missing trigger button {trigger_label:?}; found labeled nodes: {found:?}")
            });
        let b = trigger_node.bounds().expect("trigger bounds");
        let center = Pos2::new(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32);

        // Pointer down + pointer up (triggers click & opens popup).
        for pressed in [true, false] {
            let mut click_out = ctx.run_ui(pointer_click_input(screen, center, pressed), |ui| {
                render(ui.ctx())
            });
            click_out.textures_delta.clear();
        }

        // Run two frames after opening so the popup Area settles its layout and emits AccessKit nodes.
        let mut open_out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| render(ui.ctx()),
        );
        open_out.textures_delta.clear();
        let mut settled_out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| render(ui.ctx()),
        );
        settled_out.textures_delta.clear();
        settled_out
            .platform_output
            .accesskit_update
            .expect("open popup accesskit update")
    }

    fn assert_buttons_present_unique_and_sized(
        update: &egui::accesskit::TreeUpdate,
        expected_labels: &[&str],
        min_w: f64,
        min_h: f64,
        forbidden_bare_labels: &[&str],
    ) {
        let buttons: Vec<&egui::accesskit::Node> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::accesskit::Role::Button)
            .map(|(_, n)| n)
            .collect();

        for node in &buttons {
            if let Some(label) = node.label() {
                assert!(
                    !forbidden_bare_labels.contains(&label),
                    "found forbidden bare/generic AccessKit button label: {label:?}"
                );
            }
        }

        let mut seen = HashSet::new();
        for &expected in expected_labels {
            let matches: Vec<_> = buttons
                .iter()
                .filter(|n| n.label() == Some(expected))
                .collect();
            assert_eq!(
                matches.len(),
                1,
                "expected exactly one AccessKit button labeled {expected:?}, found {}",
                matches.len()
            );
            assert!(seen.insert(expected));
            let bounds = matches[0]
                .bounds()
                .unwrap_or_else(|| panic!("missing bounds for {expected:?}"));
            let w = bounds.x1 - bounds.x0;
            let h = bounds.y1 - bounds.y0;
            assert!(
                w >= min_w && h >= min_h,
                "button {expected:?} too small: {w:.1}x{h:.1} < {min_w}x{min_h}"
            );
        }
    }

    #[test]
    fn layout_menu_step_and_reset_buttons_have_24px_targets_and_unique_accesskit_labels() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
        let forbidden = ["−", "+", "Reset", "重置"];

        for lang in [UiLang::En, UiLang::Zh] {
            // Case 1: Both panels docked on Left (exercises Left/Right width + shared-edge Split).
            {
                let ctx = egui::Context::default();
                ctx.enable_accesskit();
                theme::apply_palette(&ctx, &crate::ui::themes::Palette::default());
                let mut state = test_state(lang);
                state.chrome.panels.get_mut(PanelId::Workbench).side = DockSide::Left;
                state.chrome.panels.get_mut(PanelId::Inspector).side = DockSide::Left;
                assert!(state.chrome.panels.shares_edge());

                let trigger = lang.tr("布局菜单", "Layout menu");
                let update = run_open_popup(&ctx, screen, trigger, |ctx| {
                    egui::Area::new(Id::unique("test_layout_menu_shared"))
                        .fixed_pos(Pos2::new(20.0, 20.0))
                        .show(ctx, |ui| {
                            let mut action = StudioAction::None;
                            layout_menu(ui, &mut state, &mut action);
                        });
                });

                let expected: Vec<&str> = match lang {
                    UiLang::En => vec![
                        "Workbench: Narrower (Alt+Left)",
                        "Workbench: Wider (Alt+Right)",
                        "Reset Workbench width",
                        "Inspector: Narrower (Alt+Left)",
                        "Inspector: Wider (Alt+Right)",
                        "Reset Inspector width",
                        "Decrease workbench share (Alt+,)",
                        "Increase workbench share (Alt+.)",
                        "Reset split ratio to 50%",
                    ],
                    UiLang::Zh => vec![
                        "工作台: 变窄 (Alt+←)",
                        "工作台: 加宽 (Alt+→)",
                        "重置工作台宽度",
                        "检视器: 变窄 (Alt+←)",
                        "检视器: 加宽 (Alt+→)",
                        "重置检视器宽度",
                        "减小工作台占比 (Alt+,)",
                        "增大工作台占比 (Alt+.)",
                        "重置分割比例为 50%",
                    ],
                    UiLang::Uk => unreachable!(),
                };
                assert_buttons_present_unique_and_sized(&update, &expected, 24.0, 24.0, &forbidden);
            }

            // Case 2: Workbench on Top, Inspector Floating (exercises Top/Bottom height + Float W/H).
            {
                let ctx = egui::Context::default();
                ctx.enable_accesskit();
                theme::apply_palette(&ctx, &crate::ui::themes::Palette::default());
                let mut state = test_state(lang);
                state.chrome.panels.get_mut(PanelId::Workbench).side = DockSide::Top;
                state.chrome.panels.get_mut(PanelId::Inspector).side = DockSide::Float;

                let trigger = lang.tr("布局菜单", "Layout menu");
                let update = run_open_popup(&ctx, screen, trigger, |ctx| {
                    egui::Area::new(Id::unique("test_layout_menu_mixed"))
                        .fixed_pos(Pos2::new(20.0, 20.0))
                        .show(ctx, |ui| {
                            let mut action = StudioAction::None;
                            layout_menu(ui, &mut state, &mut action);
                        });
                });

                let expected: Vec<&str> = match lang {
                    UiLang::En => vec![
                        "Workbench: Shorter (Alt+Down)",
                        "Workbench: Taller (Alt+Up)",
                        "Reset Workbench height",
                        "Inspector: Narrower (Alt+Left)",
                        "Inspector: Wider (Alt+Right)",
                        "Inspector: Shorter (Alt+Down)",
                        "Inspector: Taller (Alt+Up)",
                        "Reset Inspector floating size",
                    ],
                    UiLang::Zh => vec![
                        "工作台: 变矮 (Alt+↓)",
                        "工作台: 加高 (Alt+↑)",
                        "重置工作台高度",
                        "检视器: 变窄 (Alt+←)",
                        "检视器: 加宽 (Alt+→)",
                        "检视器: 变矮 (Alt+↓)",
                        "检视器: 加高 (Alt+↑)",
                        "重置检视器浮动尺寸",
                    ],
                    UiLang::Uk => unreachable!(),
                };
                assert_buttons_present_unique_and_sized(&update, &expected, 24.0, 24.0, &forbidden);
            }
        }
    }

    #[test]
    fn camera_pill_navigate_step_buttons_have_24px_targets_and_unique_accesskit_labels() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
        let forbidden = ["←", "→", "↑", "↓", "−", "+"];

        for lang in [UiLang::En, UiLang::Zh] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            theme::apply_palette(&ctx, &crate::ui::themes::Palette::default());
            let mut state = test_state(lang);
            state.sim.effective_config.simulation.three_dimensions = true;
            let layout = DockLayout::compute(screen, &state.chrome.panels, [1.0, 1.0], None);

            let trigger = lang.tr(
                "单步导航：旋转 / 平移 / 缩放 / 切换粒子",
                "Navigate: single-click orbit, pan, zoom & particle selection",
            );
            let update = run_open_popup(&ctx, screen, trigger, |ctx| {
                let _ = show_camera_pill(ctx, &state, &layout, true);
            });

            let expected: Vec<&str> = match lang {
                UiLang::En => vec![
                    "Orbit left (Left)",
                    "Orbit right (Right)",
                    "Orbit up (Up)",
                    "Orbit down (Down)",
                    "Pan left (Shift+Left)",
                    "Pan right (Shift+Right)",
                    "Pan up (Shift+Up)",
                    "Pan down (Shift+Down)",
                    "Zoom out (-)",
                    "Zoom in (+)",
                    "Previous particle (Shift+N)",
                    "Next particle (N)",
                ],
                UiLang::Zh => vec![
                    "向左旋转 (←)",
                    "向右旋转 (→)",
                    "向上旋转 (↑)",
                    "向下旋转 (↓)",
                    "向左平移 (Shift+←)",
                    "向右平移 (Shift+→)",
                    "向上平移 (Shift+↑)",
                    "向下平移 (Shift+↓)",
                    "缩小 (-)",
                    "放大 (+)",
                    "选择上一个粒子 (Shift+N)",
                    "选择下一个粒子 (N)",
                ],
                UiLang::Uk => unreachable!(),
            };
            assert_buttons_present_unique_and_sized(&update, &expected, 34.0, 26.0, &forbidden);
        }
    }

    fn test_layout() -> StudioLayout {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        DockLayout::compute(
            screen,
            &crate::ui::panels::PanelPrefs::default(),
            [0.0, 0.0],
            None,
        )
    }

    #[test]
    fn dock_controls_and_timeline_scrubber_emit_accesskit_names() {
        let preset = &builtin_presets()[0];
        let mut state = StudioState::from_yaml(
            preset.yaml,
            Some(preset.id.to_string()),
            None,
            1,
            UiLang::En,
        )
        .expect("preset");
        state.tool.active_tool = InteractiveTool::Spawn;
        let layout = test_layout();
        let telemetry = Telemetry {
            timeline: TimelineInfo {
                mode: PlaybackMode::Replay,
                frame_index: 2,
                frame_count: 10,
                ..Default::default()
            },
            ..Default::default()
        };

        let ctx = egui::Context::default();
        ctx.enable_accesskit();

        let mut run = || {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let _ = show_top_bar(ui.ctx(), &mut state, &layout);
                let _ = show_tool_rail(ui.ctx(), &mut state, &layout);
                let _ = show_status_bar(ui.ctx(), &state, &layout, telemetry);
            });
            out.textures_delta.clear();
            out
        };
        // Frame 1 sizes floating Areas; frame 2 emits visible AccessKit nodes.
        let _ = run();
        let out = run();
        let update = out
            .platform_output
            .accesskit_update
            .expect("accesskit update");

        // 1. dock_preset_combo has non-empty accessible name via glass::a11y_name
        assert!(
            update.nodes.iter().any(|(_, n)| {
                n.role() == egui::Role::ComboBox
                    && n.label().is_some_and(|l| l.starts_with("Preset:"))
            }),
            "dock_preset_combo should expose a non-empty Preset AccessKit name"
        );

        // 2. spawn_species_combo links to its visible "Species" label via labelled_by
        let has_spawn_species = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::Role::ComboBox)
            .any(|(_, n)| {
                n.labelled_by().iter().any(|id| {
                    update
                        .nodes
                        .iter()
                        .find(|(nid, _)| nid == id)
                        .and_then(|(_, l)| l.value().or_else(|| l.label()))
                        == Some("Species")
                })
            });
        assert!(
            has_spawn_species,
            "spawn_species_combo should be labelled_by Species"
        );

        // 3. timeline_row scrubber Slider preserves Role::Slider, numeric value (1-based frame 3),
        //    and exposes localized accessible name
        let (_, scrubber) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == egui::Role::Slider && n.label() == Some("Timeline frame"))
            .expect("timeline scrubber Slider node");
        assert_eq!(scrubber.numeric_value(), Some(3.0));
    }

    #[test]
    fn status_bar_emits_live_alert_status_and_throttles_recording_ticks() {
        let preset = &builtin_presets()[0];
        let mut state =
            StudioState::from_yaml(preset.yaml, None, None, 1, UiLang::En).expect("preset");
        let layout = test_layout();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();

        let run_status = |state: &StudioState, mode: PlaybackMode| {
            let telemetry = Telemetry {
                timeline: TimelineInfo {
                    mode,
                    frame_count: if mode == PlaybackMode::Replay { 5 } else { 0 },
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let _ = show_status_bar(ui.ctx(), state, &layout, telemetry);
            });
            out.textures_delta.clear();
            out.platform_output
                .accesskit_update
                .expect("accesskit update")
        };

        // Warm up floating Area on frame 1, inspect on frame 2 (Running).
        let _ = run_status(&state, PlaybackMode::Live);
        let running = run_status(&state, PlaybackMode::Live);
        let (status_id, run_node) = running
            .nodes
            .iter()
            .find(|(_, n)| n.role() == egui::accesskit::Role::Status)
            .expect("Running status live region");
        assert_eq!(run_node.live(), Some(egui::accesskit::Live::Polite));
        assert!(run_node.is_live_atomic());
        assert_eq!(run_node.label(), Some("Running"));

        // Paused -> Role::Status, Live::Polite
        state.sim.paused = true;
        let paused = run_status(&state, PlaybackMode::Live);
        let (paused_id, paused_node) = paused
            .nodes
            .iter()
            .find(|(_, n)| n.role() == egui::accesskit::Role::Status)
            .expect("Paused status live region");
        assert_eq!(paused_id, status_id);
        assert_eq!(paused_node.live(), Some(egui::accesskit::Live::Polite));
        assert_eq!(paused_node.label(), Some("Paused"));

        // Seeking or opening a trajectory switches from paused live to paused replay.
        let replay_paused = run_status(&state, PlaybackMode::Replay);
        let (replay_paused_id, replay_paused_node) = replay_paused
            .nodes
            .iter()
            .find(|(_, n)| n.role() == egui::accesskit::Role::Status)
            .expect("Replay paused status live region");
        assert_eq!(replay_paused_id, status_id);
        assert_eq!(replay_paused_node.label(), Some("Replay paused"));

        // Replaying -> Role::Status, Live::Polite
        state.sim.paused = false;
        let replaying = run_status(&state, PlaybackMode::Replay);
        let (replay_id, replay_node) = replaying
            .nodes
            .iter()
            .find(|(_, n)| n.role() == egui::accesskit::Role::Status)
            .expect("Replaying status live region");
        assert_eq!(replay_id, status_id);
        assert_eq!(replay_node.label(), Some("Replaying"));

        // Recording frame 1 -> announces "Recording" once; frame 2 keeps identical label
        state.chrome.recording = Some(RecordingState {
            dir: PathBuf::from("/tmp"),
            every: 1,
            frames_written: 1,
            frame_counter: 1,
            max_frames: 0,
        });
        let rec1 = run_status(&state, PlaybackMode::Live);
        let (rec1_id, rec1_node) = rec1
            .nodes
            .iter()
            .find(|(_, n)| n.role() == egui::accesskit::Role::Status)
            .expect("Recording status live region");
        assert_eq!(rec1_id, status_id);
        assert_eq!(rec1_node.live(), Some(egui::accesskit::Live::Polite));
        assert_eq!(rec1_node.label(), Some("Recording"));

        state.chrome.recording.as_mut().unwrap().frames_written = 2;
        let rec2 = run_status(&state, PlaybackMode::Live);
        let (rec2_id, rec2_node) = rec2
            .nodes
            .iter()
            .find(|(_, n)| n.role() == egui::accesskit::Role::Status)
            .expect("Recording frame 2 status live region");
        assert_eq!(rec2_id, status_id);
        assert_eq!(
            rec2_node.label(),
            Some("Recording"),
            "recording frame ticks must not change the live region summary"
        );

        // GPU fault -> Role::Alert, Live::Assertive on the same stable node ID
        state.chrome.recording = None;
        state.chrome.gpu_fault = true;
        let fault = run_status(&state, PlaybackMode::Live);
        let (fault_id, fault_node) = fault
            .nodes
            .iter()
            .find(|(_, n)| n.role() == egui::accesskit::Role::Alert)
            .expect("GPU fault alert live region");
        assert_eq!(fault_id, status_id);
        assert_eq!(fault_node.live(), Some(egui::accesskit::Live::Assertive));
        assert!(fault_node.is_live_atomic());
        assert_eq!(fault_node.label(), Some("GPU fault · Reset to recover"));
    }
}
