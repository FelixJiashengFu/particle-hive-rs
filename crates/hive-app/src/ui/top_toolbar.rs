use egui::{ComboBox, RichText, Slider, Ui};
use hive_core::{builtin_presets, PresetInfo};

use crate::app_state::{InteractiveTool, StudioState};
use crate::ui::theme::{
    pill_badge, ACCENT_AMBER, ACCENT_AMBER_DIM, ACCENT_CYAN, ACCENT_EMERALD, ACCENT_EMERALD_DIM,
    ACCENT_ROSE, ACCENT_ROSE_DIM, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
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

    // Row 1: Playback, Telemetry, Preset Dropdown, File & Export
    ui.horizontal_wrapped(|ui| {
        let left_btn = if state.left_panel_open {
            "◧ Hide Left"
        } else {
            "◧ Left"
        };
        if ui.small_button(left_btn).clicked() {
            state.left_panel_open = !state.left_panel_open;
        }

        ui.separator();

        // Play/Pause, Step, Reset
        let play_text = if state.paused {
            RichText::new("▶ Play (Space)")
                .strong()
                .color(ACCENT_EMERALD)
        } else {
            RichText::new("⏸ Pause (Space)")
                .strong()
                .color(ACCENT_AMBER)
        };
        if ui.button(play_text).clicked() {
            state.paused = !state.paused;
        }
        if ui
            .button("⏭ Step (.)")
            .on_hover_text("Advance simulation by 1 pass")
            .clicked()
        {
            action = ToolbarAction::StepOnce;
        }
        if ui
            .button("↺ Reset (R)")
            .on_hover_text("Re-initialize particles and reset step/analytics")
            .clicked()
        {
            action = ToolbarAction::ResetSim;
        }

        // Passes/frame slider
        let mut passes = state.effective_config.simulation.passes_per_frame;
        ui.label(RichText::new("Passes").size(11.5).color(TEXT_SECONDARY));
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
            ("PAUSED", ACCENT_ROSE, ACCENT_ROSE_DIM)
        } else {
            ("RUNNING", ACCENT_EMERALD, ACCENT_EMERALD_DIM)
        };
        pill_badge(ui, status_badge.0, status_badge.1, status_badge.2);

        ui.label(
            RichText::new(format!(
                "{:>5.1} FPS | {:>6.0} sim/s | N={} | step={} | t={:.3}",
                state.fps_smoothed, state.sims_per_sec, particle_count, step, sim_time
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
            .map(|p| p.name)
            .unwrap_or("Custom YAML");

        ComboBox::from_id_salt("toolbar_preset_combo")
            .selected_text(current_preset_label)
            .width(190.0)
            .show_ui(ui, |ui| {
                for p in builtin_presets() {
                    let selected = state.active_preset_id.as_deref() == Some(p.id);
                    if ui.selectable_label(selected, p.name).clicked() {
                        action = ToolbarAction::SelectPreset(p);
                    }
                }
            });

        // File & Export buttons
        if ui.small_button("Open YAML").clicked() {
            action = ToolbarAction::OpenYaml;
        }
        if ui.small_button("Save YAML").clicked() {
            action = ToolbarAction::SaveYaml;
        }
        if ui.small_button("Save PNG").clicked() {
            action = ToolbarAction::SavePng;
        }

        ui.menu_button("Export ▾", |ui| {
            if ui.button("Extended XYZ (.xyz)").clicked() {
                action = ToolbarAction::ExportXyz;
                ui.close();
            }
            if ui.button("Thermodynamics CSV (.csv)").clicked() {
                action = ToolbarAction::ExportCsv;
                ui.close();
            }
            if ui.button("Summary JSON (.json)").clicked() {
                action = ToolbarAction::ExportJson;
                ui.close();
            }
        });

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let right_btn = if state.right_panel_open {
                "Hide Right ◨"
            } else {
                "Right ◨"
            };
            if ui.small_button(right_btn).clicked() {
                state.right_panel_open = !state.right_panel_open;
            }
        });
    });

    ui.separator();

    // Row 2: Interactive Tools, Brush Controls, Camera Presets
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Tool:").size(11.5).color(TEXT_MUTED));
        for tool in InteractiveTool::ALL {
            let active = state.active_tool == tool;
            let text = RichText::new(format!("[{}] {}", tool.shortcut(), tool.label()))
                .size(11.5)
                .color(if active { ACCENT_CYAN } else { TEXT_PRIMARY });
            if ui.selectable_label(active, text).clicked() {
                state.active_tool = tool;
            }
        }

        if state.active_tool.is_brush() {
            ui.separator();
            ui.label(RichText::new("Radius").size(11.0).color(TEXT_SECONDARY));
            ui.add(
                Slider::new(&mut state.brush_radius, 1.0..=100.0)
                    .clamping(egui::SliderClamping::Never),
            );
            if state.active_tool == InteractiveTool::Spawn {
                ui.label(RichText::new("Species").size(11.0).color(TEXT_SECONDARY));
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
                ui.label(RichText::new("Strength").size(11.0).color(TEXT_SECONDARY));
                ui.add(
                    Slider::new(&mut state.brush_strength, 1.0..=150.0)
                        .clamping(egui::SliderClamping::Never),
                );
            }
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("Fit").clicked() {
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
            if ui.small_button("Iso").clicked() {
                action = ToolbarAction::Camera(CameraAction::Iso);
            }
            ui.label(RichText::new("Camera:").size(11.5).color(TEXT_MUTED));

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
