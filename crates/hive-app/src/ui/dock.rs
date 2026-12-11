//! The floating glass chrome around the viewport: the three capsules of the top bar, the tool
//! rail with its travelling lens, the brush popover, the camera capsule and the status bar.
//! Everything floats over a full-window scene, so the glass always has particles to bend.

use egui::{Align2, Color32, ComboBox, CornerRadius, Id, Pos2, Rect, RichText, Slider, Ui, Vec2};
use hive_core::{builtin_presets, MAX_PASSES_PER_FRAME};

use crate::actions::{CameraAction, StudioAction};
use crate::app_state::{InteractiveTool, SingleKeyShortcutMode, StudioState};
use crate::history::PlaybackMode;
use crate::ui::glass::{self, GlassKind, SPRING_PANEL};
use crate::ui::i18n::{preset_text, tool_label, Msg};
use crate::ui::icons::{self, Icon};
use crate::ui::panels::{DockLayout, DockSide, LayoutPreset, PanelId, RailSide};
use crate::ui::theme::{
    accent, accent_dim, amber, emerald, rose, strong, text_muted, text_primary, text_secondary,
};

pub const MARGIN: f32 = 12.0;
pub const BAR_HEIGHT: f32 = 44.0;
pub const GAP: f32 = 10.0;
const RAIL_CELL: f32 = 38.0;

/// Where everything goes this frame: the dockable panels' geometry.
pub type StudioLayout = DockLayout;

/// The Layout menu: ready-made arrangements, where each panel docks, and the rail's side.
fn layout_menu(ui: &mut Ui, state: &mut StudioState, action: &mut StudioAction) {
    let lang = state.chrome.lang;
    let resp = glass::icon_button(ui, 32.0, false, lang.tr(Msg::LayoutMenu), |p, r, c| {
        icons::paint(p, Icon::Layout, r, c)
    })
    .on_hover_text(lang.tr(Msg::LayoutDragAPanelByItsGripToDockItTo));
    egui::Popup::menu(&resp)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(260.0);
            ui.label(
                RichText::new(lang.tr(Msg::Arrangements))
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
                            DockSide::Left => lang.tr(Msg::Left),
                            DockSide::Right => lang.tr(Msg::Right),
                            DockSide::Top => lang.tr(Msg::PositionTop),
                            DockSide::Bottom => lang.tr(Msg::PositionBottom),
                            DockSide::Float => lang.tr(Msg::Float),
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
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    match place.side {
                        DockSide::Left | DockSide::Right => {
                            ui.label(
                                RichText::new(format!(
                                    "{} {:.0}",
                                    lang.tr(Msg::Width),
                                    place.width
                                ))
                                .size(11.0)
                                .color(text_secondary()),
                            );
                            if ui
                                .small_button("−")
                                .on_hover_text(lang.tr(Msg::NarrowerAltPlusLeft))
                                .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, -1, 0);
                            }
                            if ui
                                .small_button("+")
                                .on_hover_text(lang.tr(Msg::WiderAltPlusRight))
                                .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, 1, 0);
                            }
                            if ui
                                .small_button(lang.tr(Msg::Reset))
                                .on_hover_text(lang.tr(Msg::ResetPanelWidth))
                                .clicked()
                            {
                                *action = StudioAction::ResetPanelSize(id);
                            }
                        }
                        DockSide::Top | DockSide::Bottom => {
                            ui.label(
                                RichText::new(format!(
                                    "{} {:.0}",
                                    lang.tr(Msg::Height),
                                    place.height
                                ))
                                .size(11.0)
                                .color(text_secondary()),
                            );
                            if ui
                                .small_button("−")
                                .on_hover_text(lang.tr(Msg::ShorterAltPlusDown))
                                .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, 0, -1);
                            }
                            if ui
                                .small_button("+")
                                .on_hover_text(lang.tr(Msg::TallerAltPlusUp))
                                .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, 0, 1);
                            }
                            if ui
                                .small_button(lang.tr(Msg::Reset))
                                .on_hover_text(lang.tr(Msg::ResetPanelHeight))
                                .clicked()
                            {
                                *action = StudioAction::ResetPanelSize(id);
                            }
                        }
                        DockSide::Float => {
                            ui.label(
                                RichText::new(format!(
                                    "{} {:.0}",
                                    lang.tr(Msg::W),
                                    place.float_size[0]
                                ))
                                .size(11.0)
                                .color(text_secondary()),
                            );
                            if ui
                                .small_button("−")
                                .on_hover_text(lang.tr(Msg::NarrowerAltPlusLeft))
                                .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, -1, 0);
                            }
                            if ui
                                .small_button("+")
                                .on_hover_text(lang.tr(Msg::WiderAltPlusRight))
                                .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, 1, 0);
                            }
                            ui.label(
                                RichText::new(format!(
                                    "{} {:.0}",
                                    lang.tr(Msg::H),
                                    place.float_size[1]
                                ))
                                .size(11.0)
                                .color(text_secondary()),
                            );
                            if ui
                                .small_button("−")
                                .on_hover_text(lang.tr(Msg::ShorterAltPlusDown))
                                .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, 0, -1);
                            }
                            if ui
                                .small_button("+")
                                .on_hover_text(lang.tr(Msg::TallerAltPlusUp))
                                .clicked()
                            {
                                *action = StudioAction::ResizePanel(id, 0, 1);
                            }
                            if ui
                                .small_button(lang.tr(Msg::Reset))
                                .on_hover_text(lang.tr(Msg::ResetFloatingSize))
                                .clicked()
                            {
                                *action = StudioAction::ResetPanelSize(id);
                            }
                        }
                    }
                });
            }
            if state.chrome.panels.shares_edge() {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(
                        RichText::new(format!(
                            "{} {:.0}%",
                            lang.tr(Msg::SplitRatio),
                            state.chrome.panels.split * 100.0
                        ))
                        .size(11.5)
                        .color(text_muted()),
                    );
                    if ui
                        .small_button("−")
                        .on_hover_text(lang.tr(Msg::DecreaseWorkbenchShareAltPlus))
                        .clicked()
                    {
                        *action = StudioAction::AdjustSplit(-1);
                    }
                    if ui
                        .small_button("+")
                        .on_hover_text(lang.tr(Msg::IncreaseWorkbenchShareAltPlus))
                        .clicked()
                    {
                        *action = StudioAction::AdjustSplit(1);
                    }
                    if ui
                        .small_button(lang.tr(Msg::Reset))
                        .on_hover_text(lang.tr(Msg::ResetSplitRatioTo50))
                        .clicked()
                    {
                        *action = StudioAction::ResetSplit;
                    }
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(lang.tr(Msg::ToolRail))
                        .size(11.5)
                        .color(text_muted()),
                );
                ui.selectable_value(
                    &mut state.chrome.panels.rail,
                    RailSide::Left,
                    lang.tr(Msg::Left),
                );
                ui.selectable_value(
                    &mut state.chrome.panels.rail,
                    RailSide::Right,
                    lang.tr(Msg::Right),
                );
            });
            ui.label(
                RichText::new(lang.tr(Msg::TipUseAltPlusArrowsToResizePanelsAndAlt))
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
            let workbench_tip = shortcut_mode.format_tooltip(lang.tr(Msg::WorkbenchPanel), "[");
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
                shortcut_mode.format_tooltip(lang.tr(Msg::StepBack), ",")
            } else {
                lang.tr(Msg::StepBack).to_string()
            };
            if icon(ui, Icon::StepBack, false, &back_tip) {
                action = StudioAction::StepBack;
            }
            let (which, tip) = if state.sim.paused {
                (
                    Icon::Play,
                    shortcut_mode.format_tooltip(lang.tr(Msg::Play), "Space"),
                )
            } else {
                (
                    Icon::Pause,
                    shortcut_mode.format_tooltip(lang.tr(Msg::Pause), "Space"),
                )
            };
            if icon(ui, which, !state.sim.paused, &tip) {
                action = StudioAction::TogglePlay;
            }
            let step_tip = shortcut_mode.format_tooltip(lang.tr(Msg::StepForward), ".");
            if icon(ui, Icon::Step, false, &step_tip) {
                action = StudioAction::StepOnce;
            }
            let reset_tip = shortcut_mode.format_tooltip(lang.tr(Msg::ResetSimulation), "R");
            if icon(ui, Icon::Reset, false, &reset_tip) {
                action = StudioAction::ResetSim;
            }
            let recording = state.chrome.recording.is_some();
            let rec_tip = if recording {
                lang.tr(Msg::StopRecording)
            } else {
                lang.tr(Msg::RecordAPngFrameSequence)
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
                RichText::new(lang.tr(Msg::Passes))
                    .size(11.5)
                    .color(text_secondary()),
            );
            let mut passes = state.sim.effective_config.simulation.passes_per_frame;
            ui.spacing_mut().slider_width = 96.0;
            if ui
                .add(Slider::new(&mut passes, 1..=MAX_PASSES_PER_FRAME).show_value(true))
                .on_hover_text(lang.tr(Msg::SimulationPassesPerRenderedFrame))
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
                .unwrap_or_else(|| lang.tr(Msg::CustomYaml));
            ui.add_space(4.0);
            ComboBox::from_id_salt("dock_preset_combo")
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
                });
            glass::hairline_v(ui, 30.0);
            if text_button(ui, lang.tr(Msg::Open), lang.tr(Msg::OpenYamlCtrlPlusO)) {
                action = StudioAction::OpenYaml;
            }
            if text_button(ui, lang.tr(Msg::Save), lang.tr(Msg::SaveYamlCtrlPlusS)) {
                action = StudioAction::SaveYaml;
            }
            ui.menu_button(RichText::new(lang.tr(Msg::Export)).size(12.5), |ui| {
                for (act, label) in [
                    (StudioAction::SavePng, lang.tr(Msg::ScenePng19201080)),
                    (
                        StudioAction::SaveStudioScreenshot,
                        lang.tr(Msg::StudioScreenshotCtrlPlusShiftPlusS),
                    ),
                    (StudioAction::ExportXyz, "Extended XYZ (.xyz)"),
                    (StudioAction::ExportCsv, lang.tr(Msg::ThermodynamicsCsvCsv)),
                    (StudioAction::ExportJson, lang.tr(Msg::SummaryJsonJson)),
                    (
                        StudioAction::ExportBundle,
                        lang.tr(Msg::AnalyticsBundleFolder),
                    ),
                    (
                        StudioAction::ExportBundle,
                        lang.tr(Msg::AnalyticsBundleFolder),
                    ),
                ] {
                    if ui.button(label).clicked() {
                        action = act;
                        ui.close();
                    }
                }
            });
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
                        RichText::new(format!("⌕  {}   Ctrl K", lang.tr(Msg::Search)))
                            .size(12.5)
                            .color(text_secondary()),
                    )
                    .corner_radius(14),
                )
                .on_hover_text(lang.tr(Msg::CommandPalettePresetsToolsAndActions));
            if search.clicked() {
                action = StudioAction::OpenPalette;
            }
            if icon(
                ui,
                Icon::Help,
                state.chrome.help_open,
                lang.tr(Msg::KeyboardShortcutsF1),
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
                .on_hover_text(lang.tr(Msg::SwitchUiLanguageEnglish))
                .clicked()
            {
                action = StudioAction::ToggleLanguage;
            }
            if icon(
                ui,
                Icon::Appearance,
                false,
                lang.tr(Msg::AppearanceThemesBackdropAndAccent),
            ) {
                action = StudioAction::OpenAppearance;
            }
            layout_menu(ui, state, &mut action);
            glass::hairline_v(ui, 30.0);
            let inspector_tip = shortcut_mode.format_tooltip(lang.tr(Msg::InspectorPanel), "]");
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
                        RichText::new(lang.tr(Msg::Radius))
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
                            RichText::new(lang.tr(Msg::Species))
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
                                for (idx, sp) in
                                    state.sim.effective_config.particles.iter().enumerate()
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
                            RichText::new(lang.tr(Msg::Strength2))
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
                    RichText::new(lang.tr(Msg::WheelBrushRadiusTwoFingerSlidePan))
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
                        lang.tr(Msg::Iso),
                        lang.tr(Msg::IsometricView),
                    ),
                    (CameraAction::Xy, "XY", lang.tr(Msg::TopViewOfTheXyPlane)),
                    (CameraAction::Xz, "XZ", lang.tr(Msg::FrontViewOfTheXzPlane)),
                    (CameraAction::Yz, "YZ", lang.tr(Msg::SideViewOfTheYzPlane)),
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
                    egui::Button::new(RichText::new(lang.tr(Msg::Ortho)).size(12.0).color(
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
                    .on_hover_text(lang.tr(Msg::ToggleOrthographicPerspectiveProjectionO))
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
                let fit_tip = shortcut_mode.format_tooltip(lang.tr(Msg::FitToTheFreeSpace), "F");
                if small(ui, Icon::Fit, false, &fit_tip) {
                    action = StudioAction::Camera(CameraAction::Fit);
                }
                let rotate_tip = shortcut_mode.format_tooltip(lang.tr(Msg::AutoRotate), "A");
                if small(ui, Icon::AutoRotate, state.chrome.auto_rotate, &rotate_tip) {
                    action = StudioAction::ToggleAutoRotate;
                }
                let follow_tip = if has_selection {
                    shortcut_mode.format_tooltip(lang.tr(Msg::FollowTheSelectedParticle), "G")
                } else {
                    lang.tr(Msg::ClickAParticleFirst).to_string()
                };
                let follow = ui.add_enabled_ui(has_selection, |ui| {
                    small(ui, Icon::Follow, state.chrome.follow_selected, &follow_tip)
                });
                if follow.inner {
                    action = StudioAction::ToggleFollow;
                }
                glass::hairline_v(ui, 26.0);
                let nav_tip = lang.tr(Msg::NavigateSingleClickOrbitPanZoomParticle);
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
                            ui.add(
                                egui::Button::new(RichText::new(label).size(12.5))
                                    .min_size(Vec2::new(34.0, 26.0)),
                            )
                            .on_hover_text(tip)
                            .clicked()
                        };
                        if is_3d {
                            ui.label(
                                RichText::new(lang.tr(Msg::OrbitArrows))
                                    .size(11.5)
                                    .color(text_muted()),
                            );
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if step_btn(ui, "←", lang.tr(Msg::OrbitLeftLeft)) {
                                    action = StudioAction::Camera(CameraAction::OrbitStep(-1, 0));
                                }
                                if step_btn(ui, "→", lang.tr(Msg::OrbitRightRight)) {
                                    action = StudioAction::Camera(CameraAction::OrbitStep(1, 0));
                                }
                                if step_btn(ui, "↑", lang.tr(Msg::OrbitUpUp)) {
                                    action = StudioAction::Camera(CameraAction::OrbitStep(0, 1));
                                }
                                if step_btn(ui, "↓", lang.tr(Msg::OrbitDownDown)) {
                                    action = StudioAction::Camera(CameraAction::OrbitStep(0, -1));
                                }
                            });
                            ui.add_space(4.0);
                        }
                        ui.label(
                            RichText::new(if is_3d {
                                lang.tr(Msg::PanShiftPlusArrows)
                            } else {
                                lang.tr(Msg::PanArrows)
                            })
                            .size(11.5)
                            .color(text_muted()),
                        );
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if step_btn(ui, "←", lang.tr(Msg::PanLeftShiftPlusLeft)) {
                                action = StudioAction::Camera(CameraAction::PanStep(-1, 0));
                            }
                            if step_btn(ui, "→", lang.tr(Msg::PanRightShiftPlusRight)) {
                                action = StudioAction::Camera(CameraAction::PanStep(1, 0));
                            }
                            if step_btn(ui, "↑", lang.tr(Msg::PanUpShiftPlusUp)) {
                                action = StudioAction::Camera(CameraAction::PanStep(0, 1));
                            }
                            if step_btn(ui, "↓", lang.tr(Msg::PanDownShiftPlusDown)) {
                                action = StudioAction::Camera(CameraAction::PanStep(0, -1));
                            }
                        });
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(lang.tr(Msg::ZoomPlus))
                                .size(11.5)
                                .color(text_muted()),
                        );
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if step_btn(ui, "−", lang.tr(Msg::ZoomOut)) {
                                action = StudioAction::Camera(CameraAction::ZoomStep(-1));
                            }
                            if step_btn(ui, "+", lang.tr(Msg::ZoomInPlus)) {
                                action = StudioAction::Camera(CameraAction::ZoomStep(1));
                            }
                        });
                        ui.separator();
                        ui.label(
                            RichText::new(lang.tr(Msg::ParticleNShiftPlusN))
                                .size(11.5)
                                .color(text_muted()),
                        );
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if step_btn(
                                ui,
                                lang.tr(Msg::Prev),
                                lang.tr(Msg::PreviousParticleTooltip),
                            ) {
                                action = StudioAction::CycleParticle(-1);
                            }
                            if step_btn(ui, lang.tr(Msg::Next), lang.tr(Msg::NextParticleTooltip)) {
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
fn status_indicator(ui: &mut Ui, dot: Color32, label: RichText) {
    let spacing = ui.spacing().item_spacing.x;
    ui.spacing_mut().item_spacing.x = 6.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, dot);
    ui.spacing_mut().item_spacing.x = spacing;
    ui.label(label);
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
                ui.horizontal(|ui| {
                    ui.set_height(22.0);
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (dot, label) = if state.chrome.gpu_fault {
                        (rose(), lang.tr(Msg::GpuFaultResetToRecover).to_string())
                    } else if let Some(rec) = &state.chrome.recording {
                        (rose(), format!("REC {}", rec.frames_written))
                    } else if state.sim.paused {
                        (amber(), lang.tr(Msg::Paused).to_string())
                    } else if tl.mode == PlaybackMode::Replay {
                        (accent(), lang.tr(Msg::Replaying).to_string())
                    } else {
                        (emerald(), lang.tr(Msg::Running).to_string())
                    };
                    status_indicator(
                        ui,
                        dot,
                        RichText::new(label)
                            .size(12.0)
                            .strong()
                            .color(text_primary()),
                    );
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
                            lang.tr(Msg::StepsS)
                        )));
                    }
                    crate::ui::math::formula_styled(
                        ui,
                        &format!("N={}", t.count),
                        12.0,
                        text_secondary(),
                    );
                    ui.label(mono(format!("{} {}", lang.tr(Msg::StepLower), t.step)));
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
                        .on_hover_text(lang.tr(Msg::RelativeDriftOfTheTotalEnergySinceThe));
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
                        .on_hover_text(lang.tr(Msg::SnapshotRingBufferMemoryUsedCap));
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
            (amber(), lang.tr(Msg::Replay))
        } else {
            (emerald(), lang.tr(Msg::Live))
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

        let back_tip = lang.tr(Msg::StepBack2);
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
            lang.tr(Msg::PlaySpace)
        } else {
            lang.tr(Msg::PauseSpace)
        };
        if glass::icon_button(ui, 24.0, !paused, play_tip, |p, r, c| {
            icons::paint(p, play_icon, r, c)
        })
        .on_hover_text(play_tip)
        .clicked()
        {
            *action = StudioAction::TogglePlay;
        }

        let fwd_tip = lang.tr(Msg::StepForward2);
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
            .on_hover_text(lang.tr(Msg::ScrubTimelineAcrossBufferedFrames));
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
                        RichText::new(lang.tr(Msg::ResumeLive))
                            .size(11.5)
                            .strong()
                            .color(emerald()),
                    )
                    .corner_radius(12),
                )
                .on_hover_text(lang.tr(Msg::ContinueLiveGpuSimulationFromThisFrame))
                .clicked()
        {
            *action = StudioAction::ReturnToLive;
        }
    });
}
