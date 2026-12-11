use egui::{Color32, CornerRadius, RichText, Stroke, Ui, Vec2};

use crate::app_state::StudioState;
use crate::ui::theme::{accent, accent_dim, compact_button, text_muted, text_primary, wash};

/// Interactive species visibility toggle chips (click to hide/show, Alt-click to isolate).
pub(super) fn species_legend(ui: &mut Ui, state: &mut StudioState) {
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
            let (fill, border) = if visible {
                (accent_dim(), accent().linear_multiply(0.55))
            } else {
                (wash(10), wash(28))
            };
            let frame_resp = egui::Frame::NONE
                .fill(fill)
                .stroke(Stroke::new(1.0, border))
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
