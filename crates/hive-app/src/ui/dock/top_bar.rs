use egui::{Align2, ComboBox, Pos2, RichText, Slider, Ui};
use hive_core::{builtin_presets, MAX_PASSES_PER_FRAME};

use crate::actions::StudioAction;
use crate::app_state::{SingleKeyShortcutMode, StudioState};
use crate::ui::glass;
use crate::ui::i18n::preset_text;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{accent, rose, text_secondary};

use super::layout_menu::layout_menu;
use super::{bar_pill, icon, text_button, StudioLayout, MARGIN};

/// The top bar: playback on the left, the preset and files in the middle, search and
/// language on the right.
pub fn show_top_bar(
    ctx: &egui::Context,
    state: &mut StudioState,
    layout: &StudioLayout,
) -> StudioAction {
    let mut action = StudioAction::None;
    let s = layout.screen;
    let y = s.top() + MARGIN;

    bar_pill(
        ctx,
        "dock_left",
        Align2::LEFT_TOP,
        Pos2::new(s.left() + MARGIN, y),
        |ui| top_bar_left(ui, state, &mut action),
    );
    bar_pill(
        ctx,
        "dock_center",
        Align2::CENTER_TOP,
        Pos2::new(s.center().x, y),
        |ui| top_bar_center(ui, state, &mut action),
    );
    bar_pill(
        ctx,
        "dock_right",
        Align2::RIGHT_TOP,
        Pos2::new(s.right() - MARGIN, y),
        |ui| top_bar_right(ui, state, &mut action),
    );

    action
}

fn top_bar_left(ui: &mut Ui, state: &mut StudioState, action: &mut StudioAction) {
    let lang = state.chrome.lang;
    let shortcut_mode = state.chrome.single_key_shortcuts;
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
        *action = StudioAction::ToggleLeft;
    }
    glass::hairline_v(ui, 30.0);
    let back_tip = if shortcut_mode == SingleKeyShortcutMode::Enabled {
        shortcut_mode.format_tooltip(lang.tr("后退一帧", "Step back"), ",")
    } else {
        lang.tr("后退一帧", "Step back").to_string()
    };
    if icon(ui, Icon::StepBack, false, &back_tip) {
        *action = StudioAction::StepBack;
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
        *action = StudioAction::TogglePlay;
    }
    let step_tip =
        shortcut_mode.format_tooltip(lang.tr("单步推进 / 前进一帧", "Step forward"), ".");
    if icon(ui, Icon::Step, false, &step_tip) {
        *action = StudioAction::StepOnce;
    }
    let reset_tip = shortcut_mode.format_tooltip(lang.tr("重置模拟", "Reset simulation"), "R");
    if icon(ui, Icon::Reset, false, &reset_tip) {
        *action = StudioAction::ResetSim;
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
        *action = StudioAction::ToggleRecording;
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
        .on_hover_text(lang.tr("每帧推进的模拟步数", "Simulation passes per rendered frame"))
        .changed()
    {
        state.sim.overrides.sim.passes_per_frame = Some(passes);
        state.recompute_effective();
        *action = StudioAction::PassesChanged;
    }
}

fn top_bar_center(ui: &mut Ui, state: &StudioState, action: &mut StudioAction) {
    let lang = state.chrome.lang;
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
                    *action = StudioAction::SelectPreset(p);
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
        *action = StudioAction::OpenYaml;
    }
    if text_button(
        ui,
        lang.tr("保存", "Save"),
        lang.tr("保存 YAML 配置 (Ctrl+S)", "Save YAML (Ctrl+S)"),
    ) {
        *action = StudioAction::SaveYaml;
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
                    *action = act;
                    ui.close();
                }
            }
        },
    );
}

fn top_bar_right(ui: &mut Ui, state: &mut StudioState, action: &mut StudioAction) {
    let lang = state.chrome.lang;
    let shortcut_mode = state.chrome.single_key_shortcuts;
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
        *action = StudioAction::OpenPalette;
    }
    if icon(
        ui,
        Icon::Help,
        state.chrome.help_open,
        lang.tr("键盘快捷键 (F1)", "Keyboard shortcuts (F1)"),
    ) {
        *action = StudioAction::ToggleHelp;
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
        *action = StudioAction::ToggleLanguage;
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
        *action = StudioAction::OpenAppearance;
    }
    layout_menu(ui, state, action);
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
        *action = StudioAction::ToggleRight;
    }
}
