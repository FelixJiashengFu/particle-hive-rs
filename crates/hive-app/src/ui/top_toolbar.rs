use egui::{ComboBox, RichText, Slider, Ui};
use hive_core::{builtin_presets, PresetInfo};

use crate::app_state::{InteractiveTool, StudioState};
use crate::ui::i18n::{preset_text, tool_label};
use crate::ui::theme::{
    pill_badge, ACCENT_AMBER, ACCENT_AMBER_DIM, ACCENT_CYAN, ACCENT_CYAN_DIM, ACCENT_EMERALD,
    ACCENT_EMERALD_DIM, ACCENT_ROSE, ACCENT_ROSE_DIM, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraAction {
    Iso,
    Xy,
    Xz,
    Yz,
    Fit,
}

#[derive(Clone, Copy)]
pub enum ToolbarAction {
    None,
    StepOnce,
    ResetSim,
    PassesChanged,
    SelectPreset(&'static PresetInfo),
    OpenYaml,
    SaveYaml,
    SavePng,
    ExportXyz,
    ExportCsv,
    ExportJson,
    Camera(CameraAction),
    LanguageToggled,
}

/// Renders the two-tier Pro Scientific Studio top toolbar.
pub fn show_top_toolbar(
    ui: &mut Ui,
    state: &mut StudioState,
    step: u64,
    sim_time: f64,
    particle_count: usize,
) -> ToolbarAction {
    let mut action = ToolbarAction::None;
    let lang = state.lang;

    // Row 1: Playback, Telemetry, Preset Dropdown, File & Export, Language Switch
    ui.horizontal_wrapped(|ui| {
        let left_btn = if state.left_panel_open {
            lang.tr("◧ 隐藏左栏", "◧ Hide Left")
        } else {
            lang.tr("◧ 展开左栏", "◧ Left")
        };
        if ui.small_button(left_btn).clicked() {
            state.left_panel_open = !state.left_panel_open;
        }

        ui.separator();

        // Play/Pause, Step, Reset
        let play_text = if state.paused {
            RichText::new(lang.tr("▶ 运行 (Space)", "▶ Play (Space)"))
                .strong()
                .color(ACCENT_EMERALD)
        } else {
            RichText::new(lang.tr("⏸ 暂停 (Space)", "⏸ Pause (Space)"))
                .strong()
                .color(ACCENT_AMBER)
        };
        if ui.button(play_text).clicked() {
            state.paused = !state.paused;
        }
        if ui
            .button(lang.tr("⏭ 单步 (.)", "⏭ Step (.)"))
            .on_hover_text(lang.tr("向前推进 1 个模拟步", "Advance simulation by 1 pass"))
            .clicked()
        {
            action = ToolbarAction::StepOnce;
        }
        if ui
            .button(lang.tr("↺ 重置 (R)", "↺ Reset (R)"))
            .on_hover_text(lang.tr(
                "重新初始化粒子位置并重置步数与统计曲线",
                "Re-initialize particles and reset step/analytics",
            ))
            .clicked()
        {
            action = ToolbarAction::ResetSim;
        }

        // Passes/frame slider
        let mut passes = state.effective_config.simulation.passes_per_frame;
        ui.label(
            RichText::new(lang.tr("步/帧", "Passes"))
                .size(11.5)
                .color(TEXT_SECONDARY),
        );
        if ui
            .add(Slider::new(&mut passes, 1..=200).show_value(true))
            .changed()
        {
            state.overrides.sim.passes_per_frame = Some(passes);
            state.recompute_effective();
            action = ToolbarAction::PassesChanged;
        }

        ui.separator();

        // Monospace Telemetry Readout
        let status_badge = if state.paused {
            (lang.tr("已暂停", "PAUSED"), ACCENT_ROSE, ACCENT_ROSE_DIM)
        } else {
            (
                lang.tr("运行中", "RUNNING"),
                ACCENT_EMERALD,
                ACCENT_EMERALD_DIM,
            )
        };
        pill_badge(ui, status_badge.0, status_badge.1, status_badge.2);

        ui.label(
            RichText::new(format!(
                "{:>5.1} FPS | {:>6.0} sim/s | N={} | {}={} | t={:.3}",
                state.fps_smoothed,
                state.sims_per_sec,
                particle_count,
                lang.tr("步", "step"),
                step,
                sim_time
            ))
            .size(11.5)
            .monospace()
            .color(ACCENT_CYAN),
        );

        ui.separator();

        // Preset selector dropdown
        let current_preset_label = state
            .active_preset_id
            .as_deref()
            .and_then(|id| builtin_presets().iter().find(|p| p.id == id))
            .map(|p| preset_text(lang, p.id, p.name, p.summary).0)
            .unwrap_or_else(|| lang.tr("自定义 YAML", "Custom YAML"));

        ComboBox::from_id_salt("toolbar_preset_combo")
            .selected_text(current_preset_label)
            .width(195.0)
            .show_ui(ui, |ui| {
                for p in builtin_presets() {
                    let selected = state.active_preset_id.as_deref() == Some(p.id);
                    let (title, _) = preset_text(lang, p.id, p.name, p.summary);
                    if ui.selectable_label(selected, title).clicked() {
                        action = ToolbarAction::SelectPreset(p);
                    }
                }
            });

        // File & Export buttons
        if ui.small_button(lang.tr("打开配置", "Open YAML")).clicked() {
            action = ToolbarAction::OpenYaml;
        }
        if ui.small_button(lang.tr("保存配置", "Save YAML")).clicked() {
            action = ToolbarAction::SaveYaml;
        }
        if ui.small_button(lang.tr("保存截图", "Save PNG")).clicked() {
            action = ToolbarAction::SavePng;
        }

        ui.menu_button(lang.tr("导出 ▾", "Export ▾"), |ui| {
            if ui.button("Extended XYZ (.xyz)").clicked() {
                action = ToolbarAction::ExportXyz;
                ui.close();
            }
            if ui
                .button(lang.tr("热力学 CSV (.csv)", "Thermodynamics CSV (.csv)"))
                .clicked()
            {
                action = ToolbarAction::ExportCsv;
                ui.close();
            }
            if ui
                .button(lang.tr("汇总 JSON (.json)", "Summary JSON (.json)"))
                .clicked()
            {
                action = ToolbarAction::ExportJson;
                ui.close();
            }
        });

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let right_btn = if state.right_panel_open {
                lang.tr("隐藏右栏 ◨", "Hide Right ◨")
            } else {
                lang.tr("展开右栏 ◨", "Right ◨")
            };
            if ui.small_button(right_btn).clicked() {
                state.right_panel_open = !state.right_panel_open;
            }

            if ui
                .add(
                    egui::Button::new(
                        RichText::new(lang.toggle_label())
                            .strong()
                            .size(11.5)
                            .color(ACCENT_CYAN),
                    )
                    .fill(ACCENT_CYAN_DIM),
                )
                .on_hover_text(lang.tr(
                    "切换界面语言 (中文 / English)",
                    "Switch UI language (中文 / English)",
                ))
                .clicked()
            {
                state.lang = state.lang.toggle();
                action = ToolbarAction::LanguageToggled;
            }
        });
    });

    ui.separator();

    // Row 2: Interactive Tools, Brush Controls, Camera Presets
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(lang.tr("工具:", "Tool:"))
                .size(11.5)
                .color(TEXT_MUTED),
        );
        for tool in InteractiveTool::ALL {
            let active = state.active_tool == tool;
            let text = RichText::new(format!("[{}] {}", tool.shortcut(), tool_label(lang, tool)))
                .size(11.5)
                .color(if active { ACCENT_CYAN } else { TEXT_PRIMARY });
            if ui.selectable_label(active, text).clicked() {
                state.active_tool = tool;
            }
        }

        if state.active_tool.is_brush() {
            ui.separator();
            ui.label(
                RichText::new(lang.tr("半径", "Radius"))
                    .size(11.0)
                    .color(TEXT_SECONDARY),
            );
            ui.add(
                Slider::new(&mut state.brush_radius, 1.0..=100.0)
                    .clamping(egui::SliderClamping::Never),
            );
            if state.active_tool == InteractiveTool::Spawn {
                ui.label(
                    RichText::new(lang.tr("物种", "Species"))
                        .size(11.0)
                        .color(TEXT_SECONDARY),
                );
                let sp_name = state
                    .effective_config
                    .particles
                    .get(state.spawn_species_idx)
                    .map(|s| s.name.as_str())
                    .unwrap_or("default");
                ComboBox::from_id_salt("spawn_species_combo")
                    .selected_text(sp_name)
                    .width(90.0)
                    .show_ui(ui, |ui| {
                        for (idx, sp) in state.effective_config.particles.iter().enumerate() {
                            ui.selectable_value(&mut state.spawn_species_idx, idx, &sp.name);
                        }
                    });
            } else {
                ui.label(
                    RichText::new(lang.tr("强度", "Strength"))
                        .size(11.0)
                        .color(TEXT_SECONDARY),
                );
                ui.add(
                    Slider::new(&mut state.brush_strength, 1.0..=150.0)
                        .clamping(egui::SliderClamping::Never),
                );
            }
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button(lang.tr("自适应", "Fit")).clicked() {
                action = ToolbarAction::Camera(CameraAction::Fit);
            }
            if ui.small_button("YZ").clicked() {
                action = ToolbarAction::Camera(CameraAction::Yz);
            }
            if ui.small_button("XZ").clicked() {
                action = ToolbarAction::Camera(CameraAction::Xz);
            }
            if ui.small_button("XY").clicked() {
                action = ToolbarAction::Camera(CameraAction::Xy);
            }
            if ui.small_button(lang.tr("等轴", "Iso")).clicked() {
                action = ToolbarAction::Camera(CameraAction::Iso);
            }
            ui.label(
                RichText::new(lang.tr("视角:", "Camera:"))
                    .size(11.5)
                    .color(TEXT_MUTED),
            );

            if let Some((msg, is_err, ts)) = &state.status_message {
                if ts.elapsed().as_secs_f32() < 6.0 {
                    let (fg, bg) = if *is_err {
                        (ACCENT_ROSE, ACCENT_ROSE_DIM)
                    } else {
                        (ACCENT_AMBER, ACCENT_AMBER_DIM)
                    };
                    pill_badge(ui, msg, fg, bg);
                }
            }
        });
    });

    action
}
