use hive_core::builtin_presets;

use crate::actions::StudioAction;
use crate::app_state::{InteractiveTool, SingleKeyShortcutMode, StudioState};
use crate::ui::i18n::{preset_text, tool_label, UiLang};
use crate::ui::presets_tab::preset_search_text;

use super::catalog_view::{
    push_camera_entries, push_color_and_file_entries, push_theme_and_a11y_entries,
    push_view_and_layout_entries,
};
use super::search::{entry, PaletteEntry};

pub(super) struct CatalogCtx {
    pub(super) lang: UiLang,
    pub(super) other: UiLang,
    pub(super) shortcut_mode: SingleKeyShortcutMode,
}

impl CatalogCtx {
    pub(super) fn both(&self, zh: &str, en: &str) -> (String, String) {
        (
            self.lang.tr(zh, en).to_string(),
            self.other.tr(zh, en).to_string(),
        )
    }
}

/// Everything the palette offers, in the order shown for an empty query.
pub fn entries(state: &StudioState) -> Vec<PaletteEntry> {
    let lang = state.chrome.lang;
    let other = if lang == UiLang::En {
        UiLang::Zh
    } else {
        UiLang::En
    };
    let cx = CatalogCtx {
        lang,
        other,
        shortcut_mode: state.chrome.single_key_shortcuts,
    };
    let mut out = Vec::new();
    push_playback_entries(&cx, state, &mut out);
    push_preset_and_tool_entries(&cx, &mut out);
    push_camera_entries(&cx, &mut out);
    push_view_and_layout_entries(&cx, &mut out);
    push_theme_and_a11y_entries(&cx, &mut out);
    push_color_and_file_entries(&cx, &mut out);
    out
}

fn push_playback_entries(cx: &CatalogCtx, state: &StudioState, out: &mut Vec<PaletteEntry>) {
    let group_action = cx.lang.tr("操作", "Action");
    let play = if state.sim.paused {
        cx.both("运行模拟", "Play simulation")
    } else {
        cx.both("暂停模拟", "Pause simulation")
    };
    out.push(entry(
        StudioAction::TogglePlay,
        play.0,
        group_action,
        cx.shortcut_mode.format_hint("Space"),
        play.1,
    ));
    let e = cx.both("单步推进 / 前进一帧", "Step forward");
    out.push(entry(
        StudioAction::StepOnce,
        e.0,
        group_action,
        cx.shortcut_mode.format_hint("."),
        e.1,
    ));
    let e = cx.both("后退一帧", "Step back one frame");
    out.push(entry(
        StudioAction::StepBack,
        e.0,
        group_action,
        // Alt+`,` stays "adjust split" in RequireAlt mode, so step-back has no key there.
        if cx.shortcut_mode == SingleKeyShortcutMode::Enabled {
            ",".to_string()
        } else {
            String::new()
        },
        e.1 + " rewind timeline",
    ));
    let e = cx.both(
        "从当前历史帧恢复实时模拟",
        "Resume live simulation from here",
    );
    out.push(entry(
        StudioAction::ReturnToLive,
        e.0,
        group_action,
        String::new(),
        e.1 + " branch live replay",
    ));
    let e = cx.both("重置模拟", "Reset simulation");
    out.push(entry(
        StudioAction::ResetSim,
        e.0,
        group_action,
        cx.shortcut_mode.format_hint("R"),
        e.1,
    ));
    let e = if state.chrome.recording.is_some() {
        cx.both("停止录制帧序列", "Stop recording frames")
    } else {
        cx.both("录制 PNG 帧序列", "Record PNG frame sequence")
    };
    out.push(entry(
        StudioAction::ToggleRecording,
        e.0,
        group_action,
        "",
        e.1 + " video",
    ));
}

fn push_preset_and_tool_entries(cx: &CatalogCtx, out: &mut Vec<PaletteEntry>) {
    let group_preset = cx.lang.tr("预设", "Preset");
    let group_tool = cx.lang.tr("工具", "Tool");
    for p in builtin_presets() {
        let (title, _) = preset_text(cx.lang, p.id, p.name, p.summary);
        out.push(entry(
            StudioAction::SelectPreset(p),
            title,
            group_preset,
            "",
            preset_search_text(p),
        ));
    }
    for tool in InteractiveTool::ALL {
        out.push(entry(
            StudioAction::SetTool(tool),
            tool_label(cx.lang, tool),
            group_tool,
            cx.shortcut_mode.format_hint(tool.shortcut()),
            format!("{} {}", tool_label(cx.other, tool), tool.label()),
        ));
    }
}
