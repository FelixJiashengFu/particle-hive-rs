use egui::{Color32, ComboBox, RichText, ScrollArea, Slider, Ui};
use egui_plot::{Bar, BarChart, Legend, Line, Plot, PlotPoints};
use hive_analytics::{
    ClusterResult, MsdTracker, OrderMetrics, RdfResult, ThermoHistory, VelocityHistogram,
};

use crate::app_state::StudioState;
use crate::ui::i18n::UiLang;
use crate::ui::theme::{
    card_frame, pill_badge, section_header, ACCENT_AMBER, ACCENT_AMBER_DIM, ACCENT_CYAN,
    ACCENT_CYAN_DIM, ACCENT_EMERALD, ACCENT_EMERALD_DIM, ACCENT_ROSE, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};

/// Cached analytics results displayed in the right-hand Analytics panel.
pub struct AnalyticsCache {
    pub thermo_history: ThermoHistory,
    pub velocity_hist: Option<VelocityHistogram>,
    pub rdf: Option<RdfResult>,
    pub msd_tracker: MsdTracker,
    pub order: Option<OrderMetrics>,
    /// `orig_id`s of the snapshot `order` was computed on, in its index order.
    pub order_orig_ids: Vec<u32>,
    pub clusters: Option<ClusterResult>,
    pub last_sample_step: u64,
    /// Total energy at the first sample after the last reset (for the NVE drift readout).
    pub energy_reference: Option<f64>,
}

impl Default for AnalyticsCache {
    fn default() -> Self {
        Self::new()
    }
}

impl AnalyticsCache {
    pub fn new() -> Self {
        Self {
            thermo_history: ThermoHistory::new(2048),
            velocity_hist: None,
            rdf: None,
            msd_tracker: MsdTracker::new(),
            order: None,
            order_orig_ids: Vec::new(),
            clusters: None,
            last_sample_step: 0,
            energy_reference: None,
        }
    }

    /// Stores order metrics with the ids of the snapshot they belong to.
    pub fn set_order(&mut self, order: OrderMetrics, snapshot: &hive_core::ParticleSnapshot) {
        self.order = Some(order);
        self.order_orig_ids = snapshot.orig_ids.clone();
    }

    /// Relative drift of the total energy since the reference sample, if there is one and the
    /// reference is not too close to zero to divide by.
    pub fn energy_drift(&self) -> Option<f64> {
        let e0 = self.energy_reference?;
        let e = self.thermo_history.latest()?.total_energy as f64;
        if !e.is_finite() || !e0.is_finite() || e0.abs() < 1e-6 {
            return None;
        }
        Some((e - e0) / e0.abs())
    }

    pub fn clear_all(&mut self) {
        self.thermo_history.clear();
        self.velocity_hist = None;
        self.rdf = None;
        self.msd_tracker.clear();
        self.order = None;
        self.order_orig_ids.clear();
        self.clusters = None;
        self.last_sample_step = 0;
        self.energy_reference = None;
    }
}

/// A y-range for plotted values that ignores rare huge spikes: the 2nd–98th percentile, padded
/// by 8 %, used only when the full range is more than 20 times wider than that (otherwise
/// `None`: the plot's own automatic bounds are fine).
pub fn robust_range(values: &[f64]) -> Option<(f64, f64)> {
    let mut v: Vec<f64> = values.iter().copied().filter(|x| x.is_finite()).collect();
    if v.len() < 8 {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    let (lo, hi) = (at(0.02), at(0.98));
    let full = v[v.len() - 1] - v[0];
    let core = (hi - lo).max(1e-9);
    if full <= core * 20.0 {
        return None;
    }
    let pad = core * 0.08;
    Some((lo - pad, hi + pad))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalyticsAction {
    None,
    ClearThermo,
    RefreshDistributions,
    ResetMsd,
    ComputeOrder,
    ComputeClusters,
    SaveClustersCsv,
}

const PAIR_PALETTE: [Color32; 6] = [
    Color32::from_rgb(56, 189, 248),
    Color32::from_rgb(245, 158, 11),
    Color32::from_rgb(16, 185, 129),
    Color32::from_rgb(244, 63, 94),
    Color32::from_rgb(168, 85, 247),
    Color32::from_rgb(251, 146, 60),
];

/// Renders all 5 scientific analytics plots & interactive DBSCAN controls.
pub fn show_analytics_tab(
    ui: &mut Ui,
    state: &mut StudioState,
    cache: &AnalyticsCache,
) -> AnalyticsAction {
    let mut action = AnalyticsAction::None;
    let lang = state.lang;

    ScrollArea::vertical()
        .id_salt("analytics_scroll")
        .show(ui, |ui| {
            // 1. Thermodynamics Time Series
            section_header(
                ui,
                lang.tr("1. 热力学曲线", "1. Thermodynamics Time-Series"),
            );
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut state.analytics.show_ke, lang.tr("动能 KE", "KE"));
                ui.checkbox(&mut state.analytics.show_pe, lang.tr("势能 PE", "PE"));
                ui.checkbox(&mut state.analytics.show_tot, lang.tr("总能 Etot", "Etot"));
                ui.checkbox(&mut state.analytics.show_temp, lang.tr("温度 T", "T"));
                ui.checkbox(&mut state.analytics.show_msqv, lang.tr("均方速度", "<v^2>"));
                ui.checkbox(&mut state.analytics.show_pressure, lang.tr("压强 P", "P"));
                if ui.small_button(lang.tr("清空", "Clear")).clicked() {
                    action = AnalyticsAction::ClearThermo;
                }
            });

            if let Some(latest) = cache.thermo_history.latest() {
                ui.label(
                    RichText::new(format!(
                        "T={:.3}  <v^2>={:.3}  P={:.3}  Etot={:.1}",
                        latest.temperature, latest.msqv, latest.pressure, latest.total_energy
                    ))
                    .size(11.0)
                    .monospace()
                    .color(ACCENT_CYAN),
                );
            }

            ui.checkbox(
                &mut state.analytics.robust_y,
                lang.tr("忽略初始尖峰（稳健纵轴）", "Ignore start-up spikes (robust y-axis)"),
            )
            .on_hover_text(lang.tr(
                "随机初始构型中重叠的粒子会让第一个样本的能量高出许多个数量级；纵轴改用 2%–98% 分位范围",
                "Overlapping particles in a random start can put the first sample many orders of magnitude off; the y-axis then spans the 2nd–98th percentile",
            ));
            let pts = cache.thermo_history.points();
            let robust = if state.analytics.robust_y {
                let mut shown: Vec<f64> = Vec::new();
                for p in pts {
                    let a = &state.analytics;
                    for (on, v) in [
                        (a.show_ke, p.kinetic_energy),
                        (a.show_pe, p.potential_energy),
                        (a.show_tot, p.total_energy),
                        (a.show_temp, p.temperature),
                        (a.show_msqv, p.msqv),
                        (a.show_pressure, p.pressure),
                    ] {
                        if on {
                            shown.push(v as f64);
                        }
                    }
                }
                robust_range(&shown)
            } else {
                None
            };
            Plot::new("thermo_plot")
                .height(150.0)
                .legend(Legend::default())
                .show(ui, |plot_ui| {
                    if let Some((lo, hi)) = robust {
                        plot_ui.set_plot_bounds_y(lo..=hi);
                    }
                    if state.analytics.show_ke {
                        let series: Vec<[f64; 2]> = pts
                            .iter()
                            .map(|p| [p.time, p.kinetic_energy as f64])
                            .collect();
                        plot_ui.line(
                            Line::new(lang.tr("动能 KE", "KE"), PlotPoints::new(series))
                                .color(ACCENT_CYAN),
                        );
                    }
                    if state.analytics.show_pe {
                        let series: Vec<[f64; 2]> = pts
                            .iter()
                            .map(|p| [p.time, p.potential_energy as f64])
                            .collect();
                        plot_ui.line(
                            Line::new(lang.tr("势能 PE", "PE"), PlotPoints::new(series))
                                .color(ACCENT_AMBER),
                        );
                    }
                    if state.analytics.show_tot {
                        let series: Vec<[f64; 2]> = pts
                            .iter()
                            .map(|p| [p.time, p.total_energy as f64])
                            .collect();
                        plot_ui.line(
                            Line::new(lang.tr("总能 Etot", "Etot"), PlotPoints::new(series))
                                .color(ACCENT_EMERALD),
                        );
                    }
                    if state.analytics.show_temp {
                        let series: Vec<[f64; 2]> =
                            pts.iter().map(|p| [p.time, p.temperature as f64]).collect();
                        plot_ui.line(
                            Line::new(lang.tr("温度 T", "T"), PlotPoints::new(series))
                                .color(ACCENT_ROSE),
                        );
                    }
                    if state.analytics.show_msqv {
                        let series: Vec<[f64; 2]> =
                            pts.iter().map(|p| [p.time, p.msqv as f64]).collect();
                        plot_ui.line(
                            Line::new(lang.tr("均方速度", "<v^2>"), PlotPoints::new(series))
                                .color(Color32::from_rgb(168, 85, 247)),
                        );
                    }
                    if state.analytics.show_pressure {
                        let series: Vec<[f64; 2]> =
                            pts.iter().map(|p| [p.time, p.pressure as f64]).collect();
                        plot_ui.line(
                            Line::new(lang.tr("压强 P", "P"), PlotPoints::new(series))
                                .color(Color32::from_rgb(251, 146, 60)),
                        );
                    }
                });

            // 2. Velocity Histogram + Maxwell-Boltzmann overlay
            section_header(
                ui,
                lang.tr(
                    "2. 速率分布 & Maxwell-Boltzmann",
                    "2. Velocity & Maxwell-Boltzmann",
                ),
            );
            ui.horizontal(|ui| {
                let mut bins = state.analytics.velocity_bins as u32;
                ui.label(lang.tr("分箱数", "Bins"));
                if ui.add(Slider::new(&mut bins, 12..=64)).changed() {
                    state.analytics.velocity_bins = bins as usize;
                    action = AnalyticsAction::RefreshDistributions;
                }
                if ui.small_button(lang.tr("刷新", "Refresh")).clicked() {
                    action = AnalyticsAction::RefreshDistributions;
                }
            });

            if let Some(vh) = &cache.velocity_hist {
                ui.label(
                    RichText::new(format!(
                        "<|v|>={:.3}   v_rms={:.3}",
                        vh.mean_speed, vh.rms_speed
                    ))
                    .size(11.0)
                    .monospace()
                    .color(TEXT_SECONDARY),
                );
                let width = if vh.bin_centers.len() >= 2 {
                    ((vh.bin_centers[1] - vh.bin_centers[0]) * 0.85) as f64
                } else {
                    0.2
                };
                let bars: Vec<Bar> = vh
                    .bin_centers
                    .iter()
                    .zip(vh.densities.iter())
                    .map(|(&x, &y)| Bar::new(x as f64, y as f64).width(width))
                    .collect();
                let mb_pts: Vec<[f64; 2]> = vh
                    .bin_centers
                    .iter()
                    .zip(vh.maxwell_boltzmann.iter())
                    .map(|(&x, &y)| [x as f64, y as f64])
                    .collect();

                Plot::new("velocity_plot")
                    .height(140.0)
                    .legend(Legend::default())
                    .show(ui, |plot_ui| {
                        plot_ui.bar_chart(
                            BarChart::new(lang.tr("速率分布 P(v)", "Speed P(v)"), bars)
                                .color(ACCENT_CYAN.linear_multiply(0.7)),
                        );
                        plot_ui.line(
                            Line::new(
                                lang.tr("Maxwell-Boltzmann 理论曲线", "Maxwell-Boltzmann"),
                                PlotPoints::new(mb_pts),
                            )
                            .color(ACCENT_AMBER)
                            .width(2.0),
                        );
                    });
            } else {
                ui.label(
                    RichText::new(lang.tr("正在采集速率样本...", "Collecting velocity samples..."))
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
            }

            // 3. Radial Distribution Function g(r)
            section_header(
                ui,
                lang.tr("3. 径向分布函数 g(r)", "3. Radial Distribution g(r)"),
            );
            ui.horizontal(|ui| {
                ui.label(lang.tr("截断半径 r_max", "r_max"));
                if ui
                    .add(Slider::new(&mut state.analytics.rdf_r_max, 4.0..=40.0))
                    .changed()
                {
                    action = AnalyticsAction::RefreshDistributions;
                }
            });
            ui.horizontal(|ui| {
                let mut bins = state.analytics.rdf_bins as u32;
                ui.label(lang.tr("分箱数", "Bins"));
                if ui.add(Slider::new(&mut bins, 24..=160)).changed() {
                    state.analytics.rdf_bins = bins as usize;
                    action = AnalyticsAction::RefreshDistributions;
                }
                ui.checkbox(
                    &mut state.analytics.rdf_show_pairs,
                    lang.tr("显示分对曲线", "Per-pair"),
                );
            });

            if let Some(rdf) = &cache.rdf {
                Plot::new("rdf_plot")
                    .height(145.0)
                    .legend(Legend::default())
                    .show(ui, |plot_ui| {
                        let total: Vec<[f64; 2]> = rdf
                            .r_bins
                            .iter()
                            .zip(rdf.total_gr.iter())
                            .map(|(&r, &g)| [r as f64, g as f64])
                            .collect();
                        plot_ui.line(
                            Line::new(
                                lang.tr("总径向分布 g(r)", "Total g(r)"),
                                PlotPoints::new(total),
                            )
                            .color(Color32::WHITE)
                            .width(2.0),
                        );
                        if state.analytics.rdf_show_pairs {
                            for (idx, (pair_name, vals)) in rdf.pair_gr.iter().enumerate() {
                                let pts: Vec<[f64; 2]> = rdf
                                    .r_bins
                                    .iter()
                                    .zip(vals.iter())
                                    .map(|(&r, &g)| [r as f64, g as f64])
                                    .collect();
                                let col = PAIR_PALETTE[idx % PAIR_PALETTE.len()];
                                plot_ui.line(Line::new(pair_name, PlotPoints::new(pts)).color(col));
                            }
                        }
                    });
            }

            // 4. Order Parameters & MSD(t)
            section_header(
                ui,
                lang.tr(
                    "4. 晶序参量 ψ₄/ψ₆/q₄/q₆ & 均方位移 MSD",
                    "4. Order Parameters & MSD(t)",
                ),
            );
            ui.horizontal(|ui| {
                ui.checkbox(
                    &mut state.analytics.auto_order,
                    lang.tr("自动计算序参量", "Auto Order"),
                );
                if ui
                    .small_button(lang.tr("计算序参量", "Compute Order"))
                    .clicked()
                {
                    action = AnalyticsAction::ComputeOrder;
                }
                if ui
                    .small_button(lang.tr("重置 MSD 起点", "Reset MSD t0"))
                    .clicked()
                {
                    action = AnalyticsAction::ResetMsd;
                }
            });

            card_frame(false).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some(ord) = &cache.order {
                    if state.effective_config.simulation.three_dimensions {
                        let txt = match lang {
                            UiLang::Zh => {
                                format!(
                                    "3D Steinhardt 序参量:  q4 = {:.4}   q6 = {:.4}",
                                    ord.q4_global, ord.q6_global
                                )
                            }
                            UiLang::En => {
                                format!(
                                    "3D Steinhardt:  q4 = {:.4}   q6 = {:.4}",
                                    ord.q4_global, ord.q6_global
                                )
                            }
                        };
                        ui.label(RichText::new(txt).size(11.5).monospace().color(ACCENT_CYAN));
                    } else {
                        let txt = match lang {
                            UiLang::Zh => {
                                format!(
                                    "2D 键取向序参量:  ψ4 = {:.4}   ψ6 = {:.4}",
                                    ord.psi4_global, ord.psi6_global
                                )
                            }
                            UiLang::En => {
                                format!(
                                    "2D Bond-Orient:  psi4 = {:.4}   psi6 = {:.4}",
                                    ord.psi4_global, ord.psi6_global
                                )
                            }
                        };
                        ui.label(RichText::new(txt).size(11.5).monospace().color(ACCENT_CYAN));
                    }
                } else {
                    ui.label(
                        RichText::new(lang.tr("尚未采样序参量", "Order metrics not yet sampled"))
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                }

                if let Some(msd) = cache.msd_tracker.latest() {
                    let txt = match lang {
                        UiLang::Zh => {
                            format!(
                                "均方位移 MSD = {:.4}   扩散系数 D = {:.5}",
                                msd.msd, msd.diffusion_coeff
                            )
                        }
                        UiLang::En => {
                            format!(
                                "MSD = {:.4}   Diffusion D = {:.5}",
                                msd.msd, msd.diffusion_coeff
                            )
                        }
                    };
                    ui.label(
                        RichText::new(txt)
                            .size(11.5)
                            .monospace()
                            .color(ACCENT_EMERALD),
                    );
                }
            });

            let msd_pts: Vec<[f64; 2]> = cache
                .msd_tracker
                .history()
                .iter()
                .map(|m| [m.time, m.msd as f64])
                .collect();
            Plot::new("msd_plot")
                .height(125.0)
                .legend(Legend::default())
                .show(ui, |plot_ui| {
                    plot_ui.line(
                        Line::new("MSD(t)", PlotPoints::new(msd_pts))
                            .color(ACCENT_EMERALD)
                            .width(2.0),
                    );
                });

            // 5. Universal DBSCAN Clustering
            section_header(
                ui,
                lang.tr("5. DBSCAN 聚类分析", "5. Universal DBSCAN Clustering"),
            );
            let selected_label = match state.analytics.dbscan_species {
                None => lang.tr("全部物种", "ALL Species").to_string(),
                Some(idx) => state
                    .effective_config
                    .particles
                    .get(idx)
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| format!("Species {idx}")),
            };

            ui.horizontal(|ui| {
                ui.label(lang.tr("物种筛选", "Species"));
                ComboBox::from_id_salt("dbscan_species_combo")
                    .selected_text(selected_label)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut state.analytics.dbscan_species,
                            None,
                            lang.tr("全部物种", "ALL Species"),
                        );
                        for (idx, sp) in state.effective_config.particles.iter().enumerate() {
                            ui.selectable_value(
                                &mut state.analytics.dbscan_species,
                                Some(idx),
                                &sp.name,
                            );
                        }
                    });
            });

            ui.horizontal(|ui| {
                ui.label(lang.tr("聚类半径", "Radius"));
                ui.add(
                    Slider::new(&mut state.analytics.dbscan_radius, 0.5..=20.0)
                        .clamping(egui::SliderClamping::Never),
                );
            });
            ui.horizontal(|ui| {
                let mut mp = state.analytics.dbscan_min_points as u32;
                ui.label(lang.tr("最少点数", "Min Points"));
                if ui.add(Slider::new(&mut mp, 2..=20)).changed() {
                    state.analytics.dbscan_min_points = mp as usize;
                }
            });

            ui.horizontal(|ui| {
                if ui
                    .button(RichText::new(lang.tr("立即计算", "Calculate")).color(ACCENT_CYAN))
                    .clicked()
                {
                    action = AnalyticsAction::ComputeClusters;
                }
                ui.checkbox(&mut state.analytics.dbscan_auto, lang.tr("自动", "Auto"));
                if ui
                    .add_enabled(
                        cache.clusters.is_some(),
                        egui::Button::new(lang.tr("导出 CSV", "Save CSV")),
                    )
                    .clicked()
                {
                    action = AnalyticsAction::SaveClustersCsv;
                }
            });

            if let Some(cl) = &cache.clusters {
                card_frame(false).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let cl_txt = match lang {
                            UiLang::Zh => format!("{} 个簇", cl.num_clusters),
                            UiLang::En => format!("{} clusters", cl.num_clusters),
                        };
                        let noise_txt = match lang {
                            UiLang::Zh => format!("{} 噪声", cl.noise_count),
                            UiLang::En => format!("{} noise", cl.noise_count),
                        };
                        let max_txt = match lang {
                            UiLang::Zh => format!("最大 {}", cl.largest_cluster),
                            UiLang::En => format!("max {}", cl.largest_cluster),
                        };
                        pill_badge(ui, &cl_txt, ACCENT_CYAN, ACCENT_CYAN_DIM);
                        pill_badge(ui, &noise_txt, ACCENT_AMBER, ACCENT_AMBER_DIM);
                        pill_badge(ui, &max_txt, ACCENT_EMERALD, ACCENT_EMERALD_DIM);
                    });
                    let mean_txt = match lang {
                        UiLang::Zh => format!("平均簇规模: {:.2}", cl.mean_size),
                        UiLang::En => format!("Mean cluster size: {:.2}", cl.mean_size),
                    };
                    ui.label(
                        RichText::new(mean_txt)
                            .size(11.0)
                            .monospace()
                            .color(TEXT_PRIMARY),
                    );
                });

                let bars: Vec<Bar> = cl
                    .size_histogram
                    .iter()
                    .map(|&(size, count)| Bar::new(size as f64, count as f64).width(0.75))
                    .collect();
                Plot::new("cluster_hist_plot")
                    .height(125.0)
                    .show(ui, |plot_ui| {
                        plot_ui.bar_chart(
                            BarChart::new(lang.tr("簇大小分布", "Cluster Sizes"), bars)
                                .color(ACCENT_CYAN),
                        );
                    });
            }
        });

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn robust_range_ignores_a_start_up_spike_only() {
        let mut energies: Vec<f64> = (0..200)
            .map(|i| -18_000.0 + (i as f64).sin() * 50.0)
            .collect();
        assert_eq!(robust_range(&energies), None, "no spike, no override");
        energies[0] = 2.9e20;
        let (lo, hi) = robust_range(&energies).expect("spike detected");
        assert!(lo > -18_200.0 && hi < -17_800.0, "{lo}..{hi}");
        assert_eq!(robust_range(&[1.0, f64::NAN]), None);
    }
}
