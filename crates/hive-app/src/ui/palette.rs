//! The command palette (Ctrl/⌘ + K) and the keyboard shortcut sheet (F1 or ?), both glass cards
//! over the viewport. The palette finds presets, tools, colour modes and actions by fuzzy match
//! in either language.

use egui::{Align2, CornerRadius, Id, Key, Modifiers, Pos2, Rect, RichText, Sense, Vec2};
use hive_core::builtin_presets;

use crate::actions::{CameraAction, StudioAction};
use crate::app_state::{InteractiveTool, SingleKeyShortcutMode, StudioState};
use crate::cli::ColorModeChoice;
use crate::ui::glass::{self, GlassKind, SPRING_PANEL, SPRING_SLIDE};
use crate::ui::i18n::{color_mode_label, preset_text, tool_label, UiLang};
use crate::ui::icons::{self, Icon};
use crate::ui::panels::{DockSide, LayoutPreset, PanelId};
use crate::ui::theme::{accent, strong, text_muted, text_primary, text_secondary, wash};
use crate::ui::themes::THEMES;

/// Tracks keyboard focus return target and initial-focus request for a modal overlay.
#[derive(Debug, Clone, Default)]
pub struct ModalFocusState {
    return_focus: Option<Id>,
    focus_pending: bool,
}

impl ModalFocusState {
    /// Save the currently focused non-modal widget and request initial focus on the next frame.
    pub fn on_open(&mut self, ctx: &egui::Context) {
        self.return_focus = ctx.memory(|m| m.focused());
        self.focus_pending = true;
    }

    /// Restore focus to the saved widget, or clear modal focus if none was saved.
    pub fn on_close(&mut self, ctx: &egui::Context) {
        self.focus_pending = false;
        let return_focus = self.return_focus.take();
        ctx.memory_mut(|m| {
            if let Some(prev) = return_focus {
                m.request_focus(prev);
            } else if let Some(focused) = m.focused() {
                m.surrender_focus(focused);
            }
        });
    }

    fn take_pending(&mut self) -> bool {
        std::mem::take(&mut self.focus_pending)
    }
}

/// Lock focus interaction to `layer_id` and keep `Tab` / `Shift+Tab` cycling inside `focus_ring`.
pub fn trap_modal_focus(ctx: &egui::Context, layer_id: egui::LayerId, focus_ring: &[Id]) {
    ctx.memory_mut(|m| {
        m.set_modal_layer(layer_id);
        m.move_focus(egui::FocusDirection::None);
    });
    let (shift_tab, tab) = ctx.input_mut(|i| {
        (
            i.consume_key(Modifiers::SHIFT, Key::Tab),
            i.consume_key(Modifiers::NONE, Key::Tab),
        )
    });
    if focus_ring.is_empty() {
        return;
    }
    let focused = ctx.memory(|m| m.focused());
    let pos = focused.and_then(|f| focus_ring.iter().position(|&id| id == f));
    let next = if shift_tab {
        Some(match pos {
            Some(i) => focus_ring[(i + focus_ring.len() - 1) % focus_ring.len()],
            None => *focus_ring.last().unwrap(),
        })
    } else if tab {
        Some(match pos {
            Some(i) => focus_ring[(i + 1) % focus_ring.len()],
            None => focus_ring[0],
        })
    } else if pos.is_none() {
        Some(focus_ring[0])
    } else {
        None
    };
    if let Some(target) = next {
        ctx.memory_mut(|m| m.request_focus(target));
    }
}

/// The palette's own state.
#[derive(Debug, Clone, Default)]
pub struct PaletteState {
    pub open: bool,
    pub query: String,
    pub cursor: usize,
    focus: ModalFocusState,
}

impl PaletteState {
    pub fn open(&mut self, ctx: &egui::Context) {
        self.open = true;
        self.query.clear();
        self.cursor = 0;
        self.focus.on_open(ctx);
    }

    pub fn close(&mut self, ctx: &egui::Context) {
        self.open = false;
        self.focus.on_close(ctx);
    }
}

/// One thing the palette can do.
#[derive(Clone)]
pub struct PaletteEntry {
    pub action: StudioAction,
    pub title: String,
    pub group: &'static str,
    pub keys: String,
    /// Extra words matched but not shown (the other language's title, ids).
    pub aliases: String,
}

fn entry(
    action: StudioAction,
    title: impl Into<String>,
    group: &'static str,
    keys: impl Into<String>,
    aliases: impl Into<String>,
) -> PaletteEntry {
    PaletteEntry {
        action,
        title: title.into(),
        group,
        keys: keys.into(),
        aliases: aliases.into(),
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
    let shortcut_mode = state.chrome.single_key_shortcuts;
    let both = |zh: &str, en: &str| (lang.tr(zh, en).to_string(), other.tr(zh, en).to_string());
    let group_action = lang.tr("操作", "Action");
    let group_preset = lang.tr("预设", "Preset");
    let group_tool = lang.tr("工具", "Tool");
    let group_view = lang.tr("视图", "View");
    let group_color = lang.tr("着色", "Coloring");
    let group_file = lang.tr("文件", "File");
    let group_layout = lang.tr("布局", "Layout");
    let group_theme = lang.tr("主题", "Theme");
    let mut out = Vec::new();

    let play = if state.sim.paused {
        both("运行模拟", "Play simulation")
    } else {
        both("暂停模拟", "Pause simulation")
    };
    out.push(entry(
        StudioAction::TogglePlay,
        play.0,
        group_action,
        shortcut_mode.format_hint("Space"),
        play.1,
    ));
    let e = both("单步推进 / 前进一帧", "Step forward");
    out.push(entry(
        StudioAction::StepOnce,
        e.0,
        group_action,
        shortcut_mode.format_hint("."),
        e.1,
    ));
    let e = both("后退一帧", "Step back one frame");
    out.push(entry(
        StudioAction::StepBack,
        e.0,
        group_action,
        // Alt+`,` stays "adjust split" in RequireAlt mode, so step-back has no key there.
        if shortcut_mode == SingleKeyShortcutMode::Enabled {
            ",".to_string()
        } else {
            String::new()
        },
        e.1 + " rewind timeline",
    ));
    let e = both(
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
    let e = both("重置模拟", "Reset simulation");
    out.push(entry(
        StudioAction::ResetSim,
        e.0,
        group_action,
        shortcut_mode.format_hint("R"),
        e.1,
    ));
    let e = if state.chrome.recording.is_some() {
        both("停止录制帧序列", "Stop recording frames")
    } else {
        both("录制 PNG 帧序列", "Record PNG frame sequence")
    };
    out.push(entry(
        StudioAction::ToggleRecording,
        e.0,
        group_action,
        "",
        e.1 + " video",
    ));

    for p in builtin_presets() {
        let (title, _) = preset_text(lang, p.id, p.name, p.summary);
        out.push(entry(
            StudioAction::SelectPreset(p),
            title,
            group_preset,
            "",
            super::presets_tab::preset_search_text(p),
        ));
    }

    for tool in InteractiveTool::ALL {
        out.push(entry(
            StudioAction::SetTool(tool),
            tool_label(lang, tool),
            group_tool,
            shortcut_mode.format_hint(tool.shortcut()),
            format!("{} {}", tool_label(other, tool), tool.label()),
        ));
    }

    for (cam, zh, en, keys) in [
        (
            CameraAction::Fit,
            "相机自适应取景",
            "Camera: fit",
            shortcut_mode.format_hint("F"),
        ),
        (
            CameraAction::ToggleOrthographic,
            "相机：切换正交投影",
            "Camera: toggle orthographic",
            shortcut_mode.format_hint("O"),
        ),
        (
            CameraAction::Iso,
            "相机：等轴视角",
            "Camera: isometric",
            String::new(),
        ),
        (
            CameraAction::Xy,
            "相机：XY 俯视",
            "Camera: XY top",
            String::new(),
        ),
        (
            CameraAction::Xz,
            "相机：XZ 正视",
            "Camera: XZ front",
            String::new(),
        ),
        (
            CameraAction::Yz,
            "相机：YZ 侧视",
            "Camera: YZ side",
            String::new(),
        ),
        (
            CameraAction::OrbitStep(-1, 0),
            "相机：向左旋转",
            "Camera: orbit left",
            "←".to_string(),
        ),
        (
            CameraAction::OrbitStep(1, 0),
            "相机：向右旋转",
            "Camera: orbit right",
            "→".to_string(),
        ),
        (
            CameraAction::OrbitStep(0, 1),
            "相机：向上旋转",
            "Camera: orbit up",
            "↑".to_string(),
        ),
        (
            CameraAction::OrbitStep(0, -1),
            "相机：向下旋转",
            "Camera: orbit down",
            "↓".to_string(),
        ),
        (
            CameraAction::PanStep(-1, 0),
            "相机：向左平移",
            "Camera: pan left",
            "⇧ ←".to_string(),
        ),
        (
            CameraAction::PanStep(1, 0),
            "相机：向右平移",
            "Camera: pan right",
            "⇧ →".to_string(),
        ),
        (
            CameraAction::PanStep(0, 1),
            "相机：向上平移",
            "Camera: pan up",
            "⇧ ↑".to_string(),
        ),
        (
            CameraAction::PanStep(0, -1),
            "相机：向下平移",
            "Camera: pan down",
            "⇧ ↓".to_string(),
        ),
        (
            CameraAction::ZoomStep(1),
            "相机：放大",
            "Camera: zoom in",
            shortcut_mode.format_hint("+"),
        ),
        (
            CameraAction::ZoomStep(-1),
            "相机：缩小",
            "Camera: zoom out",
            shortcut_mode.format_hint("-"),
        ),
    ] {
        let e = both(zh, en);
        out.push(entry(StudioAction::Camera(cam), e.0, group_view, keys, e.1));
    }
    let e = both("选择下一个粒子", "Select next particle");
    out.push(entry(
        StudioAction::CycleParticle(1),
        e.0,
        group_view,
        shortcut_mode.format_hint("N"),
        e.1 + " inspect cycle",
    ));
    let e = both("选择上一个粒子", "Select previous particle");
    out.push(entry(
        StudioAction::CycleParticle(-1),
        e.0,
        group_view,
        shortcut_mode.format_hint("⇧ N"),
        e.1 + " inspect cycle",
    ));
    let e = both("切换自动旋转", "Toggle auto-rotate");
    out.push(entry(
        StudioAction::ToggleAutoRotate,
        e.0,
        group_view,
        shortcut_mode.format_hint("A"),
        e.1 + " turntable",
    ));
    let e = both("相机跟随选中粒子", "Follow selected particle");
    out.push(entry(
        StudioAction::ToggleFollow,
        e.0,
        group_view,
        shortcut_mode.format_hint("G"),
        e.1 + " track",
    ));
    let e = both("显示/隐藏工作台面板", "Toggle workbench panel");
    out.push(entry(
        StudioAction::ToggleLeft,
        e.0,
        group_view,
        shortcut_mode.format_hint("["),
        e.1 + " sidebar left panel 左侧",
    ));
    let e = both("显示/隐藏检视器面板", "Toggle inspector panel");
    out.push(entry(
        StudioAction::ToggleRight,
        e.0,
        group_view,
        shortcut_mode.format_hint("]"),
        e.1 + " sidebar right panel 右侧",
    ));
    for preset in LayoutPreset::ALL {
        out.push(entry(
            StudioAction::ApplyLayout(preset),
            format!("{}: {}", lang.tr("布局", "Layout"), preset.label(lang)),
            group_layout,
            "",
            format!("{} dock panels 停靠 面板", preset.label(other)),
        ));
    }
    for id in PanelId::ALL {
        for side in [
            DockSide::Left,
            DockSide::Right,
            DockSide::Top,
            DockSide::Bottom,
            DockSide::Float,
        ] {
            out.push(entry(
                StudioAction::DockPanel(id, side),
                format!("{}: {}", id.label(lang), side.label(lang)),
                group_layout,
                "",
                format!("{} {} dock 停靠", id.label(other), side.label(other)),
            ));
        }
        for (act, zh, en, keys) in [
            (
                StudioAction::ResizePanel(id, 1, 0),
                "加宽",
                "widen",
                "Alt →",
            ),
            (
                StudioAction::ResizePanel(id, -1, 0),
                "变窄",
                "narrow",
                "Alt ←",
            ),
            (
                StudioAction::ResizePanel(id, 0, 1),
                "加高",
                "taller",
                "Alt ↑",
            ),
            (
                StudioAction::ResizePanel(id, 0, -1),
                "变矮",
                "shorter",
                "Alt ↓",
            ),
            (
                StudioAction::ResetPanelSize(id),
                "重置尺寸",
                "reset size",
                "",
            ),
        ] {
            let title = format!("{}: {}", id.label(lang), lang.tr(zh, en));
            let alias = format!(
                "{} {} resize panel 调整 尺寸",
                id.label(other),
                other.tr(zh, en)
            );
            out.push(entry(act, title, group_layout, keys, alias));
        }
    }
    for (act, zh, en, keys) in [
        (
            StudioAction::AdjustSplit(-1),
            "分割比例：减小工作台占比",
            "Split: decrease workbench share",
            "Alt ,",
        ),
        (
            StudioAction::AdjustSplit(1),
            "分割比例：增大工作台占比",
            "Split: increase workbench share",
            "Alt .",
        ),
        (
            StudioAction::ResetSplit,
            "分割比例：重置 (50/50)",
            "Split: reset (50/50)",
            "",
        ),
    ] {
        let e = both(zh, en);
        out.push(entry(
            act,
            e.0,
            group_layout,
            keys,
            e.1 + " divider resize 分隔",
        ));
    }
    let e = both("外观：主题与背景", "Appearance: themes & backdrop");
    out.push(entry(
        StudioAction::OpenAppearance,
        e.0,
        group_theme,
        "",
        e.1 + " theme background colour color 颜色 背景",
    ));
    let e = both("切换浅色/深色面板", "Toggle light / dark panels");
    out.push(entry(
        StudioAction::ToggleTone,
        e.0,
        group_theme,
        shortcut_mode.format_hint("T"),
        e.1 + " dark mode light mode 夜间 日间",
    ));
    for t in THEMES {
        out.push(entry(
            StudioAction::SetTheme(t),
            format!(
                "{}: {}",
                lang.tr("主题", "Theme"),
                lang.tr(t.name_zh, t.name_en)
            ),
            group_theme,
            "",
            format!(
                "{} {} {} {}",
                other.tr(t.name_zh, t.name_en),
                t.id,
                lang.tr(t.desc_zh, t.desc_en),
                t.group.label(other)
            ),
        ));
    }
    let e = both(
        "降低透明度（无障碍）",
        "Reduce transparency (accessibility)",
    );
    out.push(entry(
        StudioAction::ToggleTransparency,
        e.0,
        group_view,
        "",
        e.1 + " glass opaque",
    ));
    let e = both("切换界面语言", "Switch language");
    out.push(entry(
        StudioAction::ToggleLanguage,
        e.0,
        group_view,
        "",
        e.1 + " 中文 English Українська",
    ));
    let e = both("键盘快捷键", "Keyboard shortcuts");
    out.push(entry(
        StudioAction::ToggleHelp,
        e.0,
        group_view,
        "F1",
        e.1 + " help",
    ));
    let e = both("切换单键快捷键模式", "Cycle single-key shortcut mode");
    out.push(entry(
        StudioAction::CycleSingleKeyShortcutMode,
        e.0,
        group_view,
        "",
        e.1 + " accessibility keyboard shortcuts wcag alt disable 无障碍 单键 快捷键",
    ));
    for mode in SingleKeyShortcutMode::ALL {
        let zh = format!("单键快捷键：{}", mode.label(UiLang::Zh));
        let en = format!("Single-key shortcuts: {}", mode.label(UiLang::En));
        let title = format!(
            "{}: {}",
            lang.tr("单键快捷键", "Single-key shortcuts"),
            mode.label(lang)
        );
        let alt_title = if lang == UiLang::Zh { &en } else { &zh };
        out.push(entry(
            StudioAction::SetSingleKeyShortcutMode(mode),
            title,
            group_view,
            "",
            format!("{alt_title} accessibility keyboard shortcuts wcag alt 无障碍 快捷键"),
        ));
    }

    for mode in ColorModeChoice::ALL {
        out.push(entry(
            StudioAction::SetColorMode(mode),
            format!(
                "{}: {}",
                lang.tr("着色", "Color by"),
                color_mode_label(lang, mode)
            ),
            group_color,
            "",
            format!("{} {}", color_mode_label(other, mode), mode.label()),
        ));
    }

    for (action, zh, en, keys) in [
        (
            StudioAction::OpenYaml,
            "打开 YAML 配置 / 轨迹",
            "Open YAML configuration or trajectory",
            "Ctrl O",
        ),
        (
            StudioAction::OpenTrajectory,
            "打开 Extended XYZ 轨迹",
            "Open Extended XYZ trajectory",
            "",
        ),
        (
            StudioAction::SaveYaml,
            "保存 YAML 配置",
            "Save YAML configuration",
            "Ctrl S",
        ),
        (StudioAction::SavePng, "保存场景 PNG", "Save scene PNG", ""),
        (
            StudioAction::SaveStudioScreenshot,
            "保存工作室截图",
            "Save studio screenshot",
            "Ctrl Shift S",
        ),
        (
            StudioAction::ExportXyz,
            "导出当前帧 Extended XYZ",
            "Export Extended XYZ (current frame)",
            "",
        ),
        (
            StudioAction::ExportTrajectoryXyz,
            "导出完整轨迹 Extended XYZ",
            "Export Trajectory Extended XYZ",
            "",
        ),
        (
            StudioAction::ExportCsv,
            "导出热力学 CSV",
            "Export thermodynamics CSV",
            "",
        ),
        (
            StudioAction::ExportJson,
            "导出汇总 JSON",
            "Export summary JSON",
            "",
        ),
        (
            StudioAction::ExportBundle,
            "导出完整分析包（目录）",
            "Export analytics bundle (folder)",
            "",
        ),
    ] {
        let e = both(zh, en);
        out.push(entry(action, e.0, group_file, keys, e.1));
    }
    out
}

/// Case-insensitive subsequence match with bonuses for consecutive letters and word starts.
/// `None` when not every query character appears in order.
pub fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    let q: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if q.is_empty() {
        return Some(0);
    }
    let t: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let mut score = 0;
    let mut qi = 0;
    let mut prev_match: Option<usize> = None;
    for (ti, &ch) in t.iter().enumerate() {
        if qi < q.len() && ch == q[qi] {
            score += 10;
            if prev_match == Some(ti.wrapping_sub(1)) {
                score += 15;
            }
            let at_word_start = ti == 0 || !t[ti - 1].is_alphanumeric();
            if at_word_start {
                score += 20;
            }
            prev_match = Some(ti);
            qi += 1;
        }
    }
    if qi == q.len() {
        // Shorter texts with the same matches rank higher.
        Some(score - (t.len() as i32 / 8))
    } else {
        None
    }
}

/// Entries matching `query`, best first (title matches count double).
pub fn search(all: &[PaletteEntry], query: &str) -> Vec<PaletteEntry> {
    if query.trim().is_empty() {
        return all.to_vec();
    }
    let mut scored: Vec<(i32, usize)> = all
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let title = fuzzy_score(query, &e.title).map(|s| s * 2);
            let alias = fuzzy_score(query, &format!("{} {}", e.group, e.aliases));
            title.max(alias).map(|s| (s, i))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, i)| all[i].clone()).collect()
}

const ROW: f32 = 34.0;
const MAX_ROWS: usize = 9;

/// Shows the palette when open; returns the action chosen this frame.
pub fn show_palette(
    ctx: &egui::Context,
    screen: Rect,
    palette: &mut PaletteState,
    state: &StudioState,
) -> StudioAction {
    let id = Id::unique("command_palette");
    let shown = glass::spring(
        ctx,
        id.with("shown"),
        if palette.open { 1.0 } else { 0.0 },
        SPRING_PANEL,
    );
    if !palette.open && shown < 0.01 {
        return StudioAction::None;
    }
    let lang = state.chrome.lang;
    let all = entries(state);
    let found = search(&all, &palette.query);
    if palette.open {
        // Prevent egui's built-in focus navigation from shifting focus before `trap_modal_focus`.
        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        let (down, up, enter, escape) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        if escape {
            palette.close(ctx);
            return StudioAction::None;
        }
        if down {
            palette.cursor = (palette.cursor + 1).min(found.len().saturating_sub(1));
        }
        if up {
            palette.cursor = palette.cursor.saturating_sub(1);
        }
        if enter {
            if let Some(e) = found.get(palette.cursor) {
                palette.close(ctx);
                return e.action;
            }
        }
    }
    palette.cursor = palette.cursor.min(found.len().saturating_sub(1));

    let rows = found.len().clamp(1, MAX_ROWS);
    let width = 580.0_f32.min(screen.width() - 40.0);
    let height = 62.0 + rows as f32 * ROW + 12.0;
    let top = screen.top() + screen.height() * 0.14 + (1.0 - shown) * 16.0;
    let rect = Rect::from_min_size(
        Pos2::new(screen.center().x - width * 0.5, top),
        Vec2::new(width, height),
    );
    let mut chosen = StudioAction::None;
    let mut close = false;
    let mut focus_ring = Vec::with_capacity(1 + rows);

    let card_resp = glass::card(
        ctx,
        id,
        egui::Order::Foreground,
        rect,
        22.0,
        GlassKind::Panel,
        shown,
        egui::Margin::symmetric(14, 12),
        |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                icons::paint(ui.painter(), Icon::Search, r.shrink(2.0), text_secondary());
                let edit = egui::TextEdit::singleline(&mut palette.query)
                    .hint_text(lang.tr(
                        "搜索预设、工具、着色与操作…",
                        "Search presets, tools, coloring and actions…",
                    ))
                    .frame(egui::Frame::NONE)
                    .font(egui::FontId::proportional(16.0))
                    .desired_width(ui.available_width() - 70.0);
                let resp = ui.add(edit);
                focus_ring.push(resp.id);
                if palette.focus.take_pending() {
                    resp.request_focus();
                }
                if resp.changed() {
                    palette.cursor = 0;
                }
                ui.label(
                    RichText::new("Esc")
                        .size(11.0)
                        .monospace()
                        .color(text_muted()),
                );
            });
            ui.add_space(6.0);
            let (list_rect, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), rows as f32 * ROW),
                Sense::hover(),
            );
            let first = palette.cursor.saturating_sub(MAX_ROWS - 1);
            if found.is_empty() {
                ui.painter().text(
                    list_rect.left_top() + Vec2::new(8.0, ROW * 0.5),
                    Align2::LEFT_CENTER,
                    lang.tr("没有匹配项", "No matches"),
                    egui::FontId::proportional(13.0),
                    text_muted(),
                );
            }
            let cursor_y = list_rect.top() + (palette.cursor - first) as f32 * ROW;
            let y = glass::spring(ctx, id.with("cursor"), cursor_y, SPRING_SLIDE);
            if !found.is_empty() {
                let lens = Rect::from_min_size(
                    Pos2::new(list_rect.left(), y),
                    Vec2::new(list_rect.width(), ROW),
                )
                .shrink2(Vec2::new(0.0, 2.0));
                glass::push(ctx, lens, 12.0, GlassKind::Highlight, shown);
            }
            for (row, e) in found.iter().enumerate().skip(first).take(MAX_ROWS) {
                let r = Rect::from_min_size(
                    Pos2::new(
                        list_rect.left(),
                        list_rect.top() + (row - first) as f32 * ROW,
                    ),
                    Vec2::new(list_rect.width(), ROW),
                );
                let resp = ui.interact(r, id.with(("row", row)), Sense::click());
                focus_ring.push(resp.id);
                if resp.gained_focus() {
                    palette.cursor = row;
                }
                if resp.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                    palette.cursor = row;
                }
                if resp.clicked() {
                    chosen = e.action;
                    close = true;
                }
                let p = ui.painter();
                let active = row == palette.cursor;
                let row_label = if e.keys.is_empty() {
                    format!("{} — {}", e.title, e.group)
                } else {
                    format!("{} ({}) — {}", e.title, e.keys, e.group)
                };
                glass::a11y_selected(&resp, egui::Role::ListBoxOption, active, row_label);
                p.text(
                    r.left_center() + Vec2::new(12.0, 0.0),
                    Align2::LEFT_CENTER,
                    &e.title,
                    egui::FontId::proportional(14.0),
                    if active { strong() } else { text_primary() },
                );
                let mut right = r.right() - 12.0;
                if !e.keys.is_empty() {
                    let g = p.layout_no_wrap(
                        e.keys.to_string(),
                        egui::FontId::monospace(11.0),
                        text_secondary(),
                    );
                    let kr = Rect::from_min_size(
                        Pos2::new(right - g.size().x - 12.0, r.center().y - 10.0),
                        Vec2::new(g.size().x + 12.0, 20.0),
                    );
                    p.rect_filled(kr, CornerRadius::same(6), wash(16));
                    p.galley(
                        kr.min + Vec2::new(6.0, (20.0 - g.size().y) * 0.5),
                        g,
                        text_secondary(),
                    );
                    right = kr.left() - 10.0;
                }
                p.text(
                    Pos2::new(right, r.center().y),
                    Align2::RIGHT_CENTER,
                    e.group,
                    egui::FontId::proportional(11.5),
                    if active { accent() } else { text_muted() },
                );
                glass::paint_focus_ring_rect(p, &resp, r.shrink2(Vec2::new(1.0, 2.0)), 12.0);
            }
        },
    );

    // A click outside the card closes it.
    if palette.open
        && ctx.input(|i| {
            i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p))
        })
    {
        close = true;
    }
    if close {
        palette.close(ctx);
    } else if palette.open {
        trap_modal_focus(ctx, card_resp.response.layer_id, &focus_ring);
    }
    chosen
}

/// Builds the rows for the keyboard shortcut sheet according to the active single-key mode.
pub fn help_rows(
    mode: SingleKeyShortcutMode,
    lang: UiLang,
) -> Vec<(String, &'static str, &'static str)> {
    let help_key = match mode {
        SingleKeyShortcutMode::Enabled => "F1  ?".to_string(),
        SingleKeyShortcutMode::RequireAlt => "F1  Alt+?".to_string(),
        SingleKeyShortcutMode::Disabled => "F1".to_string(),
    };
    let alt = if cfg!(target_os = "macos") {
        "Option"
    } else {
        "Alt"
    };
    let left_drag = lang.tr("左键拖动", "Left drag");
    let candidates: Vec<(String, &'static str, &'static str)> = vec![
        (mode.format_hint("Space"), "运行 / 暂停", "Play / pause"),
        (
            mode.format_hint("."),
            "单步推进 / 前进一帧",
            "Step forward / one pass",
        ),
        (
            if mode == SingleKeyShortcutMode::Enabled {
                ",".to_string()
            } else {
                String::new()
            },
            "后退一帧（历史回放）",
            "Step back one frame",
        ),
        (mode.format_hint("R"), "重置模拟", "Reset simulation"),
        (
            mode.format_pair_hint("1", "8", " – "),
            "切换交互工具",
            "Switch tool",
        ),
        (
            "Esc".to_string(),
            "取消选中 / 关闭面板",
            "Clear selection / close",
        ),
        ("Ctrl/⌘ K".to_string(), "命令面板", "Command palette"),
        (help_key, "快捷键一览", "This sheet"),
        (mode.format_hint("F"), "相机自适应取景", "Fit camera"),
        (
            "← → ↑ ↓".to_string(),
            "旋转相机（2D 下平移）",
            "Orbit camera (pan in 2D)",
        ),
        ("⇧ ← → ↑ ↓".to_string(), "平移相机", "Pan camera"),
        (
            mode.format_pair_hint("+", "-", "   "),
            "缩放相机",
            "Zoom camera",
        ),
        (
            mode.format_pair_hint("N", "⇧ N", "  /  "),
            "切换下一个 / 上一个粒子",
            "Next / previous particle",
        ),
        (mode.format_hint("A"), "自动旋转", "Auto-rotate"),
        (
            mode.format_hint("G"),
            "跟随选中粒子",
            "Follow selected particle",
        ),
        (
            mode.format_pair_hint("[", "]", "   "),
            "工作台 / 检视器面板",
            "Workbench / inspector panel",
        ),
        (
            "Alt ← → ↑ ↓".to_string(),
            "调整活动面板尺寸",
            "Resize active panel",
        ),
        (
            "Alt ,  /  .".to_string(),
            "调整共享边缘分割比例",
            "Adjust shared split ratio",
        ),
        (
            mode.format_hint("T"),
            "浅色 / 深色面板",
            "Light / dark panels",
        ),
        (
            "Ctrl/⌘ O".to_string(),
            "打开 YAML / XYZ 轨迹",
            "Open YAML / XYZ trajectory",
        ),
        ("Ctrl/⌘ S".to_string(), "保存 YAML", "Save YAML"),
        (
            "Ctrl/⌘ ⇧ S".to_string(),
            "保存工作室截图",
            "Save studio screenshot",
        ),
        (
            left_drag.to_string(),
            "用「视角」在三维环绕、二维平移，用「点选」平移，或施加画刷",
            "Orbit in 3D or pan in 2D with Orbit, pan with Inspect, or apply a brush",
        ),
        (
            lang.tr("右键拖动", "Right drag").to_string(),
            "平移，使用三维画刷时环绕",
            "Pan, or orbit with a 3D brush",
        ),
        (
            lang.tr("中键拖动", "Middle drag").to_string(),
            "平移相机",
            "Pan camera",
        ),
        (format!("Shift + {left_drag}"), "平移相机", "Pan camera"),
        (
            format!("{alt} + {left_drag}"),
            "上下拖动可拉近或拉远",
            "Drag up or down to zoom",
        ),
        (
            format!("Shift + {alt} + {left_drag}"),
            "左右拖动可在屏幕平面内旋转",
            "Drag left or right to rotate in the screen plane",
        ),
        (
            lang.tr("鼠标滚轮", "Mouse wheel").to_string(),
            "缩放（画刷：半径）",
            "Zoom (brush: radius)",
        ),
        (
            lang.tr("触控板双指手势", "Two-finger trackpad gestures")
                .to_string(),
            "滑动可平移，捏合可缩放，扭转可在屏幕平面内旋转",
            "Slide to pan, pinch to zoom, twist to rotate in the screen plane",
        ),
        (
            "Drop .yml/.xyz".to_string(),
            "拖入加载配置或轨迹",
            "Load dropped YAML or XYZ",
        ),
        (
            "Grip".to_string(),
            "拖动面板把手：停靠任意边缘 / 浮动",
            "Drag a panel's grip: dock to any edge or float",
        ),
        (
            "Flick".to_string(),
            "把面板甩向边缘：收起",
            "Flick a panel to an edge: put it away",
        ),
    ];
    candidates
        .into_iter()
        .filter(|(keys, _, _)| !keys.is_empty())
        .collect()
}

/// The keyboard shortcut sheet.
pub fn show_help(
    ctx: &egui::Context,
    screen: Rect,
    open: &mut bool,
    mode: &mut SingleKeyShortcutMode,
    focus: &mut ModalFocusState,
    lang: UiLang,
) {
    let id = Id::unique("shortcut_sheet");
    let shown = glass::spring(
        ctx,
        id.with("shown"),
        if *open { 1.0 } else { 0.0 },
        SPRING_PANEL,
    );
    if !*open && shown < 0.01 {
        return;
    }
    if *open {
        // Prevent egui's built-in focus navigation from shifting focus before `trap_modal_focus`.
        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    }
    let rows = help_rows(*mode, lang);
    let disabled_note_h = if *mode == SingleKeyShortcutMode::Disabled {
        24.0
    } else {
        0.0
    };
    let width = 540.0_f32.min(screen.width() - 40.0);
    let height = (104.0 + disabled_note_h + rows.len() as f32 * 24.0).min(screen.height() - 40.0);
    let rect = Rect::from_center_size(
        screen.center() + Vec2::new(0.0, (1.0 - shown) * 16.0),
        Vec2::new(width, height),
    );
    let mut close = false;
    let mut focus_ring: Vec<Id> = Vec::with_capacity(1 + SingleKeyShortcutMode::ALL.len());
    let card_resp = glass::card(
        ctx,
        id,
        egui::Order::Foreground,
        rect,
        24.0,
        GlassKind::Panel,
        shown,
        egui::Margin::symmetric(20, 16),
        |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(lang.tr("快捷键与手势", "Shortcuts and gestures"))
                        .size(17.0)
                        .strong()
                        .color(strong()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close_label = lang.tr("关闭快捷键一览", "Close keyboard shortcuts");
                    let close_resp =
                        glass::icon_button_labeled(ui, 26.0, false, close_label, |p, r, c| {
                            icons::paint(p, Icon::Close, r, c)
                        });
                    focus_ring.push(close_resp.id);
                    if *open && focus.take_pending() {
                        close_resp.request_focus();
                    }
                    if close_resp.clicked() {
                        close = true;
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(lang.tr("单键快捷键", "Single-key shortcuts"))
                        .size(12.0)
                        .color(text_secondary()),
                );
                for candidate in SingleKeyShortcutMode::ALL {
                    let resp = ui.selectable_value(mode, candidate, candidate.label(lang));
                    focus_ring.push(resp.id);
                }
            });
            if *mode == SingleKeyShortcutMode::Disabled {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(lang.tr(
                        "已禁用单键快捷键；Ctrl/⌘+K、F1、Esc 与工具栏仍可正常使用。",
                        "Single-key shortcuts are disabled; Ctrl/⌘+K, F1, Esc and toolbar controls remain active.",
                    ))
                    .size(11.5)
                    .color(text_muted()),
                );
            }
            ui.add_space(8.0);
            egui::ScrollArea::vertical()
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (keys, zh, en) in &rows {
                        ui.label(RichText::new(keys).monospace().size(12.0).color(accent()));
                        ui.label(
                            RichText::new(lang.tr(zh, en))
                                .size(13.0)
                                .color(text_primary()),
                        );
                        ui.end_row();
                    }
                });
        },
    );
    if *open
        && ctx.input(|i| {
            i.key_pressed(Key::Escape)
                || (i.pointer.any_click()
                    && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p)))
        })
    {
        close = true;
    }
    if close {
        *open = false;
        focus.on_close(ctx);
    } else if *open && !focus_ring.is_empty() {
        trap_modal_focus(ctx, card_resp.response.layer_id, &focus_ring);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_prefers_word_starts_and_rejects_missing_letters() {
        assert!(fuzzy_score("oled", "18 · OLED Host–Guest Dispersion (3D)").is_some());
        assert!(fuzzy_score("xyz", "Export Extended XYZ").is_some());
        assert!(fuzzy_score("zzq", "Reset simulation").is_none());
        let word = fuzzy_score("ion", "Ion Traps").unwrap();
        let scattered = fuzzy_score("ion", "simulation options").unwrap();
        assert!(word > scattered);
        assert_eq!(fuzzy_score("   ", "anything"), Some(0));
    }

    #[test]
    fn search_finds_presets_in_either_language_and_keeps_everything_for_empty_query() {
        let preset = hive_core::find_preset("20_oled_emitter_aggregation").unwrap();
        let state =
            StudioState::from_yaml(preset.yaml, Some(preset.id.into()), None, 1, UiLang::En)
                .unwrap();
        let all = entries(&state);
        assert_eq!(search(&all, "").len(), all.len());
        let emitter = search(&all, "emitter aggregation");
        assert!(
            matches!(emitter.first().map(|e| e.action), Some(StudioAction::SelectPreset(p)) if p.id == preset.id)
        );
        // Chinese title of the same preset, typed while the UI is in English.
        let zh = search(&all, "发光体聚集");
        assert!(zh
            .iter()
            .any(|e| matches!(e.action, StudioAction::SelectPreset(p) if p.id == preset.id)));
        assert!(search(&all, "vortex")
            .iter()
            .any(|e| matches!(e.action, StudioAction::SetTool(InteractiveTool::Vortex))));
        // Single-key shortcut mode commands are searchable in both languages.
        assert!(search(&all, "single-key").iter().any(|e| matches!(
            e.action,
            StudioAction::SetSingleKeyShortcutMode(SingleKeyShortcutMode::Disabled)
        )));
        assert!(search(&all, "单键")
            .iter()
            .any(|e| matches!(e.action, StudioAction::CycleSingleKeyShortcutMode)));
    }

    #[test]
    fn palette_entries_and_help_rows_match_single_key_shortcut_mode() {
        let preset = &builtin_presets()[0];
        let mut state =
            StudioState::from_yaml(preset.yaml, Some(preset.id.into()), None, 1, UiLang::En)
                .unwrap();

        let key_for = |entries: &[PaletteEntry], pred: fn(StudioAction) -> bool| -> String {
            entries
                .iter()
                .find(|e| pred(e.action))
                .expect("expected palette entry")
                .keys
                .clone()
        };

        state.chrome.single_key_shortcuts = SingleKeyShortcutMode::Enabled;
        let en_entries = entries(&state);
        assert_eq!(
            key_for(&en_entries, |a| matches!(a, StudioAction::ResetSim)),
            "R"
        );
        assert_eq!(
            key_for(&en_entries, |a| matches!(a, StudioAction::ToggleHelp)),
            "F1"
        );
        assert_eq!(
            key_for(&en_entries, |a| matches!(a, StudioAction::OpenYaml)),
            "Ctrl O"
        );

        state.chrome.single_key_shortcuts = SingleKeyShortcutMode::RequireAlt;
        let alt_entries = entries(&state);
        assert_eq!(
            key_for(&alt_entries, |a| matches!(a, StudioAction::ResetSim)),
            "Alt+R"
        );
        assert_eq!(
            key_for(&alt_entries, |a| matches!(
                a,
                StudioAction::SetTool(InteractiveTool::Orbit)
            )),
            "Alt+1"
        );
        assert_eq!(
            key_for(&alt_entries, |a| matches!(a, StudioAction::ToggleHelp)),
            "F1"
        );

        state.chrome.single_key_shortcuts = SingleKeyShortcutMode::Disabled;
        let dis_entries = entries(&state);
        assert_eq!(
            key_for(&dis_entries, |a| matches!(a, StudioAction::ResetSim)),
            ""
        );
        assert_eq!(
            key_for(&dis_entries, |a| matches!(a, StudioAction::ToggleLeft)),
            ""
        );
        assert_eq!(
            key_for(&dis_entries, |a| matches!(a, StudioAction::ToggleHelp)),
            "F1"
        );

        let rows_en = help_rows(SingleKeyShortcutMode::Enabled, UiLang::En);
        assert!(rows_en.iter().any(|(k, _, _)| k == "Space"));
        assert!(rows_en.iter().any(|(k, _, _)| k == "F1  ?"));

        let rows_alt = help_rows(SingleKeyShortcutMode::RequireAlt, UiLang::En);
        assert!(rows_alt.iter().any(|(k, _, _)| k == "Alt+Space"));
        assert!(rows_alt.iter().any(|(k, _, _)| k == "Alt+1 – Alt+8"));
        assert!(rows_alt.iter().any(|(k, _, _)| k == "Alt+[   Alt+]"));
        assert!(rows_alt.iter().any(|(k, _, _)| k == "F1  Alt+?"));

        let rows_dis = help_rows(SingleKeyShortcutMode::Disabled, UiLang::En);
        assert!(!rows_dis.iter().any(|(k, _, _)| k.contains("Space")));
        assert!(!rows_dis.iter().any(|(k, _, _)| k.contains('?')));
        assert!(rows_dis.iter().any(|(k, _, _)| k == "F1"));
        assert!(rows_dis.iter().any(|(k, _, _)| k == "Ctrl/⌘ K"));
    }

    #[test]
    fn palette_includes_step_camera_particle_and_panel_actions_bilingually() {
        let preset = &builtin_presets()[0];
        for lang in [UiLang::En, UiLang::Zh] {
            let state =
                StudioState::from_yaml(preset.yaml, Some(preset.id.into()), None, 1, lang).unwrap();
            let all = entries(&state);
            assert!(search(&all, "orbit left").iter().any(|e| matches!(
                e.action,
                StudioAction::Camera(CameraAction::OrbitStep(-1, 0))
            )));
            assert!(search(&all, "向左平移")
                .iter()
                .any(|e| matches!(e.action, StudioAction::Camera(CameraAction::PanStep(-1, 0)))));
            assert!(search(&all, "zoom in")
                .iter()
                .any(|e| matches!(e.action, StudioAction::Camera(CameraAction::ZoomStep(1)))));
            assert!(search(&all, "下一个粒子")
                .iter()
                .any(|e| matches!(e.action, StudioAction::CycleParticle(1))));
            assert!(search(&all, "widen").iter().any(|e| matches!(
                e.action,
                StudioAction::ResizePanel(PanelId::Workbench, 1, 0)
            )));
            assert!(search(&all, "分割比例")
                .iter()
                .any(|e| matches!(e.action, StudioAction::AdjustSplit(1))));
        }
    }

    #[test]
    fn palette_rows_and_help_close_emit_accesskit_metadata() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let state = test_state(UiLang::En);
        let mut pal = PaletteState::default();
        pal.open(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));

        // Frame 1 completes Area's initial sizing pass; frame 2 emits full AccessKit nodes.
        let _ = run_ui_frame(&ctx, screen, vec![], |ui| {
            let _ = show_palette(ui.ctx(), screen, &mut pal, &state);
        });
        let out = run_ui_frame(&ctx, screen, vec![], |ui| {
            let _ = show_palette(ui.ctx(), screen, &mut pal, &state);
        });
        let update = out
            .platform_output
            .accesskit_update
            .expect("accesskit update");
        let rows: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::Role::ListBoxOption)
            .collect();
        assert!(
            !rows.is_empty(),
            "command palette should emit ListBoxOption rows"
        );
        assert!(rows
            .iter()
            .all(|(_, n)| n.label().is_some_and(|l| !l.is_empty())));
        assert!(rows
            .iter()
            .any(|(_, n)| n.toggled() == Some(egui::accesskit::Toggled::True)));

        let mut help_open = true;
        let mut help_mode = SingleKeyShortcutMode::Enabled;
        let mut help_focus = ModalFocusState::default();
        help_focus.on_open(&ctx);
        let _ = run_ui_frame(&ctx, screen, vec![], |ui| {
            show_help(
                ui.ctx(),
                screen,
                &mut help_open,
                &mut help_mode,
                &mut help_focus,
                UiLang::Zh,
            );
        });
        let help_out = run_ui_frame(&ctx, screen, vec![], |ui| {
            show_help(
                ui.ctx(),
                screen,
                &mut help_open,
                &mut help_mode,
                &mut help_focus,
                UiLang::Zh,
            );
        });
        let help_update = help_out
            .platform_output
            .accesskit_update
            .expect("help accesskit update");
        assert!(help_update.nodes.iter().any(|(_, n)| {
            n.role() == egui::Role::Button && n.label() == Some("关闭快捷键一览")
        }));
    }

    fn test_state(lang: UiLang) -> StudioState {
        let preset = &builtin_presets()[0];
        StudioState::from_yaml(preset.yaml, Some(preset.id.into()), None, 1, lang).unwrap()
    }

    fn key_event(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn raw_input_with(screen: Rect, events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        }
    }

    fn run_ui_frame(
        ctx: &egui::Context,
        screen: Rect,
        events: Vec<egui::Event>,
        f: impl FnMut(&mut egui::Ui),
    ) -> egui::FullOutput {
        let mut out = ctx.run_ui(raw_input_with(screen, events), f);
        out.textures_delta.clear();
        out
    }

    #[test]
    fn palette_traps_tab_and_shift_tab_and_restores_focus_on_close() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let state = test_state(UiLang::En);
        let mut palette = PaletteState::default();
        let mut trigger_id = None;

        // Frame 0: render a background button and focus it.
        let _ = run_ui_frame(&ctx, screen, vec![], |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let resp = ui.button("Trigger");
                resp.request_focus();
                trigger_id = Some(resp.id);
            });
        });
        let trigger_id = trigger_id.unwrap();
        assert_eq!(ctx.memory(|m| m.focused()), Some(trigger_id));

        // Open palette and narrow results to a small deterministic set.
        palette.open(&ctx);
        palette.query = "camera:".to_string();
        let expected_rows = search(&entries(&state), &palette.query).len().min(MAX_ROWS);
        assert!(expected_rows >= 2, "expected multiple camera entries");

        let run_frame = |events: Vec<egui::Event>, palette: &mut PaletteState| {
            run_ui_frame(&ctx, screen, events, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = ui.button("Trigger");
                });
                let _ = show_palette(ui.ctx(), screen, palette, &state);
            })
        };

        // Frame 1: initial focus moves to search TextEdit and sets modal layer.
        let _ = run_frame(vec![], &mut palette);
        let search_id = ctx.memory(|m| m.focused()).expect("search input focused");
        assert_ne!(search_id, trigger_id);
        assert_eq!(
            ctx.memory(|m| m.top_modal_layer()),
            Some(egui::LayerId::new(
                egui::Order::Foreground,
                Id::unique("command_palette")
            ))
        );

        // Tab forward through all visible rows and wrap back to search_id.
        let mut visited = vec![search_id];
        for _ in 0..expected_rows {
            let _ = run_frame(vec![key_event(Key::Tab, Modifiers::NONE)], &mut palette);
            let focused = ctx.memory(|m| m.focused()).expect("row focused");
            assert_ne!(focused, trigger_id, "focus escaped modal to trigger");
            visited.push(focused);
        }
        assert_eq!(visited.len(), 1 + expected_rows);
        // One more Tab wraps back to search_id.
        let _ = run_frame(vec![key_event(Key::Tab, Modifiers::NONE)], &mut palette);
        assert_eq!(ctx.memory(|m| m.focused()), Some(search_id));

        // Shift+Tab wraps backward from search_id to the last visible row.
        let _ = run_frame(vec![key_event(Key::Tab, Modifiers::SHIFT)], &mut palette);
        assert_eq!(ctx.memory(|m| m.focused()), visited.last().copied());

        // Filtering out the currently focused row falls back to search_id.
        palette.query = "zzzz_no_match_zzzz".to_string();
        let _ = run_frame(vec![], &mut palette);
        assert_eq!(ctx.memory(|m| m.focused()), Some(search_id));

        // Escape closes the palette and restores focus to trigger_id.
        let _ = run_frame(vec![key_event(Key::Escape, Modifiers::NONE)], &mut palette);
        assert!(!palette.open);
        assert_eq!(ctx.memory(|m| m.focused()), Some(trigger_id));
    }

    #[test]
    fn help_focuses_close_button_traps_tab_restores_focus_and_exposes_accesskit_button() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let mut help_focus = ModalFocusState::default();
        let mut trigger_id = None;

        // Frame 0: focus a non-modal background trigger button.
        let _ = run_ui_frame(&ctx, screen, vec![], |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let resp = ui.button("Help trigger");
                resp.request_focus();
                trigger_id = Some(resp.id);
            });
        });
        let trigger_id = trigger_id.unwrap();
        assert_eq!(ctx.memory(|m| m.focused()), Some(trigger_id));

        // Open help overlay.
        let mut help_open = true;
        let mut shortcut_mode = SingleKeyShortcutMode::Enabled;
        help_focus.on_open(&ctx);

        let run_frame = |events: Vec<egui::Event>,
                         open: &mut bool,
                         mode: &mut SingleKeyShortcutMode,
                         focus: &mut ModalFocusState,
                         lang| {
            run_ui_frame(&ctx, screen, events, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = ui.button("Help trigger");
                });
                show_help(ui.ctx(), screen, open, mode, focus, lang);
            })
        };

        // Frame 1: egui::Area runs a first-frame sizing pass; initial focus is still requested.
        let _ = run_frame(
            vec![],
            &mut help_open,
            &mut shortcut_mode,
            &mut help_focus,
            UiLang::En,
        );
        let close_id = ctx.memory(|m| m.focused()).expect("close button focused");
        assert_ne!(close_id, trigger_id);
        assert_eq!(
            ctx.memory(|m| m.top_modal_layer()),
            Some(egui::LayerId::new(
                egui::Order::Foreground,
                Id::unique("shortcut_sheet")
            ))
        );

        // Frame 2: Area is visible and emits AccessKit Button role + localized accessible name.
        let out = run_frame(
            vec![],
            &mut help_open,
            &mut shortcut_mode,
            &mut help_focus,
            UiLang::En,
        );
        let update = out
            .platform_output
            .accesskit_update
            .expect("accesskit update emitted");
        let close_node = update
            .nodes
            .iter()
            .find(|(nid, _)| *nid == close_id.accesskit_id())
            .map(|(_, node)| node)
            .expect("close button node present in AccessKit tree");
        assert_eq!(close_node.role(), egui::accesskit::Role::Button);
        assert_eq!(close_node.label(), Some("Close keyboard shortcuts"));

        // Verify localized Chinese label as well.
        let out_zh = run_frame(
            vec![],
            &mut help_open,
            &mut shortcut_mode,
            &mut help_focus,
            UiLang::Zh,
        );
        let update_zh = out_zh
            .platform_output
            .accesskit_update
            .expect("accesskit update emitted for zh");
        let close_node_zh = update_zh
            .nodes
            .iter()
            .find(|(nid, _)| *nid == close_id.accesskit_id())
            .map(|(_, node)| node)
            .expect("close button node present in zh AccessKit tree");
        assert_eq!(close_node_zh.role(), egui::accesskit::Role::Button);
        assert_eq!(close_node_zh.label(), Some("关闭快捷键一览"));

        // Tab cycles through close button and the 3 shortcut mode buttons, then wraps back.
        let mut visited = vec![close_id];
        for _ in 0..SingleKeyShortcutMode::ALL.len() {
            let _ = run_frame(
                vec![key_event(Key::Tab, Modifiers::NONE)],
                &mut help_open,
                &mut shortcut_mode,
                &mut help_focus,
                UiLang::En,
            );
            let focused = ctx.memory(|m| m.focused()).expect("modal control focused");
            assert_ne!(focused, trigger_id);
            assert!(!visited.contains(&focused));
            visited.push(focused);
        }
        assert_eq!(visited.len(), 1 + SingleKeyShortcutMode::ALL.len());
        let _ = run_frame(
            vec![key_event(Key::Tab, Modifiers::NONE)],
            &mut help_open,
            &mut shortcut_mode,
            &mut help_focus,
            UiLang::En,
        );
        assert_eq!(ctx.memory(|m| m.focused()), Some(close_id));
        let _ = run_frame(
            vec![key_event(Key::Tab, Modifiers::SHIFT)],
            &mut help_open,
            &mut shortcut_mode,
            &mut help_focus,
            UiLang::En,
        );
        assert_eq!(ctx.memory(|m| m.focused()), visited.last().copied());

        // Escape closes help and restores focus to trigger_id.
        let _ = run_frame(
            vec![key_event(Key::Escape, Modifiers::NONE)],
            &mut help_open,
            &mut shortcut_mode,
            &mut help_focus,
            UiLang::En,
        );
        assert!(!help_open);
        assert_eq!(ctx.memory(|m| m.focused()), Some(trigger_id));
    }

    #[test]
    fn switching_between_overlays_preserves_original_return_focus() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let state = test_state(UiLang::En);
        let mut palette = PaletteState::default();
        let mut help_focus = ModalFocusState::default();
        let mut trigger_id = None;

        let _ = run_ui_frame(&ctx, screen, vec![], |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let resp = ui.button("Original trigger");
                resp.request_focus();
                trigger_id = Some(resp.id);
            });
        });
        let trigger_id = trigger_id.unwrap();

        // Open palette from trigger.
        palette.open(&ctx);
        let _ = run_ui_frame(&ctx, screen, vec![], |ui| {
            let _ = show_palette(ui.ctx(), screen, &mut palette, &state);
        });
        let palette_search_id = ctx.memory(|m| m.focused()).unwrap();
        assert_ne!(palette_search_id, trigger_id);

        // Switch from palette -> help (mirrors StudioApp::apply_action).
        palette.close(&ctx);
        let mut help_open = true;
        let mut shortcut_mode = SingleKeyShortcutMode::Enabled;
        help_focus.on_open(&ctx);
        let _ = run_ui_frame(&ctx, screen, vec![], |ui| {
            show_help(
                ui.ctx(),
                screen,
                &mut help_open,
                &mut shortcut_mode,
                &mut help_focus,
                UiLang::En,
            );
        });
        let help_close_id = ctx.memory(|m| m.focused()).unwrap();
        assert_ne!(help_close_id, trigger_id);
        assert_ne!(help_close_id, palette_search_id);

        // Switch from help -> palette (mirrors StudioApp::apply_action).
        help_focus.on_close(&ctx);
        palette.open(&ctx);
        let _ = run_ui_frame(&ctx, screen, vec![], |ui| {
            let _ = show_palette(ui.ctx(), screen, &mut palette, &state);
        });
        assert_eq!(ctx.memory(|m| m.focused()), Some(palette_search_id));

        // Closing palette restores the original non-modal trigger.
        palette.close(&ctx);
        assert_eq!(ctx.memory(|m| m.focused()), Some(trigger_id));
    }

    #[test]
    fn closing_overlay_without_saved_focus_clears_modal_focus() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let mut help_open = true;
        let mut shortcut_mode = SingleKeyShortcutMode::Enabled;
        let mut help_focus = ModalFocusState::default();

        assert_eq!(ctx.memory(|m| m.focused()), None);
        help_focus.on_open(&ctx);

        let _ = run_ui_frame(&ctx, screen, vec![], |ui| {
            show_help(
                ui.ctx(),
                screen,
                &mut help_open,
                &mut shortcut_mode,
                &mut help_focus,
                UiLang::En,
            );
        });
        assert!(ctx.memory(|m| m.focused()).is_some());

        let _ = run_ui_frame(
            &ctx,
            screen,
            vec![key_event(Key::Escape, Modifiers::NONE)],
            |ui| {
                show_help(
                    ui.ctx(),
                    screen,
                    &mut help_open,
                    &mut shortcut_mode,
                    &mut help_focus,
                    UiLang::En,
                );
            },
        );
        assert!(!help_open);
        assert_eq!(ctx.memory(|m| m.focused()), None);
    }
}
