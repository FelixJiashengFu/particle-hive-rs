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

/// Renders the Presets tab and returns the newly selected preset if clicked.
pub fn show_presets_tab(
    ui: &mut Ui,
    lang: UiLang,
    active_preset_id: Option<&str>,
) -> Option<&'static PresetInfo> {
    section_header(
        ui,
        lang.tr("精选科学仿真预设 (10)", "Curated Scientific Presets (10)"),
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

    let mut chosen: Option<&'static PresetInfo> = None;

    ScrollArea::vertical()
        .id_salt("presets_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for meta in preset_meta_cache() {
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
        });

    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
