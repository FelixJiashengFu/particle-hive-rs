use egui::{Color32, ComboBox, DragValue, RichText, Ui};
use egui_plot::{Legend, Line, Plot};
use hive_analytics::MaterialMorphology;
use hive_core::SpeciesSpec;

use super::analytics_tab::{section_header_with_csv, AnalyticsAction, AnalyticsCache};
use super::i18n::UiLang;
use super::math::{formula, formula_styled};
use super::theme::{accent, card_frame, rose, text_muted};
use crate::app_state::StudioState;

const AXES: [&str; 3] = ["x", "y", "z"];

pub(super) fn materials_section(
    ui: &mut Ui,
    state: &mut StudioState,
    cache: &AnalyticsCache,
    action: &mut AnalyticsAction,
) {
    let lang = state.chrome.lang;
    let matching = cache
        .materials
        .as_ref()
        .filter(|r| r.options == state.analytics.materials);
    if section_header_with_csv(
        ui,
        lang.tr("8. 材料形貌", "8. Material morphology"),
        None,
        matching.is_some(),
        lang,
    ) {
        *action = AnalyticsAction::SaveMaterialsCsv;
    }

    materials_controls(ui, state, cache, action);

    if let Some(err) = &cache.materials_error {
        ui.colored_label(rose(), err);
    }
    let Some(result) = cache
        .materials
        .as_ref()
        .filter(|r| r.options == state.analytics.materials)
    else {
        ui.weak(lang.tr(
            "选两种组分比较近邻与界面，或选同一物种统计团簇。",
            "Choose two species for contacts and interfaces, or the same species for aggregates.",
        ));
        return;
    };

    materials_summary_card(
        ui,
        lang,
        state.analytics.materials.species_a == state.analytics.materials.species_b,
        result,
    );
    composition_profile(ui, lang, result);
}

fn materials_controls(
    ui: &mut Ui,
    state: &mut StudioState,
    cache: &AnalyticsCache,
    action: &mut AnalyticsAction,
) {
    let lang = state.chrome.lang;
    let config = &state.sim.effective_config;
    let options = &mut state.analytics.materials;

    ui.horizontal_wrapped(|ui| {
        species_picker(ui, "A", &mut options.species_a, &config.particles);
        species_picker(ui, "B", &mut options.species_b, &config.particles);
    });
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(lang.tr("近邻截断距离", "Contact cutoff"));
        ui.add(
            DragValue::new(&mut options.cutoff)
                .speed(0.05)
                .range(f32::MIN_POSITIVE..=f32::MAX),
        )
        .labelled_by(label.id);
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(lang.tr("剖面方向", "Profile axis"));
        let axis_count = if config.simulation.three_dimensions {
            3
        } else {
            2
        };
        for (i, axis) in AXES.iter().enumerate().take(axis_count) {
            ui.selectable_value(&mut options.axis, i, *axis);
        }
        let label = ui.label(lang.tr("分层数", "Slabs"));
        ui.add(DragValue::new(&mut options.bins).range(2..=400))
            .labelled_by(label.id);
    });
    if ui
        .add_enabled(
            cache.materials_pending.is_none(),
            egui::Button::new(if cache.materials_pending.is_some() {
                lang.tr("计算中…", "Computing…")
            } else {
                lang.tr("分析最近快照", "Analyze latest snapshot")
            }),
        )
        .clicked()
    {
        *action = AnalyticsAction::ComputeMaterials;
    }
}

fn materials_summary_card(
    ui: &mut Ui,
    lang: UiLang,
    same_species: bool,
    result: &MaterialMorphology,
) {
    ui.add_space(3.0);
    ui.label(
        RichText::new(format!(
            "{} {}   ·   A = {} ({})   ·   B = {} ({})",
            lang.tr("采样步", "Sample step"),
            result.step,
            result.species_a_name,
            result.count_a,
            result.species_b_name,
            result.count_b
        ))
        .small()
        .color(text_muted()),
    );
    card_frame(false).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(lang.tr("近邻对数", "Contact pairs"));
            formula(ui, &format!("n={}", result.pair_count));
        });
        ui.label(lang.tr("平均配位数", "Mean coordination"));
        ui.horizontal_wrapped(|ui| {
            let value = |v: Option<f64>| v.map_or_else(|| "—".to_owned(), |z| format!("{z:.3}"));
            formula_styled(
                ui,
                &format!("Z_{{AB}}={}", value(result.coordination_a)),
                15.0,
                accent(),
            )
            .on_hover_text(lang.tr("每个 A 的 B 近邻数", "B neighbors per A particle"));
            if !same_species {
                formula_styled(
                    ui,
                    &format!("Z_{{BA}}={}", value(result.coordination_b)),
                    15.0,
                    accent(),
                )
                .on_hover_text(lang.tr("每个 B 的 A 近邻数", "A neighbors per B particle"));
            }
        });
        if let (Some(n), Some(largest)) = (result.aggregate_count, result.largest_aggregate) {
            ui.label(format!(
                "{}  {n}     {}  {largest}",
                lang.tr("团簇数", "Aggregates"),
                lang.tr("最大团簇粒子数", "Largest aggregate size")
            ));
            ui.weak(lang.tr(
                "单个孤立粒子计为一个团簇。",
                "Each isolated particle counts as one aggregate.",
            ));
        }
        if !same_species {
            ui.horizontal_wrapped(|ui| {
                ui.label(lang.tr("剖面重叠度", "Profile overlap"));
                if let Some(value) = result.overlap {
                    formula_styled(ui, &format!("O={value:.3}"), 15.0, accent()).on_hover_ui(
                        |ui| {
                            formula(ui, r"O=\sum_i \mathrm{min}(p_{A,i},p_{B,i})");
                        },
                    );
                } else {
                    ui.label("—");
                }
            });
            ui.weak(lang.tr(
                "0 表示两条分布无共同分层，1 表示两条归一化分布相同。",
                "0 means no shared slabs. 1 means identical normalized profiles.",
            ));
        }
    });
}

fn species_picker(ui: &mut Ui, label: &'static str, choice: &mut usize, species: &[SpeciesSpec]) {
    ui.label(label);
    let selected = species.get(*choice).map_or("—", |sp| sp.name.as_str());
    ComboBox::from_id_salt(("material_species", label))
        .width(78.0)
        .selected_text(selected)
        .show_ui(ui, |ui| {
            for (index, entry) in species.iter().enumerate() {
                ui.selectable_value(choice, index, &entry.name);
            }
        });
}

fn composition_profile(ui: &mut Ui, lang: UiLang, result: &MaterialMorphology) {
    let axis = AXES[result.options.axis];
    Plot::new("materials_composition")
        .height(145.0)
        .legend(Legend::default())
        .x_axis_label(format!("{} ({axis})", lang.tr("位置", "Position")))
        .y_axis_label(lang.tr("粒子占比", "Particle fraction"))
        .include_y(0.0)
        .show(ui, |plot| {
            let series = [
                (
                    &result.species_a_name,
                    &result.bins_a,
                    result.count_a,
                    Color32::from_rgb(55, 161, 207),
                ),
                (
                    &result.species_b_name,
                    &result.bins_b,
                    result.count_b,
                    Color32::from_rgb(222, 138, 69),
                ),
            ];
            let series_count = if result.options.species_a == result.options.species_b {
                1
            } else {
                2
            };
            for (name, bins, total, color) in series.into_iter().take(series_count) {
                if total == 0 || bins.is_empty() {
                    continue;
                }
                let width = result.axis_length / bins.len() as f64;
                let points = bins
                    .iter()
                    .enumerate()
                    .flat_map(|(i, &n)| {
                        let left = result.axis_min + i as f64 * width;
                        let p = n as f64 / total as f64;
                        [[left, p], [left + width, p]]
                    })
                    .collect::<Vec<_>>();
                plot.line(
                    Line::new(name.as_str(), points)
                        .allow_band(false)
                        .color(color),
                );
            }
        });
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
  Solvent:
    count: 10
    mass: 1.0
    radius: 0.5
"#;
        StudioState::from_yaml(yaml, None, None, 42, UiLang::En).unwrap()
    }

    fn run_materials_frame(
        ctx: &egui::Context,
        state: &mut StudioState,
        cache: &AnalyticsCache,
        events: Vec<egui::Event>,
    ) -> (AnalyticsAction, egui::FullOutput) {
        let mut action = AnalyticsAction::None;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(420.0, 700.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                materials_section(ui, state, cache, &mut action);
            });
        });
        out.textures_delta.clear();
        (action, out)
    }

    fn find_node_center(out: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        let update = out.platform_output.accesskit_update.as_ref()?;
        let ppp = out.pixels_per_point;
        for (_, node) in &update.nodes {
            let matches = node.label().is_some_and(|l| l == label)
                || node.value().is_some_and(|v| v == label);
            if matches {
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
    fn headless_species_selection_and_analyze_action() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut state = test_state();
        let cache = AnalyticsCache::new();
        assert_eq!(state.analytics.materials.species_a, 0);
        assert_eq!(state.analytics.materials.species_b, 1);

        // Open species B combobox ("Guest") and select "Solvent" (index 2).
        let _ = run_materials_frame(&ctx, &mut state, &cache, vec![]);
        let (_, out) = run_materials_frame(&ctx, &mut state, &cache, vec![]);
        let guest_combo = find_node_center(&out, "Guest").expect("Species B combobox");
        let _ = run_materials_frame(&ctx, &mut state, &cache, click_events(guest_combo));
        let (_, popup_out) = run_materials_frame(&ctx, &mut state, &cache, vec![]);
        let solvent_opt = find_node_center(&popup_out, "Solvent").expect("Solvent option");
        let _ = run_materials_frame(&ctx, &mut state, &cache, click_events(solvent_opt));
        assert_eq!(state.analytics.materials.species_b, 2);

        // Click "Analyze latest snapshot" and verify AnalyticsAction::ComputeMaterials.
        let (_, out2) = run_materials_frame(&ctx, &mut state, &cache, vec![]);
        let analyze_btn =
            find_node_center(&out2, "Analyze latest snapshot").expect("Analyze button");
        let (action, _) = run_materials_frame(&ctx, &mut state, &cache, click_events(analyze_btn));
        assert_eq!(action, AnalyticsAction::ComputeMaterials);
    }

    #[test]
    fn headless_materials_summary_and_profile_render_for_distinct_and_same_species() {
        let ctx = egui::Context::default();
        let mut state = test_state();
        let mut cache = AnalyticsCache::new();

        // Distinct species (A != B)
        state.analytics.materials.species_a = 0;
        state.analytics.materials.species_b = 1;
        cache.materials = Some(MaterialMorphology {
            options: state.analytics.materials,
            step: 500,
            sim_time: 2.5,
            dimensions: 3,
            boundary: hive_core::BoundaryMode::Periodic,
            species_a_name: "Host".into(),
            species_b_name: "Guest".into(),
            count_a: 60,
            count_b: 40,
            pair_count: 180,
            coordination_a: Some(3.0),
            coordination_b: Some(4.5),
            aggregate_count: None,
            largest_aggregate: None,
            overlap: Some(0.75),
            axis_min: 0.0,
            axis_length: 20.0,
            bins_a: vec![15, 20, 15, 10],
            bins_b: vec![5, 15, 15, 5],
        });
        let (_, out_distinct) = run_materials_frame(&ctx, &mut state, &cache, vec![]);
        assert!(!out_distinct.shapes.is_empty());

        // Same species (A == B) with aggregates
        state.analytics.materials.species_b = 0;
        cache.materials = Some(MaterialMorphology {
            options: state.analytics.materials,
            step: 600,
            sim_time: 3.0,
            dimensions: 3,
            boundary: hive_core::BoundaryMode::Periodic,
            species_a_name: "Host".into(),
            species_b_name: "Host".into(),
            count_a: 60,
            count_b: 60,
            pair_count: 120,
            coordination_a: Some(4.0),
            coordination_b: Some(4.0),
            aggregate_count: Some(3),
            largest_aggregate: Some(42),
            overlap: None,
            axis_min: 0.0,
            axis_length: 20.0,
            bins_a: vec![15, 20, 15, 10],
            bins_b: vec![15, 20, 15, 10],
        });
        let (_, out_same) = run_materials_frame(&ctx, &mut state, &cache, vec![]);
        assert!(!out_same.shapes.is_empty());
    }
}
