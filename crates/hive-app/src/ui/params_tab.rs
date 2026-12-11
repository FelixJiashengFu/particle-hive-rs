use std::collections::BTreeMap;

use egui::{CollapsingHeader, DragValue, RichText, ScrollArea, Slider, Ui};
use hive_core::{BoundaryMode, IntegratorMode, ThermostatMode, MAX_PASSES_PER_FRAME};

use crate::app_state::StudioState;
use crate::ui::i18n::{boundary_label, integrator_label, thermostat_label, UiLang};
use crate::ui::math::{formula, formula_styled};
use crate::ui::theme::{
    amber, amber_dim, compact_button, labeled_combo_box, pill_badge, section_header, text_muted,
    text_primary, text_secondary,
};

/// Canonical force coefficients get their conventional printed symbols. The YAML key
/// remains in the tooltip. Unknown coefficients and user-defined labels stay literal.
fn force_symbol(key: &str) -> Option<&str> {
    Some(match key {
        "De" | "de" => "D_e",
        "r0" => "r_0",
        "re" => "r_e",
        "epsilon" => "ε",
        "sigma" => "σ",
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "kappa" => "κ",
        "lambda" => "λ",
        "lambda1" => "λ_1",
        "lambda2" => "λ_2",
        "lambda3" => "λ_3",
        "cosTheta0" => r"\mathrm{cos}(θ_0)",
        "fx" => "F_x",
        "fy" => "F_y",
        "fz" => "F_z",
        "ex" => "E_x",
        "ey" => "E_y",
        "ez" => "E_z",
        "bx" => "B_x",
        "by" => "B_y",
        "bz" => "B_z",
        "cutoff" => "r_c",
        key if key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() => key,
        _ => return None,
    })
}

fn override_badge_and_reset<T: PartialEq>(
    ui: &mut Ui,
    lang: UiLang,
    overridden: bool,
    reset_fn: impl FnOnce(),
) -> bool {
    let mut changed = false;
    if overridden {
        pill_badge(ui, "(*)", amber(), amber_dim());
        if compact_button(ui, lang.tr("重置", "Reset"))
            .on_hover_text(lang.tr("恢复 YAML 中的默认值", "Restore default value from YAML"))
            .clicked()
        {
            reset_fn();
            changed = true;
        }
    }
    let _ = std::marker::PhantomData::<T>;
    changed
}

/// Renders the Live Parameters tab and returns true if any simulation parameter override changed.
pub fn show_params_tab(ui: &mut Ui, state: &mut StudioState) -> bool {
    let mut changed = false;
    let lang = state.chrome.lang;

    ui.horizontal(|ui| {
        let count =
            state.sim.overrides.params.len() + usize::from(!state.sim.overrides.sim.is_empty());
        if count > 0 {
            let badge_txt = match lang {
                UiLang::Zh => format!("已修改 {count} 项"),
                UiLang::En => format!("{count} modified"),
                UiLang::Uk => format!("Змінено: {count}"),
            };
            pill_badge(ui, &badge_txt, amber(), amber_dim());
        } else {
            ui.label(
                RichText::new(lang.tr(
                    "所有参数均处于 YAML 默认值",
                    "All parameters at YAML defaults",
                ))
                .size(11.5)
                .color(text_muted()),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(
                    !state.sim.overrides.is_empty(),
                    egui::Button::new(lang.tr("恢复默认", "Reset All")),
                )
                .clicked()
            {
                state.reset_all_overrides();
                changed = true;
            }
        });
    });

    ScrollArea::vertical()
        .id_salt("params_scroll")
        .show(ui, |ui| {
            // 1. YAML !param Live Sliders
            let live_specs = state.sim.base_config.live_params.clone();
            if !live_specs.is_empty() {
                section_header(
                    ui,
                    lang.tr("YAML !param 实时滑块", "YAML !param Live Controls"),
                );
                for spec in &live_specs {
                    let is_ov = state.has_param_override(&spec.path);
                    let mut val = state.current_param_value(&spec.path, spec.default);

                    ui.horizontal(|ui| {
                        let color = if is_ov { amber() } else { text_primary() };
                        let default_symbol = spec.label.rsplit_once('.').and_then(|(kind, key)| {
                            spec.path
                                .ends_with(&format!(".{}", spec.label))
                                .then(|| force_symbol(key).map(|tex| (kind, tex)))
                                .flatten()
                        });
                        if let Some((kind, tex)) = default_symbol {
                            ui.label(RichText::new(kind).size(12.0).color(color));
                            formula_styled(ui, tex, 14.0, color).on_hover_text(&spec.path);
                        } else {
                            ui.label(RichText::new(&spec.label).size(12.0).color(color))
                                .on_hover_text(&spec.path);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if override_badge_and_reset::<f32>(ui, lang, is_ov, || {
                                state.clear_param_override(&spec.path);
                            }) {
                                changed = true;
                            }
                            let def_txt = match lang {
                                UiLang::Zh => format!("默认 {:.3}", spec.default),
                                UiLang::En => format!("def {:.3}", spec.default),
                                UiLang::Uk => format!("тип. {:.3}", spec.default),
                            };
                            ui.label(
                                RichText::new(def_txt)
                                    .size(10.0)
                                    .monospace()
                                    .color(text_muted()),
                            );
                        });
                    });

                    if ui
                        .add(
                            Slider::new(&mut val, spec.min..=spec.max)
                                .step_by(((spec.max - spec.min) / 400.0).max(1e-5) as f64)
                                .clamping(egui::SliderClamping::Never),
                        )
                        .changed()
                        && state.set_param_override(&spec.path, val)
                    {
                        changed = true;
                    }
                }
            }

            // 2. Simulation Integrator, Thermostat, Boundary & Core Settings
            section_header(ui, lang.tr("模拟控制与积分器", "Simulation & Integrator"));
            let base_sim = &state.sim.base_config.simulation;
            let eff_sim = &state.sim.effective_config.simulation;

            // dT
            {
                let is_ov = state.sim.overrides.sim.dt.is_some();
                let mut val = eff_sim.dt;
                ui.horizontal(|ui| {
                    ui.label(lang.tr("时间步长", "Time step"));
                    formula(ui, "Δt");
                    ui.add(
                        DragValue::new(&mut val)
                            .speed(0.0001)
                            .range(1e-5..=0.1)
                            .max_decimals(5),
                    );
                    if (val - eff_sim.dt).abs() > 1e-7 {
                        state.sim.overrides.sim.dt = Some(val);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, lang, is_ov, || {
                        state.sim.overrides.sim.dt = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // Passes per frame
            {
                let is_ov = state.sim.overrides.sim.passes_per_frame.is_some();
                let mut val = eff_sim.passes_per_frame;
                ui.horizontal(|ui| {
                    ui.label(lang.tr("每帧步数", "Passes/frame"));
                    if ui
                        .add(Slider::new(&mut val, 1..=MAX_PASSES_PER_FRAME))
                        .changed()
                    {
                        state.sim.overrides.sim.passes_per_frame = Some(val);
                        changed = true;
                    }
                    if override_badge_and_reset::<u32>(ui, lang, is_ov, || {
                        state.sim.overrides.sim.passes_per_frame = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // Target velocity & strength
            {
                let is_ov = state.sim.overrides.sim.target_velocity.is_some();
                let mut val = eff_sim.target_velocity;
                let max_v2 = (base_sim.target_velocity.abs() * 4.0).max(20.0);
                ui.horizontal(|ui| {
                    ui.label(lang.tr("目标均方速度", "Target mean squared speed"));
                    formula(ui, "⟨v^2⟩");
                    if ui
                        .add(
                            Slider::new(&mut val, 0.0..=max_v2)
                                .clamping(egui::SliderClamping::Never),
                        )
                        .changed()
                    {
                        state.sim.overrides.sim.target_velocity = Some(val);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, lang, is_ov, || {
                        state.sim.overrides.sim.target_velocity = None;
                    }) {
                        changed = true;
                    }
                });
            }
            {
                let is_ov = state.sim.overrides.sim.target_velocity_strength.is_some();
                let mut val = eff_sim.target_velocity_strength;
                ui.horizontal(|ui| {
                    ui.label(lang.tr("控温耦合强度", "Thermo coupling"));
                    if ui
                        .add(
                            Slider::new(&mut val, 0.0..=15.0).clamping(egui::SliderClamping::Never),
                        )
                        .changed()
                    {
                        state.sim.overrides.sim.target_velocity_strength = Some(val);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, lang, is_ov, || {
                        state.sim.overrides.sim.target_velocity_strength = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // Max velocity & Max force
            {
                let is_ov = state.sim.overrides.sim.max_velocity.is_some();
                let mut val = eff_sim.max_velocity;
                ui.horizontal(|ui| {
                    ui.label(lang.tr("最大速度", "maxVelocity"));
                    if ui
                        .add(DragValue::new(&mut val).speed(0.1).range(0.1..=500.0))
                        .changed()
                    {
                        state.sim.overrides.sim.max_velocity = Some(val);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, lang, is_ov, || {
                        state.sim.overrides.sim.max_velocity = None;
                    }) {
                        changed = true;
                    }
                });
            }
            {
                let is_ov = state.sim.overrides.sim.max_force.is_some();
                let mut val = eff_sim.max_force;
                ui.horizontal(|ui| {
                    ui.label(lang.tr("最大受力", "maxForce"));
                    if ui
                        .add(
                            DragValue::new(&mut val)
                                .speed(50.0)
                                .range(1.0..=1_000_000.0),
                        )
                        .changed()
                    {
                        state.sim.overrides.sim.max_force = Some(val);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, lang, is_ov, || {
                        state.sim.overrides.sim.max_force = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // Boundary ComboBox
            {
                let is_ov = state.sim.overrides.sim.boundary.is_some();
                let mut val = eff_sim.boundary;
                ui.horizontal(|ui| {
                    labeled_combo_box(
                        ui,
                        lang.tr("边界条件", "Boundary"),
                        "sim_boundary",
                        boundary_label(lang, val),
                        None,
                        |ui| {
                            for mode in [
                                BoundaryMode::Periodic,
                                BoundaryMode::SoftWall,
                                BoundaryMode::Reflect,
                            ] {
                                if ui
                                    .selectable_value(&mut val, mode, boundary_label(lang, mode))
                                    .changed()
                                {
                                    state.sim.overrides.sim.boundary = Some(val);
                                    changed = true;
                                }
                            }
                        },
                    );
                    if override_badge_and_reset::<BoundaryMode>(ui, lang, is_ov, || {
                        state.sim.overrides.sim.boundary = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // Integrator ComboBox
            {
                let is_ov = state.sim.overrides.sim.integrator.is_some();
                let mut val = eff_sim.integrator;
                ui.horizontal(|ui| {
                    labeled_combo_box(
                        ui,
                        lang.tr("积分器", "Integrator"),
                        "sim_integrator",
                        integrator_label(lang, val),
                        None,
                        |ui| {
                            for mode in [
                                IntegratorMode::VelocityVerlet,
                                IntegratorMode::Langevin,
                                IntegratorMode::Minimize,
                            ] {
                                if ui
                                    .selectable_value(&mut val, mode, integrator_label(lang, mode))
                                    .changed()
                                {
                                    state.sim.overrides.sim.integrator = Some(val);
                                    changed = true;
                                }
                            }
                        },
                    );
                    if override_badge_and_reset::<IntegratorMode>(ui, lang, is_ov, || {
                        state.sim.overrides.sim.integrator = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // Thermostat ComboBox
            {
                let is_ov = state.sim.overrides.sim.thermostat.is_some();
                let mut val = eff_sim.thermostat;
                ui.horizontal(|ui| {
                    labeled_combo_box(
                        ui,
                        lang.tr("控温器", "Thermostat"),
                        "sim_thermostat",
                        thermostat_label(lang, val),
                        None,
                        |ui| {
                            for mode in [
                                ThermostatMode::None,
                                ThermostatMode::Berendsen,
                                ThermostatMode::Langevin,
                                ThermostatMode::NoseHoover,
                            ] {
                                if ui
                                    .selectable_value(&mut val, mode, thermostat_label(lang, mode))
                                    .changed()
                                {
                                    state.sim.overrides.sim.thermostat = Some(val);
                                    changed = true;
                                }
                            }
                        },
                    );
                    if override_badge_and_reset::<ThermostatMode>(ui, lang, is_ov, || {
                        state.sim.overrides.sim.thermostat = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // Langevin gamma
            {
                let is_ov = state.sim.overrides.sim.langevin_gamma.is_some();
                let mut val = eff_sim.langevin_gamma;
                ui.horizontal(|ui| {
                    ui.label(lang.tr("阻尼系数", "Langevin friction"));
                    formula(ui, "γ");
                    if ui
                        .add(
                            Slider::new(&mut val, 0.0..=10.0).clamping(egui::SliderClamping::Never),
                        )
                        .changed()
                    {
                        state.sim.overrides.sim.langevin_gamma = Some(val);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, lang, is_ov, || {
                        state.sim.overrides.sim.langevin_gamma = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // SoftWall params if relevant
            if eff_sim.boundary == BoundaryMode::SoftWall {
                let is_ov_s = state.sim.overrides.sim.wall_sigma.is_some();
                let mut ws = eff_sim.wall_sigma;
                ui.horizontal(|ui| {
                    ui.label(lang.tr("墙排斥尺度", "Wall length scale"));
                    formula(ui, "σ");
                    if ui
                        .add(DragValue::new(&mut ws).speed(0.05).range(0.1..=50.0))
                        .changed()
                    {
                        state.sim.overrides.sim.wall_sigma = Some(ws);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, lang, is_ov_s, || {
                        state.sim.overrides.sim.wall_sigma = None;
                    }) {
                        changed = true;
                    }
                });

                let is_ov_e = state.sim.overrides.sim.wall_epsilon.is_some();
                let mut we = eff_sim.wall_epsilon;
                ui.horizontal(|ui| {
                    ui.label(lang.tr("墙排斥强度", "Wall energy scale"));
                    formula(ui, "ε");
                    if ui
                        .add(
                            DragValue::new(&mut we)
                                .speed(0.0001)
                                .range(0.0..=10.0)
                                .max_decimals(5),
                        )
                        .changed()
                    {
                        state.sim.overrides.sim.wall_epsilon = Some(we);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, lang, is_ov_e, || {
                        state.sim.overrides.sim.wall_epsilon = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // 3. All Pairwise / Three-body / Individual Force Params grouped cleanly
            let editable =
                super::param_metadata::list_editable_force_params(&state.sim.base_config);
            if !editable.is_empty() {
                section_header(ui, lang.tr("力场相互作用参数", "Force-Field Parameters"));
                let mut grouped: BTreeMap<String, Vec<super::param_metadata::EditableForceParam>> =
                    BTreeMap::new();
                for item in editable {
                    grouped.entry(item.group.clone()).or_default().push(item);
                }

                for (group, items) in grouped {
                    let any_overridden = items.iter().any(|it| state.has_param_override(&it.path));
                    let header_title = if any_overridden {
                        format!("{group} (*)")
                    } else {
                        group.clone()
                    };
                    CollapsingHeader::new(RichText::new(header_title).color(if any_overridden {
                        amber()
                    } else {
                        text_primary()
                    }))
                    .id_salt(format!("fg_{group}"))
                    .default_open(any_overridden)
                    .show(ui, |ui| {
                        for item in items {
                            let is_ov = state.has_param_override(&item.path);
                            let mut val = state.current_param_value(&item.path, item.value);
                            ui.horizontal(|ui| {
                                let color = if is_ov { amber() } else { text_secondary() };
                                if let Some(symbol) = force_symbol(&item.label) {
                                    formula_styled(ui, symbol, 14.0, color)
                                        .on_hover_text(&item.path);
                                } else {
                                    ui.label(RichText::new(&item.label).size(11.5).color(color))
                                        .on_hover_text(&item.path);
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if override_badge_and_reset::<f32>(ui, lang, is_ov, || {
                                            state.clear_param_override(&item.path);
                                        }) {
                                            changed = true;
                                        }
                                    },
                                );
                            });
                            if ui
                                .add(
                                    Slider::new(&mut val, item.min..=item.max)
                                        .clamping(egui::SliderClamping::Never),
                                )
                                .changed()
                                && state.set_param_override(&item.path, val)
                            {
                                changed = true;
                            }
                        }
                    });
                }
            }
        });

    if changed {
        state.recompute_effective();
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use hive_core::builtin_presets;

    #[test]
    fn params_combo_boxes_link_accesskit_labels() {
        let preset = &builtin_presets()[0];
        let mut state =
            StudioState::from_yaml(preset.yaml, None, None, 1, UiLang::En).expect("preset");
        let ctx = egui::Context::default();
        ctx.enable_accesskit();

        let mut out = ctx.run_ui(Default::default(), |ui| {
            let _ = show_params_tab(ui, &mut state);
        });
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("accesskit update");

        let combo_labels: Vec<String> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::Role::ComboBox)
            .filter_map(|(_, n)| {
                n.labelled_by().iter().find_map(|id| {
                    update
                        .nodes
                        .iter()
                        .find(|(nid, _)| nid == id)
                        .and_then(|(_, l)| l.value().or_else(|| l.label()))
                        .map(ToOwned::to_owned)
                })
            })
            .collect();

        for expected in ["Boundary", "Integrator", "Thermostat"] {
            assert!(
                combo_labels.iter().any(|l| l == expected),
                "missing labelled_by `{expected}` in {combo_labels:?}"
            );
        }
    }
}
