use egui::{epaint::CornerRadius, Color32, Frame, Margin, Rect, RichText, Stroke, Ui};
use hive_analytics::{ClusterResult, OrderMetrics};
use hive_core::ParticleSnapshot;

use crate::app_state::{InteractiveTool, StudioState};
use crate::ui::i18n::{tool_label, UiLang};
use crate::ui::theme::{
    pill_badge, ACCENT_CYAN, ACCENT_CYAN_DIM, ACCENT_EMERALD, ACCENT_EMERALD_DIM, BG_CARD,
    BORDER_STRONG, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

/// Draws the floating particle inspection HUD card and bottom viewport hint bar inside `viewport_rect`.
pub fn show_viewport_overlays(
    ui: &mut Ui,
    viewport_rect: Rect,
    state: &mut StudioState,
    snapshot: Option<&ParticleSnapshot>,
    order: Option<&OrderMetrics>,
    clusters: Option<&ClusterResult>,
) {
    let lang = state.lang;

    // 1. Selected Particle Inspection Card (top-left of viewport)
    if let (Some(sel_oid), Some(snap)) = (state.selected_orig_id, snapshot) {
        if let Some(idx) = snap.orig_ids.iter().position(|&oid| oid == sel_oid) {
            let type_id = snap.types.get(idx).copied().unwrap_or(0) as usize;
            let sp_name = snap
                .species_names
                .get(type_id)
                .map(String::as_str)
                .unwrap_or("Unknown");
            let pos = snap.positions[idx];
            let vel = snap.velocities[idx];
            let frc = snap.forces[idx];
            let speed = (vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]).sqrt();
            let fmag = (frc[0] * frc[0] + frc[1] * frc[1] + frc[2] * frc[2]).sqrt();
            let pe = snap.potential_energies.get(idx).copied().unwrap_or(0.0);
            let local_n = snap.local_counts.get(idx).copied().unwrap_or(0.0);

            let cluster_str = if let Some(cl) = clusters {
                match cl.assignments_by_orig_id.get(sel_oid as usize).copied() {
                    Some(c) if c >= 0 => format!("#{c}"),
                    _ => lang.tr("噪声 (-1)", "Noise (-1)").to_string(),
                }
            } else if let Some(cids) = &snap.cluster_ids {
                match cids.get(idx).copied() {
                    Some(c) if c != u32::MAX => format!("#{c}"),
                    _ => lang.tr("未分配", "Unassigned").to_string(),
                }
            } else {
                lang.tr("未分配", "Unassigned").to_string()
            };

            let order_str = if let Some(ord) = order {
                if snap.is_3d {
                    let q4 = ord.per_particle_q4.get(idx).copied().unwrap_or(0.0);
                    let q6 = ord.per_particle_q6.get(idx).copied().unwrap_or(0.0);
                    format!("q4={q4:.3}, q6={q6:.3}")
                } else {
                    let p4 = ord.per_particle_psi4.get(idx).copied().unwrap_or(0.0);
                    let p6 = ord.per_particle_psi6.get(idx).copied().unwrap_or(0.0);
                    format!("psi4={p4:.3}, psi6={p6:.3}")
                }
            } else {
                lang.tr("暂无", "n/a").to_string()
            };

            let sp_color = state
                .effective_config
                .species_def(type_id)
                .map(|d| d.color_rgba())
                .unwrap_or([1.0, 1.0, 1.0, 1.0]);
            let swatch = Color32::from_rgba_unmultiplied(
                (sp_color[0] * 255.0) as u8,
                (sp_color[1] * 255.0) as u8,
                (sp_color[2] * 255.0) as u8,
                255,
            );

            egui::Area::new(egui::Id::unique("particle_inspect_hud"))
                .fixed_pos(viewport_rect.left_top() + egui::vec2(12.0, 12.0))
                .interactable(true)
                .show(ui.ctx(), |ui| {
                    Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(15, 22, 33, 232))
                        .stroke(Stroke::new(1.0, ACCENT_CYAN))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_min_width(250.0);
                            ui.horizontal(|ui| {
                                let (dot_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(10.0, 10.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().circle_filled(dot_rect.center(), 5.0, swatch);
                                let title = match lang {
                                    UiLang::Zh => format!("粒子 #{sel_oid} ({sp_name})"),
                                    UiLang::En => format!("Particle #{sel_oid} ({sp_name})"),
                                };
                                ui.label(RichText::new(title).strong().color(ACCENT_CYAN));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("✕").clicked() {
                                            state.selected_orig_id = None;
                                        }
                                    },
                                );
                            });
                            ui.separator();
                            egui::Grid::new("inspect_hud_grid")
                                .num_columns(2)
                                .spacing([10.0, 3.0])
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(lang.tr("坐标", "Pos"))
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "({:.2}, {:.2}, {:.2})",
                                            pos[0], pos[1], pos[2]
                                        ))
                                        .size(11.0)
                                        .monospace()
                                        .color(TEXT_PRIMARY),
                                    );
                                    ui.end_row();

                                    ui.label(
                                        RichText::new(lang.tr("速度", "Vel"))
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "({:.2}, {:.2}, {:.2}) |v|={speed:.2}",
                                            vel[0], vel[1], vel[2]
                                        ))
                                        .size(11.0)
                                        .monospace()
                                        .color(TEXT_PRIMARY),
                                    );
                                    ui.end_row();

                                    ui.label(
                                        RichText::new(lang.tr("受力", "Force"))
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "({:.1}, {:.1}, {:.1}) |F|={fmag:.1}",
                                            frc[0], frc[1], frc[2]
                                        ))
                                        .size(11.0)
                                        .monospace()
                                        .color(TEXT_PRIMARY),
                                    );
                                    ui.end_row();

                                    ui.label(
                                        RichText::new(lang.tr("势能", "PE"))
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.label(
                                        RichText::new(format!("{pe:.4}"))
                                            .size(11.0)
                                            .monospace()
                                            .color(TEXT_PRIMARY),
                                    );
                                    ui.end_row();

                                    ui.label(
                                        RichText::new(lang.tr("局部配位数", "Neighbors"))
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.label(
                                        RichText::new(format!("{local_n:.2}"))
                                            .size(11.0)
                                            .monospace()
                                            .color(TEXT_PRIMARY),
                                    );
                                    ui.end_row();

                                    ui.label(
                                        RichText::new(lang.tr("簇编号", "Cluster"))
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.label(
                                        RichText::new(&cluster_str)
                                            .size(11.0)
                                            .monospace()
                                            .color(TEXT_PRIMARY),
                                    );
                                    ui.end_row();

                                    ui.label(
                                        RichText::new(lang.tr("序参量", "Order"))
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.label(
                                        RichText::new(&order_str)
                                            .size(11.0)
                                            .monospace()
                                            .color(ACCENT_EMERALD),
                                    );
                                    ui.end_row();
                                });
                        });
                });
        }
    }

    // 2. Bottom Viewport Status / Controls Bar
    egui::Area::new(egui::Id::unique("viewport_bottom_hud"))
        .fixed_pos(viewport_rect.left_bottom() + egui::vec2(10.0, -32.0))
        .interactable(false)
        .show(ui.ctx(), |ui| {
            Frame::new()
                .fill(Color32::from_rgba_unmultiplied(
                    BG_CARD.r(),
                    BG_CARD.g(),
                    BG_CARD.b(),
                    205,
                ))
                .stroke(Stroke::new(1.0, BORDER_STRONG))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        pill_badge(
                            ui,
                            tool_label(lang, state.active_tool),
                            ACCENT_CYAN,
                            ACCENT_CYAN_DIM,
                        );
                        let hint = match state.active_tool {
                            InteractiveTool::Orbit => {
                                if state.effective_config.simulation.three_dimensions {
                                    lang.tr(
                                        "左键旋转 | 右键平移 | 滚轮缩放 | 点击粒子查看属性 | 拖入 .yml 热加载",
                                        "LMB: Orbit  |  RMB/MMB: Pan  |  Scroll: Zoom  |  Click: Inspect  |  Drop .yml to load",
                                    )
                                } else {
                                    lang.tr(
                                        "拖拽平移 | 滚轮缩放 | 点击粒子查看属性 | 拖入 .yml 热加载",
                                        "Drag: Pan  |  Scroll: Zoom  |  Click: Inspect  |  Drop .yml to load",
                                    )
                                }
                            }
                            InteractiveTool::Inspect => lang.tr(
                                "点击粒子查看实时属性  |  右键拖拽调整视角",
                                "Click particle to inspect properties  |  RMB: Orbit/Pan",
                            ),
                            _ if state.active_tool.is_brush() => lang.tr(
                                "左键按住拖拽施加画刷  |  滚轮调节半径  |  右键旋转/平移",
                                "Hold + Drag LMB: Apply brush  |  Scroll: Adjust brush radius  |  RMB: Orbit/Pan",
                            ),
                            _ => "",
                        };
                        ui.label(RichText::new(hint).size(10.5).color(TEXT_SECONDARY));
                        if state.effective_config.simulation.three_dimensions {
                            pill_badge(ui, "3D", ACCENT_CYAN, ACCENT_CYAN_DIM);
                        } else {
                            pill_badge(ui, "2D", ACCENT_EMERALD, ACCENT_EMERALD_DIM);
                        }
                    });
                });
        });
}
