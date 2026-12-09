use egui::{Color32, ComboBox, DragValue, RichText, ScrollArea, Slider, Ui, Vec2};

use crate::app_state::StudioState;
use crate::cli::{ColorModeChoice, ColormapChoice};
use crate::ui::i18n::{bond_style_label, color_mode_label, colormap_label, UiLang};
use crate::ui::theme::{
    accent, colormap_legend_bar, format_legend_value, section_header, text_muted, text_secondary,
};

/// What the colour legend can say about the current colour mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LegendRange {
    /// Colours are the species' own: the legend lists them.
    Species,
    /// Discrete cluster colours: no scale.
    Discrete,
    /// The live data range the shader normalises over.
    Auto(f32, f32),
    /// The range the user locked.
    Locked(f32, f32),
    /// No data yet.
    Unknown,
}

pub(crate) fn row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(108.0, 20.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(108.0);
                ui.add(
                    egui::Label::new(RichText::new(label).size(12.5).color(text_secondary()))
                        .truncate(),
                );
            },
        );
        add(ui);
    });
}

pub(crate) fn srgb_edit(ui: &mut Ui, rgb: &mut [f32; 3]) -> bool {
    let mut bytes = rgb.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
    let changed = ui.color_edit_button_srgb(&mut bytes).changed();
    if changed {
        *rgb = bytes.map(|b| b as f32 / 255.0);
    }
    changed
}

/// Renders the Visuals tab: colouring and its legend, lighting, bonds and overlays, the camera
/// turntable and FPS calibration. (Themes, the backdrop and the glass live in Appearance.)
pub fn show_visuals_tab(ui: &mut Ui, state: &mut StudioState, legend: LegendRange) {
    let lang = state.chrome.lang;

    ScrollArea::vertical()
        .id_salt("visuals_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            section_header(ui, lang.tr("着色与科学色图", "Coloring & colormap"));
            row(ui, lang.tr("着色模式", "Color mode"), |ui| {
                ComboBox::from_id_salt("vis_color_mode")
                    .selected_text(color_mode_label(lang, state.visuals.color_mode))
                    .width(160.0)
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

            match legend {
                LegendRange::Species => species_legend(ui, state),
                LegendRange::Discrete => {
                    ui.label(
                        RichText::new(lang.tr(
                            "簇编号按黄金比散列为离散颜色（灰色 = 噪声）",
                            "Cluster ids hash to distinct colours (grey = noise)",
                        ))
                        .size(11.5)
                        .color(text_muted()),
                    );
                }
                LegendRange::Auto(_, _) | LegendRange::Locked(_, _) | LegendRange::Unknown => {
                    row(ui, lang.tr("色图", "Colormap"), |ui| {
                        ComboBox::from_id_salt("vis_colormap")
                            .selected_text(colormap_label(lang, state.visuals.colormap))
                            .width(160.0)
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
                    let range = match legend {
                        LegendRange::Auto(lo, hi) | LegendRange::Locked(lo, hi) => Some((lo, hi)),
                        _ => None,
                    };
                    colormap_legend_bar(ui, state.visuals.colormap, lang, range);
                    let was_locked = state.visuals.range_lock;
                    ui.checkbox(
                        &mut state.visuals.range_lock,
                        lang.tr("锁定色标范围", "Lock the color range"),
                    )
                    .on_hover_text(lang.tr(
                        "固定最小/最大值，便于在不同时刻或不同模拟之间比较颜色",
                        "Fix min/max so colours compare across time and runs",
                    ));
                    if state.visuals.range_lock && !was_locked {
                        // Start the lock from the range on screen.
                        if let LegendRange::Auto(lo, hi) = legend {
                            state.visuals.range_min = lo;
                            state.visuals.range_max = hi;
                        }
                    }
                    if state.visuals.range_lock {
                        ui.horizontal(|ui| {
                            let speed = ((state.visuals.range_max - state.visuals.range_min).abs()
                                * 0.005)
                                .max(1e-4) as f64;
                            ui.label(RichText::new(lang.tr("最小", "min")).size(12.0));
                            ui.add(DragValue::new(&mut state.visuals.range_min).speed(speed));
                            ui.label(RichText::new(lang.tr("最大", "max")).size(12.0));
                            ui.add(DragValue::new(&mut state.visuals.range_max).speed(speed));
                        });
                        if state.visuals.range_max <= state.visuals.range_min {
                            state.visuals.range_max = state.visuals.range_min + 1e-3;
                        }
                    } else if let LegendRange::Auto(lo, hi) = legend {
                        ui.label(
                            RichText::new(format!(
                                "{} {} … {}",
                                lang.tr("实时数据范围", "Live data range"),
                                format_legend_value(lo),
                                format_legend_value(hi)
                            ))
                            .size(11.0)
                            .color(text_muted()),
                        );
                    }
                }
            }

            section_header(ui, lang.tr("球体、光照与雾化", "Spheres, lighting & fog"));
            row(ui, lang.tr("球体缩放", "Sphere scale"), |ui| {
                ui.add(Slider::new(&mut state.visuals.sphere_scale, 0.2..=3.0));
            });
            row(ui, lang.tr("环境光", "Ambient light"), |ui| {
                ui.add(Slider::new(&mut state.visuals.ambient, 0.0..=1.0));
            });
            row(ui, lang.tr("距离雾化", "Distance fog"), |ui| {
                ui.add(Slider::new(&mut state.visuals.fog_strength, 0.0..=1.0));
            });

            section_header(
                ui,
                lang.tr("成键、隐藏位点与轨迹", "Bonds, hidden sites & trails"),
            );
            ui.checkbox(
                &mut state.visuals.show_bonds,
                lang.tr("动态成键", "Dynamic bonds"),
            );
            if state.visuals.show_bonds {
                row(ui, lang.tr("键半径", "Bond radius"), |ui| {
                    ui.add(Slider::new(
                        &mut state.visuals.bond_radius_scale,
                        0.25..=2.5,
                    ));
                });
                let rules = state.sim.effective_config.resolve_bond_rules();
                if rules.is_empty() {
                    ui.label(
                        RichText::new(lang.tr(
                            "当前 YAML 未定义 `bond_rules` 成键规则",
                            "No `bond_rules` defined in YAML",
                        ))
                        .size(11.0)
                        .color(text_muted()),
                    );
                } else {
                    for br in &rules {
                        let a = &state.sim.effective_config.particles[br.species_a].name;
                        let b = &state.sim.effective_config.particles[br.species_b].name;
                        ui.label(
                            RichText::new(format!(
                                "{a}–{b}  r ≤ {:.2}  {}",
                                br.cutoff,
                                bond_style_label(lang, br.style)
                            ))
                            .size(11.0)
                            .monospace()
                            .color(text_secondary()),
                        );
                    }
                }
            }
            ui.checkbox(
                &mut state.visuals.show_hidden_sites,
                lang.tr("显示隐藏位点 (r = 0)", "Show hidden sites (r = 0)"),
            )
            .on_hover_text(lang.tr(
                "显示半径为 0 的虚设位点（例如 TIP5P 水分子的孤对电子位点 L1/L2）",
                "Renders zero-radius virtual sites such as water TIP5P lone pairs L1/L2",
            ));
            ui.checkbox(
                &mut state.visuals.show_trails,
                lang.tr("运动轨迹", "Motion trails"),
            );
            if state.visuals.show_trails {
                row(ui, lang.tr("轨迹长度", "Trail length"), |ui| {
                    ui.add(Slider::new(&mut state.visuals.trail_length, 4..=64));
                });
            }

            section_header(ui, lang.tr("视口与相机", "Viewport & camera"));
            ui.checkbox(
                &mut state.visuals.show_box,
                lang.tr("模拟盒线框", "Simulation box"),
            );
            ui.checkbox(
                &mut state.visuals.show_grid,
                lang.tr("空间哈希网格", "Spatial hash grid"),
            );
            ui.checkbox(
                &mut state.chrome.auto_rotate,
                lang.tr("自动旋转（转台）  A", "Auto-rotate (turntable)  A"),
            );
            if state.chrome.auto_rotate {
                row(ui, lang.tr("转速 °/s", "Speed °/s"), |ui| {
                    ui.add(Slider::new(
                        &mut state.chrome.auto_rotate_speed,
                        -60.0..=60.0,
                    ));
                });
            }

            section_header(ui, lang.tr("帧率自适应校准", "FPS calibration"));
            ui.checkbox(
                &mut state.timing.fps_calibration,
                lang.tr(
                    "自动调节每帧步数以维持目标帧率",
                    "Auto-calibrate passes/frame to target FPS",
                ),
            );
            row(ui, lang.tr("目标帧率", "Target FPS"), |ui| {
                ui.add_enabled(
                    state.timing.fps_calibration,
                    Slider::new(&mut state.timing.target_fps, 24.0..=144.0).step_by(1.0),
                );
            });
            let perf_txt = match lang {
                UiLang::Zh => format!(
                    "当前 {:.1} FPS · {} 步/帧",
                    state.timing.fps_smoothed,
                    state.sim.effective_config.simulation.passes_per_frame
                ),
                UiLang::En => format!(
                    "Now {:.1} FPS · {} passes/frame",
                    state.timing.fps_smoothed,
                    state.sim.effective_config.simulation.passes_per_frame
                ),
            };
            ui.label(
                RichText::new(perf_txt)
                    .size(11.5)
                    .monospace()
                    .color(accent()),
            );
            ui.add_space(8.0);
        });
}

/// The species and their colours, for colouring by type.
fn species_legend(ui: &mut Ui, state: &StudioState) {
    let lang = state.chrome.lang;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(10.0, 4.0);
        for sp in &state.sim.effective_config.particles {
            let c = sp.def.color_rgba();
            let col = Color32::from_rgb(
                (c[0] * 255.0) as u8,
                (c[1] * 255.0) as u8,
                (c[2] * 255.0) as u8,
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
                if sp.def.radius > 0.0 {
                    ui.painter().circle_filled(r.center(), 5.0, col);
                } else {
                    ui.painter()
                        .circle_stroke(r.center(), 4.5, egui::Stroke::new(1.2, col));
                }
                let label = if sp.def.radius > 0.0 {
                    sp.name.clone()
                } else {
                    format!("{} ({})", sp.name, lang.tr("隐藏", "hidden"))
                };
                ui.label(RichText::new(label).size(12.5));
            });
        }
    });
}
