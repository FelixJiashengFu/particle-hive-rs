use egui::{DragValue, ProgressBar, RichText, ScrollArea, Ui};
use hive_core::AnnealStage;

use crate::app_state::StudioState;
use crate::ui::i18n::UiLang;
use crate::ui::theme::{
    accent, amber, amber_dim, card_frame, compact_button, emerald, emerald_dim, pill_badge, rose,
    section_header, text_muted, text_primary, text_secondary,
};

/// Renders the multi-stage Annealing schedule editor and live progress indicator.
/// Returns `true` if the annealing schedule or enable toggle was modified.
pub fn show_annealing_tab(ui: &mut Ui, state: &mut StudioState, current_step: u64) -> bool {
    let mut changed = false;
    let lang = state.lang;

    section_header(
        ui,
        lang.tr("退火控温调度", "Temperature Annealing Schedule"),
    );

    let mut stages = state.base_config.annealing.clone();
    let mut stages_changed = false;

    ui.horizontal(|ui| {
        if ui
            .checkbox(
                &mut state.annealing_enabled,
                lang.tr("启用退火调度", "Enable annealing schedule"),
            )
            .changed()
        {
            changed = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(lang.tr("+ 新增阶段", "+ Add Stage")).clicked() {
                let idx = stages.len() + 1;
                stages.push(AnnealStage {
                    name: match lang {
                        UiLang::Zh => format!("阶段 {idx}"),
                        UiLang::En => format!("Stage {idx}"),
                    },
                    duration_steps: 500,
                    start_target_v2: state.effective_config.simulation.target_velocity.max(1.0),
                    end_target_v2: 1.5,
                    strength: 3.0,
                    enabled: true,
                });
                state.annealing_enabled = true;
                stages_changed = true;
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
                .unwrap_or(lang.tr("阶段", "Stage"));
            ui.horizontal(|ui| {
                pill_badge(
                    ui,
                    lang.tr("进行中", "ACTIVE"),
                    emerald(),
                    emerald_dim(),
                );
                ui.label(
                    RichText::new(format!("#{}: {stage_name}", stage_idx + 1))
                        .strong()
                        .color(text_primary()),
                );
            });
            let info_text = match lang {
                UiLang::Zh => format!(
                    "步数 {current_step}  |  目标 <v^2> = {target_v2:.3}  |  强度 = {strength:.2}"
                ),
                UiLang::En => format!(
                    "step {current_step}  |  target <v^2> = {target_v2:.3}  |  strength = {strength:.2}"
                ),
            };
            ui.label(
                RichText::new(info_text)
                    .size(11.5)
                    .monospace()
                    .color(accent()),
            );
            ui.add(
                ProgressBar::new(frac.clamp(0.0, 1.0))
                    .text(format!("{:.0}%", frac.clamp(0.0, 1.0) * 100.0))
                    .fill(accent()),
            );
        } else {
            ui.horizontal(|ui| {
                pill_badge(
                    ui,
                    lang.tr("空闲", "IDLE"),
                    amber(),
                    amber_dim(),
                );
                ui.label(
                    RichText::new(if stages.is_empty() {
                        lang.tr("未定义退火阶段", "No annealing stages defined")
                    } else {
                        lang.tr("退火调度已暂停或关闭", "Schedule paused or disabled")
                    })
                    .size(11.5)
                    .color(text_secondary()),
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
            for (idx, stage) in stages.iter_mut().enumerate() {
                let is_curr = active_idx == Some(idx);
                card_frame(is_curr).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut stage.enabled, "").changed() {
                            stages_changed = true;
                            changed = true;
                        }
                        ui.label(
                            RichText::new(format!("#{}", idx + 1))
                                .monospace()
                                .color(text_muted()),
                        );
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut stage.name)
                                    .desired_width(140.0)
                                    .hint_text(lang.tr("阶段名称", "Stage name")),
                            )
                            .changed()
                        {
                            stages_changed = true;
                            changed = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if compact_button(
                                ui,
                                RichText::new(lang.tr("删除", "Delete")).color(rose()),
                            )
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
                            ui.label(lang.tr("持续步数:", "Duration (steps):"));
                            if ui
                                .add(
                                    DragValue::new(&mut stage.duration_steps)
                                        .speed(10.0)
                                        .range(1..=1_000_000),
                                )
                                .changed()
                            {
                                stages_changed = true;
                                changed = true;
                            }
                            ui.end_row();

                            ui.label(lang.tr("起始 <v^2>:", "Start <v^2>:"));
                            if ui
                                .add(
                                    DragValue::new(&mut stage.start_target_v2)
                                        .speed(0.05)
                                        .range(0.0..=500.0),
                                )
                                .changed()
                            {
                                stages_changed = true;
                                changed = true;
                            }
                            ui.end_row();

                            ui.label(lang.tr("终止 <v^2>:", "End <v^2>:"));
                            if ui
                                .add(
                                    DragValue::new(&mut stage.end_target_v2)
                                        .speed(0.05)
                                        .range(0.0..=500.0),
                                )
                                .changed()
                            {
                                stages_changed = true;
                                changed = true;
                            }
                            ui.end_row();

                            ui.label(lang.tr("耦合强度:", "Strength:"));
                            if ui
                                .add(
                                    DragValue::new(&mut stage.strength)
                                        .speed(0.05)
                                        .range(0.0..=50.0),
                                )
                                .changed()
                            {
                                stages_changed = true;
                                changed = true;
                            }
                            ui.end_row();
                        });
                });
                ui.add_space(4.0);
            }
        });

    if let Some(idx) = remove_idx {
        stages.remove(idx);
        stages_changed = true;
        changed = true;
    }

    if stages_changed {
        if !state.update_annealing_stages(stages) {
            changed = false;
        }
    } else if changed {
        state.recompute_effective();
    }
    changed
}
