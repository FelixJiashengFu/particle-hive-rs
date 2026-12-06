use std::collections::BTreeMap;

use egui::{CollapsingHeader, ComboBox, DragValue, RichText, ScrollArea, Slider, Ui};
use hive_core::{BoundaryMode, IntegratorMode, ThermostatMode};

use crate::app_state::StudioState;
use crate::ui::theme::{
    pill_badge, section_header, ACCENT_AMBER, ACCENT_AMBER_DIM, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};

fn override_badge_and_reset<T: PartialEq>(
    ui: &mut Ui,
    overridden: bool,
    reset_fn: impl FnOnce(),
) -> bool {
    let mut changed = false;
    if overridden {
        pill_badge(ui, "(*)", ACCENT_AMBER, ACCENT_AMBER_DIM);
        if ui
            .small_button("Reset")
            .on_hover_text("Restore default value from YAML")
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

    ui.horizontal(|ui| {
        let count = state.overrides.params.len() + usize::from(!state.overrides.sim.is_empty());
        if count > 0 {
            pill_badge(
                ui,
                &format!("{count} modified"),
                ACCENT_AMBER,
                ACCENT_AMBER_DIM,
            );
        } else {
            ui.label(
                RichText::new("All parameters at YAML defaults")
                    .size(11.5)
                    .color(TEXT_MUTED),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(!state.overrides.is_empty(), egui::Button::new("Reset All"))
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
            let live_specs = state.base_config.live_params.clone();
            if !live_specs.is_empty() {
                section_header(ui, "YAML !param Live Controls");
                for spec in &live_specs {
                    let is_ov = state.has_param_override(&spec.path);
                    let mut val = state.current_param_value(&spec.path, spec.default);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&spec.label).size(12.0).color(if is_ov {
                            ACCENT_AMBER
                        } else {
                            TEXT_PRIMARY
                        }));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if override_badge_and_reset::<f32>(ui, is_ov, || {
                                state.clear_param_override(&spec.path);
                            }) {
                                changed = true;
                            }
                            ui.label(
                                RichText::new(format!("def {:.3}", spec.default))
                                    .size(10.0)
                                    .monospace()
                                    .color(TEXT_MUTED),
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
            section_header(ui, "Simulation & Integrator");
            let base_sim = &state.base_config.simulation;
            let eff_sim = &state.effective_config.simulation;

            // dT
            {
                let is_ov = state.overrides.sim.dt.is_some();
                let mut val = eff_sim.dt;
                ui.horizontal(|ui| {
                    ui.label("Time step dT");
                    ui.add(
                        DragValue::new(&mut val)
                            .speed(0.0001)
                            .range(1e-5..=0.1)
                            .max_decimals(5),
                    );
                    if (val - eff_sim.dt).abs() > 1e-7 {
                        state.overrides.sim.dt = Some(val);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, is_ov, || {
                        state.overrides.sim.dt = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // Passes per frame
            {
                let is_ov = state.overrides.sim.passes_per_frame.is_some();
                let mut val = eff_sim.passes_per_frame;
                ui.horizontal(|ui| {
                    ui.label("Passes/frame");
                    if ui.add(Slider::new(&mut val, 1..=200)).changed() {
                        state.overrides.sim.passes_per_frame = Some(val);
                        changed = true;
                    }
                    if override_badge_and_reset::<u32>(ui, is_ov, || {
                        state.overrides.sim.passes_per_frame = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // Target velocity & strength
            {
                let is_ov = state.overrides.sim.target_velocity.is_some();
                let mut val = eff_sim.target_velocity;
                let max_v2 = (base_sim.target_velocity.abs() * 4.0).max(20.0);
                ui.horizontal(|ui| {
                    ui.label("Target <v^2>");
                    if ui
                        .add(
                            Slider::new(&mut val, 0.0..=max_v2)
                                .clamping(egui::SliderClamping::Never),
                        )
                        .changed()
                    {
                        state.overrides.sim.target_velocity = Some(val);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, is_ov, || {
                        state.overrides.sim.target_velocity = None;
                    }) {
                        changed = true;
                    }
                });
            }
            {
                let is_ov = state.overrides.sim.target_velocity_strength.is_some();
                let mut val = eff_sim.target_velocity_strength;
                ui.horizontal(|ui| {
                    ui.label("Thermo coupling");
                    if ui
                        .add(
                            Slider::new(&mut val, 0.0..=15.0).clamping(egui::SliderClamping::Never),
                        )
                        .changed()
                    {
                        state.overrides.sim.target_velocity_strength = Some(val);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, is_ov, || {
                        state.overrides.sim.target_velocity_strength = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // Max velocity & Max force
            {
                let is_ov = state.overrides.sim.max_velocity.is_some();
                let mut val = eff_sim.max_velocity;
                ui.horizontal(|ui| {
                    ui.label("maxVelocity");
                    if ui
                        .add(DragValue::new(&mut val).speed(0.1).range(0.1..=500.0))
                        .changed()
                    {
                        state.overrides.sim.max_velocity = Some(val);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, is_ov, || {
                        state.overrides.sim.max_velocity = None;
                    }) {
                        changed = true;
                    }
                });
            }
            {
                let is_ov = state.overrides.sim.max_force.is_some();
                let mut val = eff_sim.max_force;
                ui.horizontal(|ui| {
                    ui.label("maxForce");
                    if ui
                        .add(
                            DragValue::new(&mut val)
                                .speed(50.0)
                                .range(1.0..=1_000_000.0),
                        )
                        .changed()
                    {
                        state.overrides.sim.max_force = Some(val);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, is_ov, || {
                        state.overrides.sim.max_force = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // Boundary ComboBox
            {
                let is_ov = state.overrides.sim.boundary.is_some();
                let mut val = eff_sim.boundary;
                ui.horizontal(|ui| {
                    ui.label("Boundary");
                    ComboBox::from_id_salt("sim_boundary")
                        .selected_text(val.label())
                        .show_ui(ui, |ui| {
                            for mode in [
                                BoundaryMode::Periodic,
                                BoundaryMode::SoftWall,
                                BoundaryMode::Reflect,
                            ] {
                                if ui.selectable_value(&mut val, mode, mode.label()).changed() {
                                    state.overrides.sim.boundary = Some(val);
                                    changed = true;
                                }
                            }
                        });
                    if override_badge_and_reset::<BoundaryMode>(ui, is_ov, || {
                        state.overrides.sim.boundary = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // Integrator ComboBox
            {
                let is_ov = state.overrides.sim.integrator.is_some();
                let mut val = eff_sim.integrator;
                ui.horizontal(|ui| {
                    ui.label("Integrator");
                    ComboBox::from_id_salt("sim_integrator")
                        .selected_text(val.label())
                        .show_ui(ui, |ui| {
                            for mode in [
                                IntegratorMode::VelocityVerlet,
                                IntegratorMode::Langevin,
                                IntegratorMode::Minimize,
                            ] {
                                if ui.selectable_value(&mut val, mode, mode.label()).changed() {
                                    state.overrides.sim.integrator = Some(val);
                                    changed = true;
                                }
                            }
                        });
                    if override_badge_and_reset::<IntegratorMode>(ui, is_ov, || {
                        state.overrides.sim.integrator = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // Thermostat ComboBox
            {
                let is_ov = state.overrides.sim.thermostat.is_some();
                let mut val = eff_sim.thermostat;
                ui.horizontal(|ui| {
                    ui.label("Thermostat");
                    ComboBox::from_id_salt("sim_thermostat")
                        .selected_text(val.label())
                        .show_ui(ui, |ui| {
                            for mode in [
                                ThermostatMode::None,
                                ThermostatMode::Berendsen,
                                ThermostatMode::Langevin,
                                ThermostatMode::NoseHoover,
                            ] {
                                if ui.selectable_value(&mut val, mode, mode.label()).changed() {
                                    state.overrides.sim.thermostat = Some(val);
                                    changed = true;
                                }
                            }
                        });
                    if override_badge_and_reset::<ThermostatMode>(ui, is_ov, || {
                        state.overrides.sim.thermostat = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // Langevin gamma
            {
                let is_ov = state.overrides.sim.langevin_gamma.is_some();
                let mut val = eff_sim.langevin_gamma;
                ui.horizontal(|ui| {
                    ui.label("Langevin gamma");
                    if ui
                        .add(
                            Slider::new(&mut val, 0.0..=10.0).clamping(egui::SliderClamping::Never),
                        )
                        .changed()
                    {
                        state.overrides.sim.langevin_gamma = Some(val);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, is_ov, || {
                        state.overrides.sim.langevin_gamma = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // SoftWall params if relevant
            if eff_sim.boundary == BoundaryMode::SoftWall {
                let is_ov_s = state.overrides.sim.wall_sigma.is_some();
                let mut ws = eff_sim.wall_sigma;
                ui.horizontal(|ui| {
                    ui.label("wallSigma");
                    if ui
                        .add(DragValue::new(&mut ws).speed(0.05).range(0.1..=50.0))
                        .changed()
                    {
                        state.overrides.sim.wall_sigma = Some(ws);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, is_ov_s, || {
                        state.overrides.sim.wall_sigma = None;
                    }) {
                        changed = true;
                    }
                });

                let is_ov_e = state.overrides.sim.wall_epsilon.is_some();
                let mut we = eff_sim.wall_epsilon;
                ui.horizontal(|ui| {
                    ui.label("wallEpsilon");
                    if ui
                        .add(
                            DragValue::new(&mut we)
                                .speed(0.0001)
                                .range(0.0..=10.0)
                                .max_decimals(5),
                        )
                        .changed()
                    {
                        state.overrides.sim.wall_epsilon = Some(we);
                        changed = true;
                    }
                    if override_badge_and_reset::<f32>(ui, is_ov_e, || {
                        state.overrides.sim.wall_epsilon = None;
                    }) {
                        changed = true;
                    }
                });
            }

            // 3. All Pairwise / Three-body / Individual Force Params grouped cleanly
            let editable = state.base_config.list_editable_force_params();
            if !editable.is_empty() {
                section_header(ui, "Force-Field Parameters");
                let mut grouped: BTreeMap<String, Vec<hive_core::EditableForceParam>> =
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
                        ACCENT_AMBER
                    } else {
                        TEXT_PRIMARY
                    }))
                    .id_salt(format!("fg_{group}"))
                    .default_open(any_overridden)
                    .show(ui, |ui| {
                        for item in items {
                            let is_ov = state.has_param_override(&item.path);
                            let mut val = state.current_param_value(&item.path, item.value);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&item.label)
                                        .size(11.5)
                                        .monospace()
                                        .color(if is_ov { ACCENT_AMBER } else { TEXT_SECONDARY }),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if override_badge_and_reset::<f32>(ui, is_ov, || {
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
