use egui::{
    Color32, ComboBox, CornerRadius, DragValue, RichText, ScrollArea, Slider, Stroke, Ui, Vec2,
};
use hive_gpu::ScalarFilterMode;

use crate::app_state::StudioState;
use crate::cli::{ColorModeChoice, ColormapChoice};
use crate::ui::i18n::{bond_style_label, color_mode_label, colormap_label, UiLang};
use crate::ui::math::formula_styled;
use crate::ui::theme::{
    accent, accent_dim, colormap_legend_bar, compact_button, format_legend_value, labeled_row,
    section_header, text_muted, text_primary, text_secondary, wash,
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
            labeled_row(ui, lang.tr("着色模式", "Color mode"), |ui, label_id| {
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
                    })
                    .response
                    .labelled_by(label_id);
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
                    ui.checkbox(
                        &mut state.visuals.hide_cluster_noise,
                        lang.tr("隐藏噪声粒子", "Hide noise"),
                    )
                    .on_hover_text(lang.tr(
                        "隐藏未被 DBSCAN 归入任何簇的噪声粒子及其化学键",
                        "Hide unclustered DBSCAN noise particles and their bonds",
                    ));
                    let mut iso_on = state.visuals.isolate_cluster_id.is_some();
                    ui.horizontal(|ui| {
                        if ui
                            .checkbox(&mut iso_on, lang.tr("仅显示单簇", "Isolate cluster"))
                            .changed()
                        {
                            state.visuals.isolate_cluster_id = iso_on.then_some(0);
                        }
                        if let Some(cid) = &mut state.visuals.isolate_cluster_id {
                            ui.label(RichText::new("#").size(12.0).color(text_secondary()));
                            ui.add(DragValue::new(cid).speed(0.2).range(0..=100_000));
                        }
                    });
                }
                LegendRange::Auto(_, _) | LegendRange::Locked(_, _) | LegendRange::Unknown => {
                    labeled_row(ui, lang.tr("色图", "Colormap"), |ui, label_id| {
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
                            })
                            .response
                            .labelled_by(label_id);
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
                        let mut filter_on = state.visuals.scalar_filter_mode != ScalarFilterMode::Off;
                        ui.horizontal(|ui| {
                            if ui
                                .checkbox(
                                    &mut filter_on,
                                    lang.tr("过滤范围外粒子", "Filter outside range"),
                                )
                                .on_hover_text(lang.tr(
                                    "隐藏或变暗标量值落在锁定区间 [min, max] 之外的粒子",
                                    "Hide or dim particles whose scalar value falls outside [min, max]",
                                ))
                                .changed()
                            {
                                state.visuals.scalar_filter_mode = if filter_on {
                                    ScalarFilterMode::Hide
                                } else {
                                    ScalarFilterMode::Off
                                };
                            }
                            if filter_on {
                                ui.selectable_value(
                                    &mut state.visuals.scalar_filter_mode,
                                    ScalarFilterMode::Hide,
                                    lang.tr("隐藏", "Hide"),
                                );
                                ui.selectable_value(
                                    &mut state.visuals.scalar_filter_mode,
                                    ScalarFilterMode::Dim,
                                    lang.tr("变暗", "Dim"),
                                );
                            }
                        });
                    } else if let LegendRange::Auto(lo, hi) = legend {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(lang.tr("实时数据范围", "Live data range"));
                            let bounds = format!("{} … {}", format_legend_value(lo), format_legend_value(hi));
                            formula_styled(ui, &bounds, 13.0, text_muted());
                        });
                    }
                }
            }

            section_header(ui, lang.tr("球体、光照与雾化", "Spheres, lighting & fog"));
            labeled_row(ui, lang.tr("球体缩放", "Sphere scale"), |ui, label_id| {
                ui.add(Slider::new(&mut state.visuals.sphere_scale, 0.2..=3.0))
                    .labelled_by(label_id);
            });
            labeled_row(ui, lang.tr("环境光", "Ambient light"), |ui, label_id| {
                ui.add(Slider::new(&mut state.visuals.ambient, 0.0..=1.0))
                    .labelled_by(label_id);
            });
            labeled_row(ui, lang.tr("距离雾化", "Distance fog"), |ui, label_id| {
                ui.add(Slider::new(&mut state.visuals.fog_strength, 0.0..=1.0))
                    .labelled_by(label_id);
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
                labeled_row(ui, lang.tr("键半径", "Bond radius"), |ui, label_id| {
                    ui.add(Slider::new(
                        &mut state.visuals.bond_radius_scale,
                        0.25..=2.5,
                    ))
                    .labelled_by(label_id);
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
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("{a}–{b}"));
                            formula_styled(ui, &format!("r ≤ {:.2}", br.cutoff), 13.0, text_secondary());
                            ui.small(bond_style_label(lang, br.style));
                        });
                    }
                }
            }
            ui.checkbox(
                &mut state.visuals.show_hidden_sites,
                lang.tr("显示零半径位点", "Show zero-radius sites"),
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
                labeled_row(ui, lang.tr("轨迹长度", "Trail length"), |ui, label_id| {
                    ui.add(Slider::new(&mut state.visuals.trail_length, 4..=64))
                        .labelled_by(label_id);
                });
            }

            section_header(ui, lang.tr("视口与相机", "Viewport & camera"));
            ui.checkbox(
                &mut state.visuals.orthographic,
                lang.tr("正交投影  O", "Orthographic projection  O"),
            )
            .on_hover_text(lang.tr(
                "移除透视畸变，便于对齐晶面和量测几何结构",
                "Remove perspective distortion to inspect crystal planes and geometry",
            ));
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
                labeled_row(ui, lang.tr("转速 °/s", "Speed °/s"), |ui, label_id| {
                    ui.add(Slider::new(
                        &mut state.chrome.auto_rotate_speed,
                        -60.0..=60.0,
                    ))
                    .labelled_by(label_id);
                });
            }

            slab_slice_section(ui, state);

            section_header(ui, lang.tr("帧率自适应校准", "FPS calibration"));
            ui.checkbox(
                &mut state.timing.fps_calibration,
                lang.tr(
                    "自动调节每帧步数以维持目标帧率",
                    "Auto-calibrate passes/frame to target FPS",
                ),
            );
            labeled_row(ui, lang.tr("目标帧率", "Target FPS"), |ui, label_id| {
                ui.add_enabled(
                    state.timing.fps_calibration,
                    Slider::new(&mut state.timing.target_fps, 24.0..=144.0).step_by(1.0),
                )
                .labelled_by(label_id);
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
                UiLang::Uk => format!(
                    "Зараз {:.1} FPS · кроків на кадр: {}",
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

/// Axis-aligned X/Y/Z slab slice controls under `Viewport & camera`.
fn slab_slice_section(ui: &mut Ui, state: &mut StudioState) {
    let lang = state.chrome.lang;
    let is_3d = state.sim.effective_config.simulation.three_dimensions;
    let box_arr = state.sim.effective_config.simulation.size.as_array(is_3d);
    let extents = [
        box_arr[0].max(1.0),
        box_arr[1].max(1.0),
        box_arr[2].max(1.0),
    ];

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(lang.tr("切片剖面 (SLICE SLAB)", "SLICE SLAB"))
                .size(11.0)
                .strong()
                .color(text_secondary()),
        );
        if state.visuals.slab_axis_mask(is_3d) != 0
            && compact_button(ui, lang.tr("重置切片", "Reset slab")).clicked()
        {
            state.visuals.reset_slab(extents);
        }
    });

    let axes: &[(usize, &str)] = if is_3d {
        &[(0, "X"), (1, "Y"), (2, "Z")]
    } else {
        &[(0, "X"), (1, "Y")]
    };
    for &(axis, name) in axes {
        let max_ext = extents[axis];
        let mut enabled = state.visuals.slab_enabled[axis];
        if ui
            .checkbox(
                &mut enabled,
                format!("{} {}", name, lang.tr("轴切片", "slab")),
            )
            .changed()
        {
            state.visuals.slab_enabled[axis] = enabled;
            if enabled {
                state.visuals.slab_min[axis] = state.visuals.slab_min[axis].clamp(0.0, max_ext);
                state.visuals.slab_max[axis] = state.visuals.slab_max[axis].clamp(0.0, max_ext);
                if state.visuals.slab_max[axis] <= state.visuals.slab_min[axis] {
                    state.visuals.slab_min[axis] = 0.0;
                    state.visuals.slab_max[axis] = max_ext;
                }
            }
        }
        if state.visuals.slab_enabled[axis] {
            let lo = &mut state.visuals.slab_min[axis];
            let hi = &mut state.visuals.slab_max[axis];
            *lo = lo.clamp(0.0, max_ext);
            *hi = hi.clamp(0.0, max_ext);
            labeled_row(
                ui,
                &format!("{name} {}", lang.tr("下界", "min")),
                |ui, label_id| {
                    if ui
                        .add(Slider::new(lo, 0.0..=max_ext))
                        .labelled_by(label_id)
                        .changed()
                        && *lo > *hi
                    {
                        *hi = *lo;
                    }
                },
            );
            labeled_row(
                ui,
                &format!("{name} {}", lang.tr("上界", "max")),
                |ui, label_id| {
                    if ui
                        .add(Slider::new(hi, 0.0..=max_ext))
                        .labelled_by(label_id)
                        .changed()
                        && *hi < *lo
                    {
                        *lo = *hi;
                    }
                },
            );
        }
    }
}

/// Interactive species visibility toggle chips (click to hide/show, Alt-click to isolate).
fn species_legend(ui: &mut Ui, state: &mut StudioState) {
    let lang = state.chrome.lang;
    let num_species = state.sim.effective_config.particles.len();
    let alt_held = ui.input(|i| i.modifiers.alt);
    let mut clicked_toggle: Option<usize> = None;
    let mut clicked_isolate: Option<usize> = None;

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
        for (idx, sp) in state.sim.effective_config.particles.iter().enumerate() {
            let visible = state.visuals.is_species_visible(idx);
            let c = sp.def.color_rgba();
            let col = Color32::from_rgb(
                (c[0] * 255.0) as u8,
                (c[1] * 255.0) as u8,
                (c[2] * 255.0) as u8,
            );
            let dot_col = if visible {
                col
            } else {
                col.linear_multiply(0.35)
            };
            let label = if sp.def.radius > 0.0 {
                sp.name.clone()
            } else {
                format!("{} ({})", sp.name, lang.tr("隐藏", "hidden"))
            };
            let text = if visible {
                RichText::new(label).size(12.0).color(text_primary())
            } else {
                RichText::new(label)
                    .size(12.0)
                    .strikethrough()
                    .color(text_muted())
            };
            let fill = if visible { accent_dim() } else { wash(10) };
            let stroke = if visible {
                Stroke::new(1.0, accent().linear_multiply(0.55))
            } else {
                Stroke::new(1.0, wash(28))
            };
            let frame_resp = egui::Frame::NONE
                .fill(fill)
                .stroke(stroke)
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let (r, _) =
                            ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                        if sp.def.radius > 0.0 {
                            ui.painter().circle_filled(r.center(), 4.5, dot_col);
                        } else {
                            ui.painter()
                                .circle_stroke(r.center(), 4.0, Stroke::new(1.2, dot_col));
                        }
                        ui.label(text);
                    });
                });
            let resp = ui
                .interact(
                    frame_resp.response.rect,
                    ui.scope_id().with(("species_chip", idx)),
                    egui::Sense::click(),
                )
                .on_hover_text(lang.tr(
                    "点击显示/隐藏物种 · Alt+点击仅显示该物种",
                    "Click to hide/show species · Alt-click to isolate",
                ));
            if resp.clicked() {
                if alt_held {
                    clicked_isolate = Some(idx);
                } else {
                    clicked_toggle = Some(idx);
                }
            }
        }
        if state.visuals.any_species_hidden(num_species)
            && compact_button(ui, lang.tr("显示全部", "Show all")).clicked()
        {
            state.visuals.reset_species_visibility();
        }
    });

    if let Some(idx) = clicked_isolate {
        state.visuals.isolate_species(idx, num_species);
    } else if let Some(idx) = clicked_toggle {
        state.visuals.toggle_species(idx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hive_core::builtin_presets;

    #[test]
    fn visuals_combo_boxes_and_sliders_link_accesskit_labels() {
        let preset = &builtin_presets()[0];
        let mut state =
            StudioState::from_yaml(preset.yaml, None, None, 1, UiLang::En).expect("preset");
        let ctx = egui::Context::default();
        ctx.enable_accesskit();

        let mut out = ctx.run_ui(Default::default(), |ui| {
            show_visuals_tab(ui, &mut state, LegendRange::Auto(0.0, 1.0));
        });
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("accesskit update");

        let label_for = |node: &egui::accesskit::Node| -> Option<String> {
            node.labelled_by().iter().find_map(|id| {
                update
                    .nodes
                    .iter()
                    .find(|(nid, _)| nid == id)
                    .and_then(|(_, l)| l.value().or_else(|| l.label()))
                    .map(ToOwned::to_owned)
            })
        };

        let combo_labels: Vec<String> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::Role::ComboBox)
            .filter_map(|(_, n)| label_for(n))
            .collect();
        for expected in ["Color mode", "Colormap"] {
            assert!(
                combo_labels.iter().any(|l| l == expected),
                "missing ComboBox label `{expected}` in {combo_labels:?}"
            );
        }

        let slider_labels: Vec<String> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::Role::Slider)
            .filter_map(|(_, n)| label_for(n))
            .collect();
        for expected in [
            "Sphere scale",
            "Ambient light",
            "Distance fog",
            "Target FPS",
        ] {
            assert!(
                slider_labels.iter().any(|l| l == expected),
                "missing Slider label `{expected}` in {slider_labels:?}"
            );
        }
    }
}
