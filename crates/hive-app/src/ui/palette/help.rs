use egui::{Id, Key, Rect, RichText, Ui, Vec2};

use crate::app_state::SingleKeyShortcutMode;
use crate::ui::glass::{self, GlassKind, SPRING_PANEL};
use crate::ui::i18n::UiLang;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{accent, strong, text_muted, text_primary, text_secondary};

use super::search::{trap_modal_focus, ModalFocusState};

/// Builds the rows for the keyboard shortcut sheet according to the active single-key mode.
pub fn help_rows(
    mode: SingleKeyShortcutMode,
    lang: UiLang,
) -> Vec<(String, &'static str, &'static str)> {
    let mut candidates = keyboard_help_rows(mode);
    candidates.extend(pointer_help_rows(lang));
    candidates
        .into_iter()
        .filter(|(keys, _, _)| !keys.is_empty())
        .collect()
}

fn keyboard_help_rows(mode: SingleKeyShortcutMode) -> Vec<(String, &'static str, &'static str)> {
    let help_key = match mode {
        SingleKeyShortcutMode::Enabled => "F1  ?".to_string(),
        SingleKeyShortcutMode::RequireAlt => "F1  Alt+?".to_string(),
        SingleKeyShortcutMode::Disabled => "F1".to_string(),
    };
    vec![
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
    ]
}

fn pointer_help_rows(lang: UiLang) -> Vec<(String, &'static str, &'static str)> {
    let alt = if cfg!(target_os = "macos") {
        "Option"
    } else {
        "Alt"
    };
    let left_drag = lang.tr("左键拖动", "Left drag");
    vec![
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
    ]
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
            help_header(ui, *open, focus, lang, &mut focus_ring, &mut close);
            ui.add_space(6.0);
            help_mode_bar(ui, mode, lang, &mut focus_ring);
            ui.add_space(8.0);
            help_rows_scroll(ui, &rows, lang);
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

fn help_header(
    ui: &mut Ui,
    open: bool,
    focus: &mut ModalFocusState,
    lang: UiLang,
    focus_ring: &mut Vec<Id>,
    close: &mut bool,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(lang.tr("快捷键与手势", "Shortcuts and gestures"))
                .size(17.0)
                .strong()
                .color(strong()),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let close_label = lang.tr("关闭快捷键一览", "Close keyboard shortcuts");
            let close_resp = glass::icon_button_labeled(ui, 26.0, false, close_label, |p, r, c| {
                icons::paint(p, Icon::Close, r, c)
            });
            focus_ring.push(close_resp.id);
            if open && focus.take_pending() {
                close_resp.request_focus();
            }
            if close_resp.clicked() {
                *close = true;
            }
        });
    });
}

fn help_mode_bar(
    ui: &mut Ui,
    mode: &mut SingleKeyShortcutMode,
    lang: UiLang,
    focus_ring: &mut Vec<Id>,
) {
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
}

fn help_rows_scroll(ui: &mut Ui, rows: &[(String, &'static str, &'static str)], lang: UiLang) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (keys, zh, en) in rows {
                ui.label(RichText::new(keys).monospace().size(12.0).color(accent()));
                ui.label(
                    RichText::new(lang.tr(zh, en))
                        .size(13.0)
                        .color(text_primary()),
                );
                ui.end_row();
            }
        });
}
