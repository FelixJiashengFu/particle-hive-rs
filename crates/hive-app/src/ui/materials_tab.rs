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
    let config = &state.sim.effective_config;
    let options = &mut state.analytics.materials;
    let matching = cache.materials.as_ref().filter(|r| r.options == *options);
    if section_header_with_csv(
        ui,
        lang.tr("8. 材料形貌", "8. Material morphology"),
        None,
        matching.is_some(),
        lang,
    ) {
        *action = AnalyticsAction::SaveMaterialsCsv;
    }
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
        for (i, axis) in AXES
            .iter()
            .enumerate()
            .take(if config.simulation.three_dimensions {
                3
            } else {
                2
            })
        {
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
    if let Some(err) = &cache.materials_error {
        ui.colored_label(rose(), err);
    }
    let Some(result) = cache.materials.as_ref().filter(|r| r.options == *options) else {
        ui.weak(lang.tr(
            "选两种组分比较近邻与界面，或选同一物种统计团簇。",
            "Choose two species for contacts and interfaces, or the same species for aggregates.",
        ));
        return;
    };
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
            if options.species_a != options.species_b {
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
        if options.species_a != options.species_b {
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
    composition_profile(ui, lang, result);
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
