use crate::actions::{CameraAction, StudioAction};
use crate::app_state::SingleKeyShortcutMode;
use crate::cli::ColorModeChoice;
use crate::ui::i18n::{color_mode_label, UiLang};
use crate::ui::panels::{DockSide, LayoutPreset, PanelId};
use crate::ui::themes::THEMES;

use super::catalog::CatalogCtx;
use super::search::{entry, PaletteEntry};

pub(super) fn push_camera_entries(cx: &CatalogCtx, out: &mut Vec<PaletteEntry>) {
    let group_view = cx.lang.tr("视图", "View");
    let m = cx.shortcut_mode;
    let views: [(CameraAction, &str, &str, String); 6] = [
        (
            CameraAction::Fit,
            "相机自适应取景",
            "Camera: fit",
            m.format_hint("F"),
        ),
        (
            CameraAction::ToggleOrthographic,
            "相机：切换正交投影",
            "Camera: toggle orthographic",
            m.format_hint("O"),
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
    ];
    for (cam, zh, en, keys) in views {
        let e = cx.both(zh, en);
        out.push(entry(StudioAction::Camera(cam), e.0, group_view, keys, e.1));
    }
    push_camera_step_entries(cx, out);
    push_camera_extra_entries(cx, out);
}

fn push_camera_step_entries(cx: &CatalogCtx, out: &mut Vec<PaletteEntry>) {
    let group_view = cx.lang.tr("视图", "View");
    let m = cx.shortcut_mode;
    let steps: [(CameraAction, &str, &str, String); 10] = [
        (
            CameraAction::OrbitStep(-1, 0),
            "相机：向左旋转",
            "Camera: orbit left",
            "←".into(),
        ),
        (
            CameraAction::OrbitStep(1, 0),
            "相机：向右旋转",
            "Camera: orbit right",
            "→".into(),
        ),
        (
            CameraAction::OrbitStep(0, 1),
            "相机：向上旋转",
            "Camera: orbit up",
            "↑".into(),
        ),
        (
            CameraAction::OrbitStep(0, -1),
            "相机：向下旋转",
            "Camera: orbit down",
            "↓".into(),
        ),
        (
            CameraAction::PanStep(-1, 0),
            "相机：向左平移",
            "Camera: pan left",
            "⇧ ←".into(),
        ),
        (
            CameraAction::PanStep(1, 0),
            "相机：向右平移",
            "Camera: pan right",
            "⇧ →".into(),
        ),
        (
            CameraAction::PanStep(0, 1),
            "相机：向上平移",
            "Camera: pan up",
            "⇧ ↑".into(),
        ),
        (
            CameraAction::PanStep(0, -1),
            "相机：向下平移",
            "Camera: pan down",
            "⇧ ↓".into(),
        ),
        (
            CameraAction::ZoomStep(1),
            "相机：放大",
            "Camera: zoom in",
            m.format_hint("+"),
        ),
        (
            CameraAction::ZoomStep(-1),
            "相机：缩小",
            "Camera: zoom out",
            m.format_hint("-"),
        ),
    ];
    for (cam, zh, en, keys) in steps {
        let e = cx.both(zh, en);
        out.push(entry(StudioAction::Camera(cam), e.0, group_view, keys, e.1));
    }
}

fn push_camera_extra_entries(cx: &CatalogCtx, out: &mut Vec<PaletteEntry>) {
    let group_view = cx.lang.tr("视图", "View");
    let m = cx.shortcut_mode;
    let extras: [(StudioAction, &str, &str, String, &str); 6] = [
        (
            StudioAction::CycleParticle(1),
            "选择下一个粒子",
            "Select next particle",
            m.format_hint("N"),
            " inspect cycle",
        ),
        (
            StudioAction::CycleParticle(-1),
            "选择上一个粒子",
            "Select previous particle",
            m.format_hint("⇧ N"),
            " inspect cycle",
        ),
        (
            StudioAction::ToggleAutoRotate,
            "切换自动旋转",
            "Toggle auto-rotate",
            m.format_hint("A"),
            " turntable",
        ),
        (
            StudioAction::ToggleFollow,
            "相机跟随选中粒子",
            "Follow selected particle",
            m.format_hint("G"),
            " track",
        ),
        (
            StudioAction::ToggleLeft,
            "显示/隐藏工作台面板",
            "Toggle workbench panel",
            m.format_hint("["),
            " sidebar left panel 左侧",
        ),
        (
            StudioAction::ToggleRight,
            "显示/隐藏检视器面板",
            "Toggle inspector panel",
            m.format_hint("]"),
            " sidebar right panel 右侧",
        ),
    ];
    for (act, zh, en, keys, suffix) in extras {
        let e = cx.both(zh, en);
        out.push(entry(act, e.0, group_view, keys, e.1 + suffix));
    }
}

pub(super) fn push_view_and_layout_entries(cx: &CatalogCtx, out: &mut Vec<PaletteEntry>) {
    let group_layout = cx.lang.tr("布局", "Layout");
    for preset in LayoutPreset::ALL {
        out.push(entry(
            StudioAction::ApplyLayout(preset),
            format!(
                "{}: {}",
                cx.lang.tr("布局", "Layout"),
                preset.label(cx.lang)
            ),
            group_layout,
            "",
            format!("{} dock panels 停靠 面板", preset.label(cx.other)),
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
                format!("{}: {}", id.label(cx.lang), side.label(cx.lang)),
                group_layout,
                "",
                format!("{} {} dock 停靠", id.label(cx.other), side.label(cx.other)),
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
            let title = format!("{}: {}", id.label(cx.lang), cx.lang.tr(zh, en));
            let alias = format!(
                "{} {} resize panel 调整 尺寸",
                id.label(cx.other),
                cx.other.tr(zh, en)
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
        let e = cx.both(zh, en);
        out.push(entry(
            act,
            e.0,
            group_layout,
            keys,
            e.1 + " divider resize 分隔",
        ));
    }
}

pub(super) fn push_theme_and_a11y_entries(cx: &CatalogCtx, out: &mut Vec<PaletteEntry>) {
    let group_theme = cx.lang.tr("主题", "Theme");
    let group_view = cx.lang.tr("视图", "View");
    let e = cx.both("外观：主题与背景", "Appearance: themes & backdrop");
    out.push(entry(
        StudioAction::OpenAppearance,
        e.0,
        group_theme,
        "",
        e.1 + " theme background colour color 颜色 背景",
    ));
    let e = cx.both("切换浅色/深色面板", "Toggle light / dark panels");
    out.push(entry(
        StudioAction::ToggleTone,
        e.0,
        group_theme,
        cx.shortcut_mode.format_hint("T"),
        e.1 + " dark mode light mode 夜间 日间",
    ));
    for t in THEMES {
        out.push(entry(
            StudioAction::SetTheme(t),
            format!(
                "{}: {}",
                cx.lang.tr("主题", "Theme"),
                cx.lang.tr(t.name_zh, t.name_en)
            ),
            group_theme,
            "",
            format!(
                "{} {} {} {}",
                cx.other.tr(t.name_zh, t.name_en),
                t.id,
                cx.lang.tr(t.desc_zh, t.desc_en),
                t.group.label(cx.other)
            ),
        ));
    }
    let e = cx.both(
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
    let e = cx.both("切换界面语言", "Switch language");
    out.push(entry(
        StudioAction::ToggleLanguage,
        e.0,
        group_view,
        "",
        e.1 + " 中文 English Українська",
    ));
    let e = cx.both("键盘快捷键", "Keyboard shortcuts");
    out.push(entry(
        StudioAction::ToggleHelp,
        e.0,
        group_view,
        "F1",
        e.1 + " help",
    ));
    let e = cx.both("切换单键快捷键模式", "Cycle single-key shortcut mode");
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
            cx.lang.tr("单键快捷键", "Single-key shortcuts"),
            mode.label(cx.lang)
        );
        let alt_title = if cx.lang == UiLang::Zh { &en } else { &zh };
        out.push(entry(
            StudioAction::SetSingleKeyShortcutMode(mode),
            title,
            group_view,
            "",
            format!("{alt_title} accessibility keyboard shortcuts wcag alt 无障碍 快捷键"),
        ));
    }
}

pub(super) fn push_color_and_file_entries(cx: &CatalogCtx, out: &mut Vec<PaletteEntry>) {
    let group_color = cx.lang.tr("着色", "Coloring");
    let group_file = cx.lang.tr("文件", "File");
    for mode in ColorModeChoice::ALL {
        out.push(entry(
            StudioAction::SetColorMode(mode),
            format!(
                "{}: {}",
                cx.lang.tr("着色", "Color by"),
                color_mode_label(cx.lang, mode)
            ),
            group_color,
            "",
            format!("{} {}", color_mode_label(cx.other, mode), mode.label()),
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
        let e = cx.both(zh, en);
        out.push(entry(action, e.0, group_file, keys, e.1));
    }
}
