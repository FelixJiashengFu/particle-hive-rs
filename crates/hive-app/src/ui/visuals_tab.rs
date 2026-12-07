use egui::{ComboBox, RichText, ScrollArea, Slider, Ui};

use crate::app_state::StudioState;
use crate::cli::{ColorModeChoice, ColormapChoice};
use crate::ui::i18n::{bond_style_label, color_mode_label, colormap_label, UiLang};
use crate::ui::theme::{
    colormap_legend_bar, section_header, ACCENT_CYAN, TEXT_MUTED, TEXT_SECONDARY,
};

/// Renders the Visuals tab controlling GPU shading, colormaps, bonds, hidden sites, trails, and FPS calibration.
pub fn show_visuals_tab(ui: &mut Ui, state: &mut StudioState) {
    let lang = state.lang;

    ScrollArea::vertical()
        .id_salt("visuals_scroll")
        .show(ui, |ui| {
            section_header(
                ui,
                lang.tr("着色模式与科学色图", "Coloring & Scientific Colormap"),
            );

            ui.horizontal(|ui| {
                ui.label(lang.tr("着色模式", "Color Mode"));
                ComboBox::from_id_salt("vis_color_mode")
                    .selected_text(color_mode_label(lang, state.visuals.color_mode))
                    .show_ui(ui, |ui| {
                        for mode in ColorModeChoice::ALL {
                            ui.selectable_value(
                                &mut state.visuals.color_mode,
                                mode,
                                color_mode_label(lang, mode),
                            );
                        }
                    });
            });

            ui.horizontal(|ui| {
                ui.label(lang.tr("色图映射", "Colormap"));
                ComboBox::from_id_salt("vis_colormap")
                    .selected_text(colormap_label(lang, state.visuals.colormap))
                    .show_ui(ui, |ui| {
                        for map in ColormapChoice::ALL {
                            ui.selectable_value(
                                &mut state.visuals.colormap,
                                map,
                                colormap_label(lang, map),
                            );
                        }
                    });
            });

            // Visual gradient legend bar
            colormap_legend_bar(ui, state.visuals.colormap, lang);

            section_header(ui, lang.tr("球体光影与雾化", "Spheres, Lighting & Fog"));

            ui.horizontal(|ui| {
                ui.label(lang.tr("球体缩放", "Sphere Scale"));
                ui.add(Slider::new(&mut state.visuals.sphere_scale, 0.2..=3.0));
            });

            ui.horizontal(|ui| {
                ui.label(lang.tr("环境光", "Ambient Light"));
                ui.add(Slider::new(&mut state.visuals.ambient, 0.0..=1.0));
            });

            ui.horizontal(|ui| {
                ui.label(lang.tr("距离雾化", "Distance Fog"));
                ui.add(Slider::new(&mut state.visuals.fog_strength, 0.0..=1.0));
            });

            section_header(
                ui,
                lang.tr("动态成键、隐藏位点与轨迹", "Bonds, Hidden Sites & Trails"),
            );

            ui.checkbox(
                &mut state.visuals.show_bonds,
                lang.tr("动态成键显示", "Dynamic Bonds"),
            );
            if state.visuals.show_bonds {
                ui.horizontal(|ui| {
                    ui.label(lang.tr("键半径缩放", "Bond Radius Scale"));
                    ui.add(Slider::new(
                        &mut state.visuals.bond_radius_scale,
                        0.25..=2.5,
                    ));
                });
                let rules = state.effective_config.resolve_bond_rules();
                if rules.is_empty() {
                    ui.label(
                        RichText::new(lang.tr(
                            "当前 YAML 未定义 `bond_rules` 成键规则",
                            "No `bond_rules` defined in YAML",
                        ))
                        .size(11.0)
                        .color(TEXT_MUTED),
                    );
                } else {
                    for br in &rules {
                        let a = &state.effective_config.particles[br.species_a].name;
                        let b = &state.effective_config.particles[br.species_b].name;
                        ui.label(
                            RichText::new(format!(
                                "• {a}-{b}: r <= {:.2} ({})",
                                br.cutoff,
                                bond_style_label(lang, br.style)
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
                lang.tr("显示隐藏位点 (r=0)", "Show Hidden Sites (radius == 0)"),
            )
            .on_hover_text(lang.tr(
                "显示半径为 0 的虚设位点（例如 TIP5P 水分子的孤对电子位点 L1/L2）",
                "Renders zero-radius virtual sites such as water TIP5P lone pairs L1/L2",
            ));

            ui.checkbox(
                &mut state.visuals.show_trails,
                lang.tr("运动轨迹", "Motion Trails"),
            );
            if state.visuals.show_trails {
                ui.horizontal(|ui| {
                    ui.label(lang.tr("轨迹长度", "Trail Length"));
                    ui.add(Slider::new(&mut state.visuals.trail_length, 4..=64));
                });
            }

            section_header(ui, lang.tr("视口辅助线框", "Viewport Overlays"));
            ui.checkbox(
                &mut state.visuals.show_box,
                lang.tr("模拟盒线框", "Simulation Box Wireframe"),
            );
            ui.checkbox(
                &mut state.visuals.show_grid,
                lang.tr("空间哈希网格", "Spatial Hash Grid Wireframe"),
            );

            section_header(ui, lang.tr("帧率自适应校准", "FPS Calibration"));
            ui.checkbox(
                &mut state.fps_calibration,
                lang.tr(
                    "自动调节每帧步数以维持目标帧率",
                    "Auto-calibrate passes/frame to target FPS",
                ),
            );
            ui.horizontal(|ui| {
                ui.label(lang.tr("目标帧率", "Target FPS"));
                ui.add_enabled(
                    state.fps_calibration,
                    Slider::new(&mut state.target_fps, 24.0..=144.0).step_by(1.0),
                );
            });
            let perf_txt = match lang {
                UiLang::Zh => format!(
                    "当前: {:.1} FPS  |  {} 步/帧",
                    state.fps_smoothed, state.effective_config.simulation.passes_per_frame
                ),
                UiLang::En => format!(
                    "Current: {:.1} FPS  |  {} passes/frame",
                    state.fps_smoothed, state.effective_config.simulation.passes_per_frame
                ),
            };
            ui.label(
                RichText::new(perf_txt)
                    .size(11.5)
                    .monospace()
                    .color(ACCENT_CYAN),
            );
        });
}
