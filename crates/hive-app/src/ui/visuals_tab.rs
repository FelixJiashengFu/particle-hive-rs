use egui::{ComboBox, RichText, ScrollArea, Slider, Ui};

use crate::app_state::StudioState;
use crate::cli::{ColorModeChoice, ColormapChoice};
use crate::ui::theme::{
    colormap_legend_bar, section_header, ACCENT_CYAN, TEXT_MUTED, TEXT_SECONDARY,
};

/// Renders the Visuals tab controlling GPU shading, colormaps, bonds, hidden sites, trails, and FPS calibration.
pub fn show_visuals_tab(ui: &mut Ui, state: &mut StudioState) {
    ScrollArea::vertical()
        .id_salt("visuals_scroll")
        .show(ui, |ui| {
            section_header(ui, "Coloring & Scientific Colormap");

            ui.horizontal(|ui| {
                ui.label("Color Mode");
                ComboBox::from_id_salt("vis_color_mode")
                    .selected_text(state.visuals.color_mode.label())
                    .show_ui(ui, |ui| {
                        for mode in ColorModeChoice::ALL {
                            ui.selectable_value(&mut state.visuals.color_mode, mode, mode.label());
                        }
                    });
            });

            ui.horizontal(|ui| {
                ui.label("Colormap");
                ComboBox::from_id_salt("vis_colormap")
                    .selected_text(state.visuals.colormap.label())
                    .show_ui(ui, |ui| {
                        for map in ColormapChoice::ALL {
                            ui.selectable_value(&mut state.visuals.colormap, map, map.label());
                        }
                    });
            });

            // Visual gradient legend bar
            colormap_legend_bar(ui, state.visuals.colormap);

            section_header(ui, "Spheres, Lighting & Fog");

            ui.horizontal(|ui| {
                ui.label("Sphere Scale");
                ui.add(Slider::new(&mut state.visuals.sphere_scale, 0.2..=3.0));
            });

            ui.horizontal(|ui| {
                ui.label("Ambient Light");
                ui.add(Slider::new(&mut state.visuals.ambient, 0.0..=1.0));
            });

            ui.horizontal(|ui| {
                ui.label("Distance Fog");
                ui.add(Slider::new(&mut state.visuals.fog_strength, 0.0..=1.0));
            });

            section_header(ui, "Bonds, Hidden Sites & Trails");

            ui.checkbox(&mut state.visuals.show_bonds, "Dynamic Bonds");
            if state.visuals.show_bonds {
                ui.horizontal(|ui| {
                    ui.label("Bond Radius Scale");
                    ui.add(Slider::new(
                        &mut state.visuals.bond_radius_scale,
                        0.25..=2.5,
                    ));
                });
                let rules = state.effective_config.resolve_bond_rules();
                if rules.is_empty() {
                    ui.label(
                        RichText::new("No `bond_rules` defined in YAML")
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                } else {
                    for br in &rules {
                        let a = &state.effective_config.particles[br.species_a].name;
                        let b = &state.effective_config.particles[br.species_b].name;
                        ui.label(
                            RichText::new(format!(
                                "• {a}-{b}: r <= {:.2} ({:?})",
                                br.cutoff, br.style
                            ))
                            .size(11.0)
                            .monospace()
                            .color(TEXT_SECONDARY),
                        );
                    }
                }
            }

            ui.checkbox(
                &mut state.visuals.show_hidden_sites,
                "Show Hidden Sites (radius == 0)",
            )
            .on_hover_text(
                "Renders zero-radius virtual sites such as water TIP5P lone pairs L1/L2",
            );

            ui.checkbox(&mut state.visuals.show_trails, "Motion Trails");
            if state.visuals.show_trails {
                ui.horizontal(|ui| {
                    ui.label("Trail Length");
                    ui.add(Slider::new(&mut state.visuals.trail_length, 4..=64));
                });
            }

            section_header(ui, "Viewport Overlays");
            ui.checkbox(&mut state.visuals.show_box, "Simulation Box Wireframe");
            ui.checkbox(&mut state.visuals.show_grid, "Spatial Hash Grid Wireframe");

            section_header(ui, "FPS Calibration");
            ui.checkbox(
                &mut state.fps_calibration,
                "Auto-calibrate passes/frame to target FPS",
            );
            ui.horizontal(|ui| {
                ui.label("Target FPS");
                ui.add_enabled(
                    state.fps_calibration,
                    Slider::new(&mut state.target_fps, 24.0..=144.0).step_by(1.0),
                );
            });
            ui.label(
                RichText::new(format!(
                    "Current: {:.1} FPS  |  {} passes/frame",
                    state.fps_smoothed, state.effective_config.simulation.passes_per_frame
                ))
                .size(11.5)
                .monospace()
                .color(ACCENT_CYAN),
            );
        });
}
