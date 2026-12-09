//! The particle inspector: a glass card at the top left of the viewport with the live state of
//! the selected particle, a Follow toggle and a close button.

use egui::{Align2, Color32, Id, Pos2, RichText, Vec2};
use hive_analytics::{ClusterResult, OrderMetrics};
use hive_core::ParticleSnapshot;
use hive_gpu::InspectedParticle;

use crate::app_state::StudioState;
use crate::ui::glass::{self, GlassKind};
use crate::ui::i18n::UiLang;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{accent, emerald, strong, text_muted, text_primary};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectAction {
    None,
    Close,
    ToggleFollow,
    PrevParticle,
    NextParticle,
}

/// The order parameter of particle `orig_id`, looked up by id: the metrics were computed on an
/// earlier snapshot, whose particle order (and count, after spawning) may differ from now.
pub fn order_for(
    order: &OrderMetrics,
    order_orig_ids: &[u32],
    orig_id: u32,
    is_3d: bool,
) -> Option<(f32, f32)> {
    let idx = order_orig_ids.iter().position(|&id| id == orig_id)?;
    if is_3d {
        Some((
            *order.per_particle_q4.get(idx)?,
            *order.per_particle_q6.get(idx)?,
        ))
    } else {
        Some((
            *order.per_particle_psi4.get(idx)?,
            *order.per_particle_psi6.get(idx)?,
        ))
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show_inspector(
    ctx: &egui::Context,
    anchor: Pos2,
    state: &StudioState,
    live_particle: Option<&InspectedParticle>,
    snapshot: Option<&ParticleSnapshot>,
    order: Option<&OrderMetrics>,
    order_orig_ids: &[u32],
    clusters: Option<&ClusterResult>,
) -> InspectAction {
    let lang = state.chrome.lang;
    let mut action = InspectAction::None;
    let Some(sel_oid) = state.tool.selected_orig_id else {
        return action;
    };
    let is_3d = state.sim.effective_config.simulation.three_dimensions;
    let (type_id, pos, vel, frc, pe, local_n) =
        if let Some(lp) = live_particle.filter(|p| p.orig_id == sel_oid) {
            let p = &lp.particle;
            let a = &lp.aux;
            (
                p.meta[0] as usize,
                [p.pos_radius[0], p.pos_radius[1], p.pos_radius[2]],
                [p.vel_inv_mass[0], p.vel_inv_mass[1], p.vel_inv_mass[2]],
                [p.force_pot[0], p.force_pot[1], p.force_pot[2]],
                p.force_pot[3],
                a.unwrapped_local[3],
            )
        } else if let Some(snap) = snapshot {
            let Some(idx) = snap.orig_ids.iter().position(|&oid| oid == sel_oid) else {
                return action;
            };
            (
                snap.types.get(idx).copied().unwrap_or(0) as usize,
                snap.positions[idx],
                snap.velocities[idx],
                snap.forces[idx],
                snap.potential_energies.get(idx).copied().unwrap_or(0.0),
                snap.local_counts.get(idx).copied().unwrap_or(0.0),
            )
        } else {
            return action;
        };
    let sp_name = state
        .sim
        .effective_config
        .particles
        .get(type_id)
        .map(|s| s.name.as_str())
        .or_else(|| {
            snapshot
                .and_then(|s| s.species_names.get(type_id))
                .map(String::as_str)
        })
        .unwrap_or("?");
    let speed = (vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]).sqrt();
    let fmag = (frc[0] * frc[0] + frc[1] * frc[1] + frc[2] * frc[2]).sqrt();
    let cluster_str = if let Some(cl) = clusters {
        match cl.assignments_by_orig_id.get(sel_oid as usize).copied() {
            Some(c) if c >= 0 => format!("#{c}"),
            _ => lang.tr("噪声", "noise").to_string(),
        }
    } else {
        "–".to_string()
    };
    let order_str = match order.and_then(|o| order_for(o, order_orig_ids, sel_oid, is_3d)) {
        Some((a, b)) if is_3d => format!("q₄ {a:.3}  q₆ {b:.3}"),
        Some((a, b)) => format!("ψ₄ {a:.3}  ψ₆ {b:.3}"),
        None => "–".to_string(),
    };
    let sp_color = state
        .sim
        .effective_config
        .species_def(type_id)
        .map(|d| d.color_rgba())
        .unwrap_or([1.0, 1.0, 1.0, 1.0]);
    let swatch = Color32::from_rgb(
        (sp_color[0] * 255.0) as u8,
        (sp_color[1] * 255.0) as u8,
        (sp_color[2] * 255.0) as u8,
    );

    glass::floating(
        ctx,
        Id::unique("particle_inspector"),
        Align2::LEFT_TOP,
        anchor,
        GlassKind::Panel,
        Some(18.0),
        egui::Margin::symmetric(14, 10),
        1.0,
        |ui| {
            ui.set_width(292.0);
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 5.5, swatch);
                let title = match lang {
                    UiLang::Zh => format!("粒子 #{sel_oid} · {sp_name}"),
                    UiLang::En => format!("Particle #{sel_oid} · {sp_name}"),
                };
                ui.label(RichText::new(title).strong().size(13.5).color(strong()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close_tip = lang.tr("取消选中 (Esc)", "Deselect (Esc)");
                    if glass::icon_button(ui, 24.0, false, close_tip, |p, r, c| {
                        icons::paint(p, Icon::Close, r, c)
                    })
                    .on_hover_text(close_tip)
                    .clicked()
                    {
                        action = InspectAction::Close;
                    }
                    let follow_tip = lang.tr("相机跟随 (G)", "Camera follows (G)");
                    if glass::icon_button(
                        ui,
                        24.0,
                        state.chrome.follow_selected,
                        follow_tip,
                        |p, r, c| icons::paint(p, Icon::Follow, r, c),
                    )
                    .on_hover_text(follow_tip)
                    .clicked()
                    {
                        action = InspectAction::ToggleFollow;
                    }
                    let next_tip = lang.tr("下一个粒子 (N)", "Next particle (N)");
                    if glass::icon_button(ui, 24.0, false, next_tip, |p, r, c| {
                        icons::paint(p, Icon::ChevronRight, r, c)
                    })
                    .on_hover_text(next_tip)
                    .clicked()
                    {
                        action = InspectAction::NextParticle;
                    }
                    let prev_tip = lang.tr("上一个粒子 (Shift+N)", "Previous particle (Shift+N)");
                    if glass::icon_button(ui, 24.0, false, prev_tip, |p, r, c| {
                        icons::paint(p, Icon::ChevronLeft, r, c)
                    })
                    .on_hover_text(prev_tip)
                    .clicked()
                    {
                        action = InspectAction::PrevParticle;
                    }
                });
            });
            ui.add_space(4.0);
            let key = |s: &str| RichText::new(s.to_string()).size(11.5).color(text_muted());
            let val = |s: String| {
                RichText::new(s)
                    .size(11.5)
                    .monospace()
                    .color(text_primary())
            };
            egui::Grid::new("inspector_grid")
                .num_columns(2)
                .spacing([12.0, 3.0])
                .show(ui, |ui| {
                    ui.label(key(lang.tr("坐标", "Position")));
                    ui.label(val(format!("{:.2}, {:.2}, {:.2}", pos[0], pos[1], pos[2])));
                    ui.end_row();
                    ui.label(key(lang.tr("速度", "Velocity")));
                    ui.label(val(format!("|v| {speed:.3}")));
                    ui.end_row();
                    ui.label(key(lang.tr("受力", "Force")));
                    ui.label(val(format!("|F| {fmag:.2}")));
                    ui.end_row();
                    ui.label(key(lang.tr("势能", "Potential")));
                    ui.label(val(format!("{pe:.4}")));
                    ui.end_row();
                    ui.label(key(lang.tr("局部配位数", "Neighbours")));
                    ui.label(val(format!("{local_n:.2}")));
                    ui.end_row();
                    ui.label(key(lang.tr("簇编号", "Cluster")));
                    ui.label(val(cluster_str.clone()));
                    ui.end_row();
                    ui.label(key(lang.tr("序参量", "Order")));
                    ui.label(
                        RichText::new(&order_str)
                            .size(11.5)
                            .monospace()
                            .color(emerald()),
                    );
                    ui.end_row();
                });
            if state.chrome.follow_selected {
                ui.label(
                    RichText::new(lang.tr("● 相机正在跟随", "● Camera is following"))
                        .size(11.0)
                        .color(accent()),
                );
            }
        },
    );
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_lookup_uses_ids_not_indices() {
        let order = OrderMetrics {
            psi4_global: 0.0,
            psi6_global: 0.0,
            q4_global: 0.0,
            q6_global: 0.0,
            per_particle_psi4: vec![0.1, 0.2, 0.3],
            per_particle_psi6: vec![0.4, 0.5, 0.6],
            per_particle_q4: Vec::new(),
            per_particle_q6: Vec::new(),
        };
        // Computed on a snapshot holding particles 0, 1 and 5 (2..=4 were spawned later).
        let ids = [0, 1, 5];
        assert_eq!(order_for(&order, &ids, 5, false), Some((0.3, 0.6)));
        assert_eq!(order_for(&order, &ids, 2, false), None);
    }
}
