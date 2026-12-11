mod legend;

use egui::{ComboBox, DragValue, RichText, ScrollArea, Slider, Ui};
use hive_gpu::ScalarFilterMode;

use crate::app_state::StudioState;
use crate::cli::{ColorModeChoice, ColormapChoice};
use crate::ui::i18n::{bond_style_label, color_mode_label, colormap_label, UiLang};
use crate::ui::math::formula_styled;
use crate::ui::theme::{
    accent, colormap_legend_bar, compact_button, format_legend_value, labeled_row, section_header,
    text_muted, text_secondary,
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
    ScrollArea::vertical()
        .id_salt("visuals_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            coloring_section(ui, state, legend);
            lighting_section(ui, state);
            bonds_and_trails_section(ui, state);
            viewport_section(ui, state);
            slab_slice_section(ui, state);
            fps_calibration_section(ui, state);
            ui.add_space(8.0);
        });
}

fn coloring_section(ui: &mut Ui, state: &mut StudioState, legend: LegendRange) {
    let lang = state.chrome.lang;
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
        LegendRange::Species => legend::species_legend(ui, state),
        LegendRange::Discrete => discrete_cluster_controls(ui, state),
        LegendRange::Auto(_, _) | LegendRange::Locked(_, _) | LegendRange::Unknown => {
            scalar_colormap_controls(ui, state, legend);
        }
    }
}

fn discrete_cluster_controls(ui: &mut Ui, state: &mut StudioState) {
    let lang = state.chrome.lang;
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

fn scalar_colormap_controls(ui: &mut Ui, state: &mut StudioState, legend: LegendRange) {
    let lang = state.chrome.lang;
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
        if let LegendRange::Auto(lo, hi) = legend {
            state.visuals.range_min = lo;
            state.visuals.range_max = hi;
        }
    }
    if state.visuals.range_lock {
        locked_range_controls(ui, state, lang);
    } else if let LegendRange::Auto(lo, hi) = legend {
        ui.horizontal_wrapped(|ui| {
            ui.label(lang.tr("实时数据范围", "Live data range"));
            let bounds = format!("{} … {}", format_legend_value(lo), format_legend_value(hi));
            formula_styled(ui, &bounds, 13.0, text_muted());
        });
    }
}

fn locked_range_controls(ui: &mut Ui, state: &mut StudioState, lang: UiLang) {
    ui.horizontal(|ui| {
        let speed =
            ((state.visuals.range_max - state.visuals.range_min).abs() * 0.005).max(1e-4) as f64;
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
}

fn slider_row<Num: egui::emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    val: &mut Num,
    range: std::ops::RangeInclusive<Num>,
) {
    labeled_row(ui, label, |ui, label_id| {
        ui.add(Slider::new(val, range)).labelled_by(label_id);
    });
}

fn lighting_section(ui: &mut Ui, state: &mut StudioState) {
    let lang = state.chrome.lang;
    section_header(ui, lang.tr("球体、光照与雾化", "Spheres, lighting & fog"));
    slider_row(
        ui,
        lang.tr("球体缩放", "Sphere scale"),
        &mut state.visuals.sphere_scale,
        0.2..=3.0,
    );
    slider_row(
        ui,
        lang.tr("环境光", "Ambient light"),
        &mut state.visuals.ambient,
        0.0..=1.0,
    );
    slider_row(
        ui,
        lang.tr("距离雾化", "Distance fog"),
        &mut state.visuals.fog_strength,
        0.0..=1.0,
    );
}

fn bonds_and_trails_section(ui: &mut Ui, state: &mut StudioState) {
    let lang = state.chrome.lang;
    section_header(
        ui,
        lang.tr("成键、隐藏位点与轨迹", "Bonds, hidden sites & trails"),
    );
    ui.checkbox(
        &mut state.visuals.show_bonds,
        lang.tr("动态成键", "Dynamic bonds"),
    );
    if state.visuals.show_bonds {
        slider_row(
            ui,
            lang.tr("键半径", "Bond radius"),
            &mut state.visuals.bond_radius_scale,
            0.25..=2.5,
        );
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
        slider_row(
            ui,
            lang.tr("轨迹长度", "Trail length"),
            &mut state.visuals.trail_length,
            4..=64,
        );
    }
}

fn viewport_section(ui: &mut Ui, state: &mut StudioState) {
    let lang = state.chrome.lang;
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
        slider_row(
            ui,
            lang.tr("转速 °/s", "Speed °/s"),
            &mut state.chrome.auto_rotate_speed,
            -60.0..=60.0,
        );
    }
}

fn fps_calibration_section(ui: &mut Ui, state: &mut StudioState) {
    let lang = state.chrome.lang;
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
    let passes = state.sim.effective_config.simulation.passes_per_frame;
    let fps = state.timing.fps_smoothed;
    let perf_txt = match lang {
        UiLang::Zh => format!("当前 {fps:.1} FPS · {passes} 步/帧"),
        UiLang::En => format!("Now {fps:.1} FPS · {passes} passes/frame"),
        UiLang::Uk => format!("Зараз {fps:.1} FPS · кроків на кадр: {passes}"),
    };
    ui.label(
        RichText::new(perf_txt)
            .size(11.5)
            .monospace()
            .color(accent()),
    );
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

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state() -> StudioState {
        let yaml = r#"
simulation:
  size: { width: 20, height: 20, depth: 20 }
  threeDimensions: true
particles:
  Host:
    count: 10
    mass: 1.0
    radius: 0.5
  Guest:
    count: 10
    mass: 1.0
    radius: 0.5
"#;
        StudioState::from_yaml(yaml, None, None, 42, UiLang::En).unwrap()
    }

    fn run_visuals_frame(
        ctx: &egui::Context,
        state: &mut StudioState,
        legend: LegendRange,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(420.0, 900.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show_visuals_tab(ui, state, legend);
            });
        });
        out.textures_delta.clear();
        out
    }

    fn find_node_center(out: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        let update = out.platform_output.accesskit_update.as_ref()?;
        let ppp = out.pixels_per_point;
        for (_, node) in &update.nodes {
            if node.label().is_some_and(|l| l == label) {
                if let Some(b) = node.bounds() {
                    return Some(egui::pos2(
                        ((b.x0 + b.x1) * 0.5) as f32 / ppp,
                        ((b.y0 + b.y1) * 0.5) as f32 / ppp,
                    ));
                }
            }
        }
        None
    }

    fn click_events(pos: egui::Pos2) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn headless_locking_color_range_captures_auto_bounds_and_clamps_inversion() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut state = test_state();
        assert!(!state.visuals.range_lock);

        let _ = run_visuals_frame(&ctx, &mut state, LegendRange::Auto(0.25, 4.75), vec![]);
        let out = run_visuals_frame(&ctx, &mut state, LegendRange::Auto(0.25, 4.75), vec![]);
        let lock_pos =
            find_node_center(&out, "Lock the color range").expect("Lock the color range checkbox");

        let _ = run_visuals_frame(
            &ctx,
            &mut state,
            LegendRange::Auto(0.25, 4.75),
            click_events(lock_pos),
        );
        assert!(state.visuals.range_lock);
        assert!((state.visuals.range_min - 0.25).abs() < 1e-6);
        assert!((state.visuals.range_max - 4.75).abs() < 1e-6);

        // Inverted bounds are automatically repaired on the next frame.
        state.visuals.range_min = 5.0;
        state.visuals.range_max = 2.0;
        let _ = run_visuals_frame(&ctx, &mut state, LegendRange::Locked(5.0, 2.0), vec![]);
        assert!(state.visuals.range_max > state.visuals.range_min);
    }

    #[test]
    fn headless_visuals_tab_renders_all_legend_variants() {
        let ctx = egui::Context::default();
        let mut state = test_state();
        state.visuals.show_bonds = true;
        state.visuals.show_trails = true;
        state.chrome.auto_rotate = true;

        for legend in [
            LegendRange::Species,
            LegendRange::Discrete,
            LegendRange::Auto(0.0, 10.0),
            LegendRange::Locked(1.0, 5.0),
            LegendRange::Unknown,
        ] {
            let out = run_visuals_frame(&ctx, &mut state, legend, vec![]);
            assert!(!out.shapes.is_empty());
        }
    }

    #[test]
    fn visuals_combo_boxes_and_sliders_link_accesskit_labels() {
        let preset = &hive_core::builtin_presets()[0];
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
