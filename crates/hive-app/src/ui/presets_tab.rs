use std::sync::OnceLock;

use egui::{RichText, ScrollArea, Ui};
use hive_core::{builtin_presets, parse_yaml_config, PresetInfo};

use crate::ui::glass;
use crate::ui::i18n::{preset_text, UiLang};
use crate::ui::theme::{
    accent, accent_dim, amber, amber_dim, card_frame, emerald, emerald_dim, pill_badge,
    section_header, strong, text_muted, text_primary, text_secondary, wash,
};

struct PresetCardMeta {
    preset: &'static PresetInfo,
    search_text: String,
    is_3d: bool,
    count: u32,
    species_count: usize,
    force_summary: String,
    has_anneal: bool,
    has_bonds: bool,
}

fn preset_meta_cache() -> &'static [PresetCardMeta] {
    static CACHE: OnceLock<Vec<PresetCardMeta>> = OnceLock::new();
    CACHE.get_or_init(|| {
        builtin_presets()
            .iter()
            .map(|preset| {
                if let Ok(cfg) = parse_yaml_config(preset.yaml) {
                    let mut kinds: Vec<&'static str> = Vec::new();
                    for rule in &cfg.pairwise {
                        let name = rule.kind.canonical_name();
                        if !kinds.contains(&name) {
                            kinds.push(name);
                        }
                    }
                    for rule in &cfg.three_body {
                        let name = rule.kind.canonical_name();
                        if !kinds.contains(&name) {
                            kinds.push(name);
                        }
                    }
                    for rule in &cfg.individual {
                        let name = rule.kind.canonical_name();
                        if !kinds.contains(&name) {
                            kinds.push(name);
                        }
                    }
                    let force_summary = if kinds.is_empty() {
                        "free gas".to_string()
                    } else {
                        kinds.join(" + ")
                    };
                    PresetCardMeta {
                        preset,
                        search_text: build_search_text(preset, &force_summary),
                        is_3d: cfg.simulation.three_dimensions,
                        count: cfg.simulation.count,
                        species_count: cfg.species_count(),
                        force_summary,
                        has_anneal: !cfg.annealing.is_empty(),
                        has_bonds: !cfg.bond_rules.is_empty(),
                    }
                } else {
                    PresetCardMeta {
                        preset,
                        search_text: build_search_text(preset, "yaml"),
                        is_3d: false,
                        count: 0,
                        species_count: 0,
                        force_summary: "yaml".to_string(),
                        has_anneal: false,
                        has_bonds: false,
                    }
                }
            })
            .collect()
    })
}

/// Cache all display languages so a language switch keeps search results stable.
fn build_search_text(preset: &PresetInfo, force_summary: &str) -> String {
    let mut text = format!("{} {force_summary}", preset.id);
    for lang in [UiLang::En, UiLang::Zh, UiLang::Uk] {
        let (title, summary) = preset_text(lang, preset.id, preset.name, preset.summary);
        text.push_str(&format!(" {title} {summary}"));
    }
    if matches!(
        preset.id,
        "15_electrolyte_dilute" | "16_electrolyte_concentrated" | "17_dynamic_ion_traps"
    ) {
        text.push_str(" battery batteries electrolyte lithium 电池 电解液 锂离子 батарея батареї акумулятор електроліт");
    }
    if preset.id.contains("_oled_") {
        text.push_str(" organic light-emitting diode organic semiconductor 有机发光二极管 有机半导体 органічний світлодіод");
    }
    text.to_lowercase()
}

pub(super) fn preset_search_text(preset: &PresetInfo) -> &'static str {
    preset_meta_cache()
        .iter()
        .find(|meta| meta.preset.id == preset.id)
        .map(|meta| meta.search_text.as_str())
        .unwrap_or(preset.id)
}

fn query_terms(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

fn matches_query(meta: &PresetCardMeta, terms: &[String]) -> bool {
    terms.iter().all(|term| meta.search_text.contains(term))
}

/// Renders the Presets tab and returns the newly selected preset if clicked.
pub fn show_presets_tab(
    ui: &mut Ui,
    lang: UiLang,
    active_preset_id: Option<&str>,
) -> Option<&'static PresetInfo> {
    section_header(
        ui,
        &format!(
            "{} ({})",
            lang.tr("精选科学仿真预设", "Curated Scientific Presets"),
            builtin_presets().len()
        ),
    );
    ui.label(
        RichText::new(lang.tr(
            "点击任意预设卡片即可在 GPU 上初始化模拟并重置相机视角。",
            "Click any preset card to initialize the GPU simulation and reset camera.",
        ))
        .size(11.5)
        .color(text_secondary()),
    );
    ui.add_space(4.0);

    let search_id = egui::Id::unique("builtin_preset_search");
    let mut query = ui
        .ctx()
        .data_mut(|data| data.get_temp::<String>(search_id).unwrap_or_default());
    let width = ui.available_width();
    let search_label = lang.tr(
        "搜索预设（ID、名称或力场）",
        "Search presets (ID, name or force)",
    );
    let search = ui.add(
        egui::TextEdit::singleline(&mut query)
            .hint_text(search_label)
            .desired_width(width),
    );
    glass::a11y_name(&search, search_label);
    if search.changed() {
        ui.ctx()
            .data_mut(|data| data.insert_temp(search_id, query.clone()));
    }
    ui.add_space(4.0);
    let terms = query_terms(&query);
    let mut chosen: Option<&'static PresetInfo> = None;

    ScrollArea::vertical()
        .id_salt("presets_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut any_visible = false;
            for meta in preset_meta_cache()
                .iter()
                .filter(|meta| matches_query(meta, &terms))
            {
                any_visible = true;
                let is_active = active_preset_id == Some(meta.preset.id);
                let (title, summary) =
                    preset_text(lang, meta.preset.id, meta.preset.name, meta.preset.summary);

                let resp = card_frame(is_active)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            // Badges take the right; the title gets what is left, truncated.
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if meta.is_3d {
                                        pill_badge(ui, "3D", accent(), accent_dim());
                                    } else {
                                        pill_badge(ui, "2D", emerald(), emerald_dim());
                                    }
                                    if meta.has_anneal {
                                        pill_badge(
                                            ui,
                                            lang.tr("退火", "ANNEAL"),
                                            amber(),
                                            amber_dim(),
                                        );
                                    }
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(title).strong().size(13.5).color(
                                                        if is_active {
                                                            accent()
                                                        } else {
                                                            text_primary()
                                                        },
                                                    ),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(title);
                                        },
                                    );
                                },
                            );
                        });

                        ui.horizontal_wrapped(|ui| {
                            let sp_unit = lang.tr("物种", "sp");
                            let bonds_tag = if meta.has_bonds {
                                lang.tr("  |  成键", "  |  bonds")
                            } else {
                                ""
                            };
                            ui.label(
                                RichText::new(format!(
                                    "N={}  |  {} {sp_unit}  |  {}{}",
                                    meta.count, meta.species_count, meta.force_summary, bonds_tag
                                ))
                                .size(11.0)
                                .monospace()
                                .color(accent().linear_multiply(0.85)),
                            );
                        });

                        ui.label(RichText::new(summary).size(11.5).color(text_secondary()));

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(meta.preset.id)
                                    .size(10.0)
                                    .monospace()
                                    .color(text_muted()),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let btn_label = if is_active {
                                        lang.tr("当前预设 · 重载", "Active / Reload")
                                    } else {
                                        lang.tr("载入预设", "Load Preset")
                                    };
                                    // Render as a non-focusable badge inside the clickable card
                                    // so each preset card has a single keyboard focus stop.
                                    egui::Frame::new()
                                        .fill(if is_active { accent_dim() } else { wash(18) })
                                        .stroke(egui::Stroke::new(
                                            1.0,
                                            if is_active {
                                                accent().gamma_multiply(0.75)
                                            } else {
                                                wash(28)
                                            },
                                        ))
                                        .corner_radius(egui::CornerRadius::same(7))
                                        .inner_margin(egui::Margin::symmetric(8, 2))
                                        .show(ui, |ui| {
                                            ui.label(RichText::new(btn_label).size(11.5).color(
                                                if is_active { strong() } else { accent() },
                                            ));
                                        });
                                },
                            );
                        });
                    })
                    .response;

                let card_resp = resp
                    .interact(egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let action_suffix = if is_active {
                    lang.tr("当前预设 · 重载", "Active / Reload")
                } else {
                    lang.tr("载入预设", "Load Preset")
                };
                glass::a11y_selected(
                    &card_resp,
                    egui::Role::Button,
                    is_active,
                    format!("{title} — {action_suffix}"),
                );
                glass::paint_focus_ring_rect(ui.painter(), &card_resp, card_resp.rect, 14.0);
                if card_resp.clicked() {
                    chosen = Some(meta.preset);
                }
                ui.add_space(4.0);
            }
            if !any_visible {
                ui.label(lang.tr("没有匹配的预设", "No matching presets"));
            }
        });

    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_metadata_and_search_cover_every_registered_model() {
        let cache = preset_meta_cache();
        assert_eq!(cache.len(), builtin_presets().len());
        for meta in cache {
            let cfg = parse_yaml_config(meta.preset.yaml).unwrap();
            assert_eq!(meta.count, cfg.simulation.count, "{}", meta.preset.id);
            assert_eq!(meta.species_count, cfg.species_count());
            assert_eq!(meta.is_3d, cfg.simulation.three_dimensions);
            assert_eq!(meta.has_anneal, !cfg.annealing.is_empty());
            assert_eq!(meta.has_bonds, !cfg.bond_rules.is_empty());
            assert!(matches_query(meta, &query_terms(meta.preset.id)));
            assert!(matches_query(meta, &query_terms("   ")));
            for lang in [UiLang::En, UiLang::Zh, UiLang::Uk] {
                let (title, summary) =
                    preset_text(lang, meta.preset.id, meta.preset.name, meta.preset.summary);
                assert!(matches_query(meta, &query_terms(title)));
                assert!(matches_query(meta, &query_terms(summary)));
            }
        }
        for query in ["battery", "BATTERY", "电池", "батаре", "акумулятор"] {
            let ids: Vec<_> = cache
                .iter()
                .filter(|meta| matches_query(meta, &query_terms(query)))
                .map(|meta| meta.preset.id)
                .collect();
            assert_eq!(
                ids,
                [
                    "15_electrolyte_dilute",
                    "16_electrolyte_concentrated",
                    "17_dynamic_ion_traps"
                ]
            );
        }
        for query in [
            "OLED",
            "organic light-emitting diode",
            "有机发光二极管",
            "органічний світлодіод",
        ] {
            let ids: Vec<_> = cache
                .iter()
                .filter(|meta| matches_query(meta, &query_terms(query)))
                .map(|meta| meta.preset.id)
                .collect();
            assert_eq!(
                ids,
                [
                    "18_oled_host_guest",
                    "19_oled_bilayer_interface",
                    "20_oled_emitter_aggregation"
                ]
            );
        }
        let ids: Vec<_> = cache
            .iter()
            .filter(|meta| matches_query(meta, &query_terms("17 lithium")))
            .map(|meta| meta.preset.id)
            .collect();
        assert_eq!(ids, ["17_dynamic_ion_traps"]);
    }

    #[test]
    fn search_exposes_last_preset_as_a_focusable_localized_card() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let preset = builtin_presets().last().unwrap();
        let query = preset.id.to_string();
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("builtin_preset_search"), query.clone()));
        let mut out = ctx.run_ui(Default::default(), |ui| {
            show_presets_tab(ui, UiLang::Uk, Some(preset.id));
        });
        out.textures_delta.clear();
        let update = out.platform_output.accesskit_update.unwrap();
        let buttons: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::Role::Button)
            .collect();
        assert_eq!(buttons.len(), 1);
        let title = preset_text(UiLang::Uk, preset.id, preset.name, preset.summary).0;
        assert!(buttons[0].1.label().unwrap().contains(title));
        assert_eq!(buttons[0].1.toggled(), Some(egui::accesskit::Toggled::True));
        let mut next = ctx.run_ui(Default::default(), |ui| {
            show_presets_tab(ui, UiLang::En, Some(preset.id));
        });
        next.textures_delta.clear();
        assert_eq!(
            ctx.data_mut(|data| data.get_temp::<String>(egui::Id::unique("builtin_preset_search"))),
            Some(query)
        );
    }

    #[test]
    fn preset_cards_have_single_focusable_button_per_card_with_accesskit_labels() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let first_id = builtin_presets()[0].id;

        let mut out = ctx.run_ui(Default::default(), |ui| {
            let _ = show_presets_tab(ui, UiLang::En, Some(first_id));
        });
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("accesskit update");

        let buttons: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::Role::Button)
            .collect();
        // Exactly one button per built-in preset (no duplicate inner load button focus stop).
        assert_eq!(buttons.len(), builtin_presets().len());
        assert!(buttons.iter().any(|(_, n)| {
            n.label()
                .is_some_and(|l| l.contains(builtin_presets()[0].name) && l.contains("Active"))
                && n.toggled() == Some(egui::accesskit::Toggled::True)
        }));
        assert!(buttons
            .iter()
            .all(|(_, n)| n.label().is_some_and(|l| !l.is_empty())));
    }

    #[test]
    fn preset_search_input_emits_localized_accesskit_name() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();

        for (lang, expected) in [
            (UiLang::En, "Search presets (ID, name or force)"),
            (UiLang::Zh, "搜索预设（ID、名称或力场）"),
        ] {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let _ = show_presets_tab(ui, lang, None);
            });
            out.textures_delta.clear();
            let update = out
                .platform_output
                .accesskit_update
                .expect("accesskit update");
            let (_, search_node) = update
                .nodes
                .iter()
                .find(|(_, n)| n.role() == egui::Role::TextInput)
                .expect("preset search TextInput node");
            assert_eq!(search_node.label(), Some(expected));
        }
    }
}
