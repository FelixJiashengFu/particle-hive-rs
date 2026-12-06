use egui::{DragValue, ProgressBar, RichText, ScrollArea, Ui};
use hive_core::AnnealStage;

use crate::app_state::StudioState;
use crate::ui::theme::{
    card_frame, pill_badge, section_header, ACCENT_AMBER, ACCENT_AMBER_DIM, ACCENT_CYAN,
    ACCENT_EMERALD, ACCENT_EMERALD_DIM, ACCENT_ROSE, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

/// Renders the multi-stage Annealing schedule editor and live progress indicator.
/// Returns `true` if the annealing schedule or enable toggle was modified.
pub fn show_annealing_tab(ui: &mut Ui, state: &mut StudioState, current_step: u64) -> bool {
    let mut changed = false;

    section_header(ui, "Temperature Annealing Schedule");

    ui.horizontal(|ui| {
        if ui
            .checkbox(&mut state.annealing_enabled, "Enable annealing schedule")
            .changed()
        {
            changed = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("+ Add Stage").clicked() {
                let idx = state.base_config.annealing.len() + 1;
                state.base_config.annealing.push(AnnealStage {
                    name: format!("Stage {idx}"),
                    duration_steps: 500,
                    start_target_v2: state.effective_config.simulation.target_velocity.max(1.0),
                    end_target_v2: 1.5,
                    strength: 3.0,
                    enabled: true,
                });
                state.annealing_enabled = true;
                changed = true;
            }
        });
    });

    // Live Annealing Status Banner
    let active_info = if state.annealing_enabled {
        state.effective_config.anneal_target_at_step(current_step)
    } else {
        None
    };

    card_frame(active_info.is_some()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let Some((target_v2, strength, stage_idx, frac)) = active_info {
            let stage_name = state
                .effective_config
                .annealing
                .get(stage_idx)
                .map(|s| s.name.as_str())
                .filter(|n| !n.is_empty())
                .unwrap_or("Stage");
            ui.horizontal(|ui| {
                pill_badge(ui, "ACTIVE", ACCENT_EMERALD, ACCENT_EMERALD_DIM);
                ui.label(
                    RichText::new(format!("#{}: {stage_name}", stage_idx + 1))
                        .strong()
                        .color(TEXT_PRIMARY),
                );
            });
            ui.label(
                RichText::new(format!(
                    "step {current_step}  |  target <v^2> = {target_v2:.3}  |  strength = {strength:.2}"
                ))
                .size(11.5)
                .monospace()
                .color(ACCENT_CYAN),
            );
            ui.add(
                ProgressBar::new(frac.clamp(0.0, 1.0))
                    .text(format!("{:.0}%", frac.clamp(0.0, 1.0) * 100.0))
                    .fill(ACCENT_CYAN),
            );
        } else {
            ui.horizontal(|ui| {
                pill_badge(ui, "IDLE", ACCENT_AMBER, ACCENT_AMBER_DIM);
                ui.label(
                    RichText::new(if state.base_config.annealing.is_empty() {
                        "No annealing stages defined"
                    } else {
                        "Schedule paused or disabled"
                    })
                    .size(11.5)
                    .color(TEXT_SECONDARY),
                );
            });
        }
    });

    ui.add_space(4.0);

    let mut remove_idx: Option<usize> = None;
    let active_idx = active_info.map(|(_, _, idx, _)| idx);

    ScrollArea::vertical()
        .id_salt("annealing_scroll")
        .show(ui, |ui| {
            for (idx, stage) in state.base_config.annealing.iter_mut().enumerate() {
                let is_curr = active_idx == Some(idx);
                card_frame(is_curr).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut stage.enabled, "").changed() {
                            changed = true;
                        }
                        ui.label(
                            RichText::new(format!("#{}", idx + 1))
                                .monospace()
                                .color(TEXT_MUTED),
                        );
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut stage.name)
                                    .desired_width(140.0)
                                    .hint_text("Stage name"),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button(RichText::new("Delete").color(ACCENT_ROSE))
                                .clicked()
                            {
                                remove_idx = Some(idx);
                            }
                        });
                    });

                    egui::Grid::new(format!("anneal_grid_{idx}"))
                        .num_columns(2)
                        .spacing([8.0, 4.0])
                        .show(ui, |ui| {
                            ui.label("Duration (steps):");
                            if ui
                                .add(
                                    DragValue::new(&mut stage.duration_steps)
                                        .speed(10.0)
                                        .range(1..=1_000_000),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                            ui.end_row();

                            ui.label("Start <v^2>:");
                            if ui
                                .add(
                                    DragValue::new(&mut stage.start_target_v2)
                                        .speed(0.05)
                                        .range(0.0..=500.0),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                            ui.end_row();

                            ui.label("End <v^2>:");
                            if ui
                                .add(
                                    DragValue::new(&mut stage.end_target_v2)
                                        .speed(0.05)
                                        .range(0.0..=500.0),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                            ui.end_row();

                            ui.label("Strength:");
                            if ui
                                .add(
                                    DragValue::new(&mut stage.strength)
                                        .speed(0.05)
                                        .range(0.0..=50.0),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                            ui.end_row();
                        });
                });
                ui.add_space(4.0);
            }
        });

    if let Some(idx) = remove_idx {
        state.base_config.annealing.remove(idx);
        changed = true;
    }

    if changed {
        state.recompute_effective();
    }
    changed
}
