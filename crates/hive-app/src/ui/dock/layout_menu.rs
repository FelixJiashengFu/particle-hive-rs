use egui::{RichText, Ui, Vec2};

use crate::actions::StudioAction;
use crate::app_state::StudioState;
use crate::ui::glass;
use crate::ui::i18n::UiLang;
use crate::ui::icons::{self, Icon};
use crate::ui::panels::{DockSide, LayoutPreset, PanelId, PanelPlacement, RailSide};
use crate::ui::theme::{labeled_compact_button, text_muted, text_secondary};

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
pub(super) fn layout_menu(ui: &mut Ui, state: &mut StudioState, action: &mut StudioAction) {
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
            layout_presets_section(ui, lang, action);
            ui.separator();
            for id in PanelId::ALL {
                panel_dock_row(ui, state, id, lang, action);
                let place = *state.chrome.panels.get(id);
                panel_size_row(ui, id, place, lang, action);
            }
            if state.chrome.panels.shares_edge() {
                ui.separator();
                split_controls_row(ui, state.chrome.panels.split, lang, action);
            }
            ui.separator();
            rail_side_row(ui, &mut state.chrome.panels.rail, lang);
        });
}

fn layout_presets_section(ui: &mut Ui, lang: UiLang, action: &mut StudioAction) {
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
}

fn panel_dock_row(
    ui: &mut Ui,
    state: &StudioState,
    id: PanelId,
    lang: UiLang,
    action: &mut StudioAction,
) {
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
}

fn panel_size_row(
    ui: &mut Ui,
    id: PanelId,
    place: PanelPlacement,
    lang: UiLang,
    action: &mut StudioAction,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        match place.side {
            DockSide::Left | DockSide::Right => {
                width_stepper(ui, id, lang.tr("宽度", "Width"), place.width, lang, action);
                reset_size_btn(ui, id, place.side, lang, action);
            }
            DockSide::Top | DockSide::Bottom => {
                height_stepper(
                    ui,
                    id,
                    lang.tr("高度", "Height"),
                    place.height,
                    lang,
                    action,
                );
                reset_size_btn(ui, id, place.side, lang, action);
            }
            DockSide::Float => {
                width_stepper(
                    ui,
                    id,
                    lang.tr("宽", "W"),
                    place.float_size[0],
                    lang,
                    action,
                );
                height_stepper(
                    ui,
                    id,
                    lang.tr("高", "H"),
                    place.float_size[1],
                    lang,
                    action,
                );
                reset_size_btn(ui, id, place.side, lang, action);
            }
        }
    });
}

fn width_stepper(
    ui: &mut Ui,
    id: PanelId,
    label: &str,
    value: f32,
    lang: UiLang,
    action: &mut StudioAction,
) {
    ui.label(
        RichText::new(format!("{label} {value:.0}"))
            .size(11.0)
            .color(text_secondary()),
    );
    if labeled_compact_button(
        ui,
        "−",
        &panel_action_label(id, lang, "变窄 (Alt+←)", "Narrower (Alt+Left)"),
        Vec2::splat(24.0),
    )
    .clicked()
    {
        *action = StudioAction::ResizePanel(id, -1, 0);
    }
    if labeled_compact_button(
        ui,
        "+",
        &panel_action_label(id, lang, "加宽 (Alt+→)", "Wider (Alt+Right)"),
        Vec2::splat(24.0),
    )
    .clicked()
    {
        *action = StudioAction::ResizePanel(id, 1, 0);
    }
}

fn height_stepper(
    ui: &mut Ui,
    id: PanelId,
    label: &str,
    value: f32,
    lang: UiLang,
    action: &mut StudioAction,
) {
    ui.label(
        RichText::new(format!("{label} {value:.0}"))
            .size(11.0)
            .color(text_secondary()),
    );
    if labeled_compact_button(
        ui,
        "−",
        &panel_action_label(id, lang, "变矮 (Alt+↓)", "Shorter (Alt+Down)"),
        Vec2::splat(24.0),
    )
    .clicked()
    {
        *action = StudioAction::ResizePanel(id, 0, -1);
    }
    if labeled_compact_button(
        ui,
        "+",
        &panel_action_label(id, lang, "加高 (Alt+↑)", "Taller (Alt+Up)"),
        Vec2::splat(24.0),
    )
    .clicked()
    {
        *action = StudioAction::ResizePanel(id, 0, 1);
    }
}

fn reset_size_btn(
    ui: &mut Ui,
    id: PanelId,
    side: DockSide,
    lang: UiLang,
    action: &mut StudioAction,
) {
    if labeled_compact_button(
        ui,
        lang.tr("重置", "Reset"),
        &panel_reset_label(id, lang, side),
        Vec2::splat(24.0),
    )
    .clicked()
    {
        *action = StudioAction::ResetPanelSize(id);
    }
}

fn split_controls_row(ui: &mut Ui, split: f32, lang: UiLang, action: &mut StudioAction) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(
            RichText::new(format!(
                "{} {:.0}%",
                lang.tr("分割比例", "Split"),
                split * 100.0
            ))
            .size(11.5)
            .color(text_muted()),
        );
        if labeled_compact_button(
            ui,
            "−",
            lang.tr("减小工作台占比 (Alt+,)", "Decrease workbench share (Alt+,)"),
            Vec2::splat(24.0),
        )
        .clicked()
        {
            *action = StudioAction::AdjustSplit(-1);
        }
        if labeled_compact_button(
            ui,
            "+",
            lang.tr("增大工作台占比 (Alt+.)", "Increase workbench share (Alt+.)"),
            Vec2::splat(24.0),
        )
        .clicked()
        {
            *action = StudioAction::AdjustSplit(1);
        }
        if labeled_compact_button(
            ui,
            lang.tr("重置", "Reset"),
            lang.tr("重置分割比例为 50%", "Reset split ratio to 50%"),
            Vec2::splat(24.0),
        )
        .clicked()
        {
            *action = StudioAction::ResetSplit;
        }
    });
}

fn rail_side_row(ui: &mut Ui, rail: &mut RailSide, lang: UiLang) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(lang.tr("工具栏", "Tool rail"))
                .size(11.5)
                .color(text_muted()),
        );
        ui.selectable_value(rail, RailSide::Left, lang.tr("左", "Left"));
        ui.selectable_value(rail, RailSide::Right, lang.tr("右", "Right"));
    });
    ui.label(
        RichText::new(lang.tr(
            "提示：也可用 Alt+方向键 调整面板尺寸，Alt+, / Alt+. 调整分割比例",
            "Tip: use Alt+Arrows to resize panels and Alt+, / Alt+. to adjust split",
        ))
        .size(10.5)
        .color(text_muted()),
    );
}
