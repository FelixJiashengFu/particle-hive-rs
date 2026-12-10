use egui::{DragValue, ProgressBar, RichText, ScrollArea, Ui};
use hive_core::AnnealStage;

use crate::app_state::StudioState;
use crate::ui::glass;
use crate::ui::i18n::UiLang;
use crate::ui::theme::{
    accent, amber, amber_dim, card_frame, compact_button, emerald, emerald_dim, pill_badge, rose,
    section_header, text_muted, text_primary, text_secondary,
};

/// Renders the multi-stage Annealing schedule editor and live progress indicator.
/// Returns `true` if the annealing schedule or enable toggle was modified.
pub fn show_annealing_tab(ui: &mut Ui, state: &mut StudioState, current_step: u64) -> bool {
    let mut changed = false;
    let lang = state.chrome.lang;

    section_header(
        ui,
        lang.tr("退火控温调度", "Temperature Annealing Schedule"),
    );

    ui.horizontal(|ui| {
        if ui
            .checkbox(
                &mut state.sim.annealing_enabled,
                lang.tr("启用退火调度", "Enable annealing schedule"),
            )
            .changed()
        {
            changed = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(lang.tr("+ 新增阶段", "+ Add Stage")).clicked() {
                let idx = state.sim.base_config.annealing.len() + 1;
                state.sim.base_config.annealing.push(AnnealStage {
                    name: match lang {
                        UiLang::Zh => format!("阶段 {idx}"),
                        UiLang::En => format!("Stage {idx}"),
                        UiLang::Uk => format!("Етап {idx}"),
                    },
                    duration_steps: 500,
                    start_target_v2: state
                        .sim
                        .effective_config
                        .simulation
                        .target_velocity
                        .max(1.0),
                    end_target_v2: 1.5,
                    strength: 3.0,
                    enabled: true,
                });
                state.sim.annealing_enabled = true;
                changed = true;
            }
        });
    });

    // Live Annealing Status Banner
    let active_info = if state.sim.annealing_enabled {
        state
            .sim
            .effective_config
            .anneal_target_at_step(current_step)
    } else {
        None
    };

    card_frame(active_info.is_some()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let Some((target_v2, strength, stage_idx, frac)) = active_info {
            let stage_name = state
                .sim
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
                UiLang::Uk => format!(
                    "Крок {current_step}  |  цільове ⟨v²⟩ = {target_v2:.3}  |  інтенсивність = {strength:.2}"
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
                    RichText::new(if state.sim.base_config.annealing.is_empty() {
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
            for (idx, stage) in state.sim.base_config.annealing.iter_mut().enumerate() {
                let is_curr = active_idx == Some(idx);
                card_frame(is_curr).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let stage_label = annealing_stage_checkbox_label(lang, idx, &stage.name);
                        let cb = ui.checkbox(&mut stage.enabled, "");
                        glass::a11y_selected(&cb, egui::Role::CheckBox, stage.enabled, stage_label);
                        if cb.changed() {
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
                                changed = true;
                            }
                            ui.end_row();
                        });
                });
                ui.add_space(4.0);
            }
        });

    if let Some(idx) = remove_idx {
        state.sim.base_config.annealing.remove(idx);
        changed = true;
    }

    if changed {
        state.recompute_effective();
    }
    changed
}

fn annealing_stage_checkbox_label(lang: UiLang, idx: usize, name: &str) -> String {
    let n = idx + 1;
    let trimmed = name.trim();
    match lang {
        UiLang::Zh => {
            if trimmed.is_empty() {
                format!("启用退火阶段 #{n}")
            } else {
                format!("启用退火阶段 #{n}: {trimmed}")
            }
        }
        UiLang::En => {
            if trimmed.is_empty() {
                format!("Enable annealing stage #{n}")
            } else {
                format!("Enable annealing stage #{n}: {trimmed}")
            }
        }
        UiLang::Uk => {
            if trimmed.is_empty() {
                format!("Увімкнути етап відпалу №{n}")
            } else {
                format!("Увімкнути етап відпалу №{n}: {trimmed}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hive_core::builtin_presets;

    #[test]
    fn annealing_stage_checkbox_emits_localized_accesskit_label() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let preset = &builtin_presets()[0];
        let mut state =
            StudioState::from_yaml(preset.yaml, Some(preset.id.into()), None, 1, UiLang::En)
                .unwrap();
        state.sim.base_config.annealing = vec![
            AnnealStage {
                name: "Cool down".into(),
                duration_steps: 500,
                start_target_v2: 4.0,
                end_target_v2: 1.0,
                strength: 2.0,
                enabled: true,
            },
            AnnealStage {
                name: String::new(),
                duration_steps: 200,
                start_target_v2: 1.0,
                end_target_v2: 0.5,
                strength: 1.0,
                enabled: false,
            },
        ];
        state.recompute_effective();

        let mut out = ctx.run_ui(Default::default(), |ui| {
            let _ = show_annealing_tab(ui, &mut state, 0);
        });
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("accesskit update");

        let (_, cb1) = update
            .nodes
            .iter()
            .find(|(_, n)| {
                n.role() == egui::Role::CheckBox
                    && n.label() == Some("Enable annealing stage #1: Cool down")
            })
            .expect("missing labeled checkbox for stage #1");
        assert_eq!(cb1.toggled(), Some(egui::accesskit::Toggled::True));

        let (_, cb2) = update
            .nodes
            .iter()
            .find(|(_, n)| {
                n.role() == egui::Role::CheckBox && n.label() == Some("Enable annealing stage #2")
            })
            .expect("missing labeled checkbox for unnamed stage #2");
        assert_eq!(cb2.toggled(), Some(egui::accesskit::Toggled::False));

        // Verify Chinese localization as well.
        state.chrome.lang = UiLang::Zh;
        let mut zh_out = ctx.run_ui(Default::default(), |ui| {
            let _ = show_annealing_tab(ui, &mut state, 0);
        });
        zh_out.textures_delta.clear();
        let zh_update = zh_out
            .platform_output
            .accesskit_update
            .expect("zh accesskit update");
        assert!(zh_update.nodes.iter().any(|(_, n)| {
            n.role() == egui::Role::CheckBox
                && n.label() == Some("启用退火阶段 #1: Cool down")
                && n.toggled() == Some(egui::accesskit::Toggled::True)
        }));
    }
}
