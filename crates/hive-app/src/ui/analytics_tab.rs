use egui::{Color32, ComboBox, RichText, ScrollArea, Slider, Ui};
use egui_plot::{Bar, BarChart, Legend, Line, LineStyle, Plot, PlotPoints, Points, VLine};
use hive_analytics::{
    density_profile, diffusion_fit, number_density, rdf_shells, structure_factor, thermo_summary,
    ClusterResult, DensityProfile, Ensemble, MsdPoint, MsdTracker, OrderMetrics, RdfResult,
    RdfShells, SeriesStats, StructureFactor, ThermoHistory, ThermoPoint, VelocityHistogram,
};
use hive_core::{IntegratorMode, ParticleSnapshot, SimulationConfig, ThermostatMode};

use crate::app_state::StudioState;
use crate::ui::i18n::UiLang;
use crate::ui::theme::{
    accent, accent_dim, amber, amber_dim, card_frame, emerald, emerald_dim, pill_badge, rose,
    section_header, strong, text_muted, text_primary, text_secondary, wash,
};

/// In-memory snapshot of a pinned baseline run for comparative overlays in Studio.
#[derive(Debug, Clone)]
pub struct BaselineSnapshot {
    pub label: String,
    pub step: u64,
    pub is_3d: bool,
    pub n_particles: usize,
    pub ensemble: Ensemble,
    pub thermo_points: Vec<ThermoPoint>,
    pub rdf: Option<RdfResult>,
    pub shells: Option<RdfShells>,
    pub msd_history: Vec<MsdPoint>,
    pub order_history: Vec<[f64; 2]>,
    pub structure: Option<StructureFactor>,
    pub density: Option<DensityProfile>,
}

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
    /// The first coordination shell of the current `g(r)`.
    pub shells: Option<RdfShells>,
    /// `S(q)` transformed from the current `g(r)`.
    pub structure: Option<StructureFactor>,
    pub density: Option<DensityProfile>,
    /// `(time, ψ₆ or q₆)` each time order parameters were computed.
    pub order_history: Vec<[f64; 2]>,
    /// Particles in the last sampled snapshot (for per-particle quantities).
    pub n_particles: usize,
    /// Optional pinned baseline snapshot preserved across resets and preset switches.
    pub baseline: Option<BaselineSnapshot>,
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
            shells: None,
            structure: None,
            density: None,
            order_history: Vec::new(),
            n_particles: 0,
            baseline: None,
        }
    }

    /// Captures the current active analytics series as the in-memory baseline snapshot.
    pub fn pin_baseline(
        &mut self,
        label: impl Into<String>,
        step: u64,
        is_3d: bool,
        ensemble: Ensemble,
    ) {
        self.baseline = Some(BaselineSnapshot {
            label: label.into(),
            step,
            is_3d,
            n_particles: self.n_particles.max(1),
            ensemble,
            thermo_points: self.thermo_history.points().to_vec(),
            rdf: self.rdf.clone(),
            shells: self.shells,
            msd_history: self.msd_tracker.history().to_vec(),
            order_history: self.order_history.clone(),
            structure: self.structure.clone(),
            density: self.density.clone(),
        });
    }

    /// Removes the pinned baseline snapshot.
    pub fn clear_baseline(&mut self) {
        self.baseline = None;
    }

    /// Stores order metrics with the ids of the snapshot they belong to, and records the
    /// global order (ψ₆ in 2D, q₆ in 3D) over time.
    pub fn set_order(&mut self, order: OrderMetrics, snapshot: &ParticleSnapshot) {
        let value = if snapshot.is_3d {
            order.q6_global
        } else {
            order.psi6_global
        } as f64;
        let t = snapshot.sim_time;
        if self.order_history.last().is_some_and(|p| t < p[0]) {
            // Time went back: a reset or a new preset.
            self.order_history.clear();
        }
        if value.is_finite() && self.order_history.last().is_none_or(|p| t > p[0]) {
            self.order_history.push([t, value]);
            if self.order_history.len() > 1024 {
                self.order_history.drain(0..self.order_history.len() - 1024);
            }
        }
        self.order = Some(order);
        self.order_orig_ids = snapshot.orig_ids.clone();
    }

    /// Stores a fresh `g(r)` and what follows from it: the first shell and `S(q)`.
    pub fn set_rdf(&mut self, rdf: RdfResult, snapshot: &ParticleSnapshot) {
        let rho = number_density(snapshot);
        self.shells = rdf_shells(&rdf.r_bins, &rdf.total_gr, rho, snapshot.is_3d);
        self.structure = structure_factor(&rdf.r_bins, &rdf.total_gr, rho, snapshot.is_3d, 140);
        self.rdf = Some(rdf);
    }

    pub fn set_density(&mut self, snapshot: &ParticleSnapshot, axis: usize, bins: usize) {
        self.density = density_profile(snapshot, axis, bins);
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
        self.shells = None;
        self.structure = None;
        self.density = None;
        self.order_history.clear();
    }
}

/// The ensemble a configuration samples, and whether its energy fluctuations are canonical
/// enough for a heat capacity: Berendsen damps them, annealing moves the target.
pub fn ensemble_of(cfg: &SimulationConfig, annealing: bool) -> (Ensemble, bool) {
    let sim = &cfg.simulation;
    let nve = sim.integrator == IntegratorMode::VelocityVerlet
        && sim.thermostat == ThermostatMode::None
        && !annealing;
    if nve {
        return (Ensemble::Nve, true);
    }
    let canonical = !annealing
        && (sim.integrator == IntegratorMode::Langevin
            || matches!(
                sim.thermostat,
                ThermostatMode::Langevin | ThermostatMode::NoseHoover
            ));
    (Ensemble::Nvt, canonical)
}

/// `value ± error` with as many digits as the error deserves.
pub fn format_pm(value: f64, err: f64) -> String {
    if !value.is_finite() {
        return "—".into();
    }
    if err.is_nan() || err <= 0.0 || !err.is_finite() {
        return format!("{value:.4}");
    }
    let digits = (-(err.log10().floor()) as i32 + 1).clamp(0, 6) as usize;
    if value.abs() >= 1e5 || (value != 0.0 && value.abs() < 1e-4) {
        format!("{value:.3e} ± {err:.1e}")
    } else {
        format!("{value:.digits$} ± {err:.digits$}")
    }
}

fn format_short(v: f64) -> String {
    if !v.is_finite() {
        "—".into()
    } else if v != 0.0 && (v.abs() >= 1e5 || v.abs() < 1e-3) {
        format!("{v:.2e}")
    } else {
        format!("{v:.4}")
    }
}

fn format_signed_short(v: f64) -> String {
    if !v.is_finite() {
        "—".into()
    } else if v == 0.0 {
        "0.000".into()
    } else if v.abs() >= 1e5 || v.abs() < 1e-3 {
        format!("{v:+.2e}")
    } else if v.abs() >= 100.0 {
        format!("{v:+.1}")
    } else if v.abs() >= 10.0 {
        format!("{v:+.2}")
    } else {
        format!("{v:+.3}")
    }
}

fn baseline_color(c: Color32) -> Color32 {
    c.gamma_multiply(0.55)
}

fn baseline_suffix(lang: UiLang) -> &'static str {
    lang.tr(" (基线)", " (base)")
}

/// A y-range for plotted values that ignores rare huge spikes: the 2nd–98th percentile, padded
/// by 8 %, used only when the full range is more than 20 times wider than that (otherwise
/// `None`: the plot's own automatic bounds are fine).
#[cfg(test)]
pub fn robust_range(values: &[f64]) -> Option<(f64, f64)> {
    let mut v: Vec<f64> = values.iter().copied().filter(|x| x.is_finite()).collect();
    robust_range_sorted(&mut v)
}

/// The y-range of several series sampled together once the start-up transient is over: the
/// 1st–99th percentile of everything after the first quarter of the samples, padded by 10 %,
/// used only when the full range is more than 4 times wider (a random start relaxes violently,
/// and its first samples can sit orders of magnitude away). `None` keeps the plot's own bounds.
pub fn robust_range_series(series: &[Vec<f64>]) -> Option<(f64, f64)> {
    let mut core: Vec<f64> = Vec::new();
    let (mut amin, mut amax) = (f64::INFINITY, f64::NEG_INFINITY);
    for s in series {
        let skip = if s.len() >= 8 {
            (s.len() as f64 * 0.25).ceil() as usize
        } else {
            0
        };
        for (i, &v) in s.iter().enumerate() {
            if !v.is_finite() {
                continue;
            }
            amin = amin.min(v);
            amax = amax.max(v);
            if i >= skip {
                core.push(v);
            }
        }
    }
    if core.len() < 6 {
        return None;
    }
    core.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f64| core[((core.len() - 1) as f64 * q).round() as usize];
    let (lo, hi) = (at(0.01), at(0.99));
    let scale = lo.abs().max(hi.abs()).max(1.0);
    let range = (hi - lo).max(1e-9 * scale);
    if amax - amin <= 4.0 * range {
        return None;
    }
    let pad = range * 0.1;
    Some((lo - pad, hi + pad))
}

#[cfg(test)]
fn robust_range_sorted(v: &mut [f64]) -> Option<(f64, f64)> {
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
    PinBaseline,
    ClearBaseline,
}

/// Series colours that stay apart whatever the accent (KE must not take the accent: on an
/// amber-accented theme it would match PE).
fn series_blue() -> Color32 {
    if crate::ui::themes::pal().dark {
        Color32::from_rgb(110, 200, 255)
    } else {
        Color32::from_rgb(0, 110, 220)
    }
}
fn series_violet() -> Color32 {
    if crate::ui::themes::pal().dark {
        Color32::from_rgb(186, 140, 255)
    } else {
        Color32::from_rgb(124, 58, 220)
    }
}
fn series_orange() -> Color32 {
    if crate::ui::themes::pal().dark {
        Color32::from_rgb(251, 146, 60)
    } else {
        Color32::from_rgb(214, 96, 10)
    }
}

/// The sections of the tab, for the quick-jump chips.
const SECTIONS: [(&str, &str); 8] = [
    ("热力学", "Thermo"),
    ("统计", "Stats"),
    ("速率", "Speeds"),
    ("g(r)", "g(r)"),
    ("序参量·MSD", "Order·MSD"),
    ("聚类", "Clusters"),
    ("S(q)", "S(q)"),
    ("密度", "Density"),
];

/// Scrolls this section to the top when its chip was clicked.
fn jump_anchor(ui: &mut Ui, state: &mut StudioState, k: u8) {
    if state.analytics.jump_to == Some(k) {
        state.analytics.jump_to = None;
        ui.scroll_to_cursor(Some(egui::Align::TOP));
    }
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

    // Quick jumps: the tab is long.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        for (k, label) in SECTIONS.iter().enumerate() {
            let text = lang.tr(label.0, label.1);
            if ui
                .add(
                    egui::Button::new(RichText::new(text).size(11.0).color(text_secondary()))
                        .fill(wash(8))
                        .corner_radius(9),
                )
                .clicked()
            {
                state.analytics.jump_to = Some(k as u8);
            }
        }
    });
    ui.add_space(2.0);
    baseline_pin_bar(ui, state, cache, &mut action);
    ui.add_space(3.0);

    let active_baseline = if state.analytics.show_baseline_overlay {
        cache.baseline.as_ref()
    } else {
        None
    };

    ScrollArea::vertical()
        .id_salt("analytics_scroll")
        .show(ui, |ui| {
            // 1. Thermodynamics Time Series
            jump_anchor(ui, state, 0);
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
                    .color(accent()),
                );
            }

            ui.checkbox(
                &mut state.analytics.robust_y,
                lang.tr("忽略初始尖峰（稳健纵轴）", "Ignore start-up spikes (robust y-axis)"),
            )
            .on_hover_text(lang.tr(
                "随机初始构型中重叠的粒子会让最初的样本高出许多个数量级；纵轴改按前 1/4 之后样本的 1%–99% 分位范围",
                "Overlapping particles in a random start can put the first samples orders of magnitude off; the y-axis then spans the 1st–99th percentile of the samples after the first quarter",
            ));
            let pts = cache.thermo_history.points();
            let base_pts: &[ThermoPoint] = active_baseline
                .map(|b| b.thermo_points.as_slice())
                .unwrap_or(&[]);
            let robust = if state.analytics.robust_y {
                let a = &state.analytics;
                let col = |src: &[ThermoPoint], f: fn(&ThermoPoint) -> f32| -> Vec<f64> {
                    src.iter().map(|p| f(p) as f64).collect()
                };
                let mut series = Vec::new();
                for (on, f) in [
                    (a.show_ke, (|p| p.kinetic_energy) as fn(&ThermoPoint) -> f32),
                    (a.show_pe, |p| p.potential_energy),
                    (a.show_tot, |p| p.total_energy),
                    (a.show_temp, |p| p.temperature),
                    (a.show_msqv, |p| p.msqv),
                    (a.show_pressure, |p| p.pressure),
                ] {
                    if on {
                        series.push(col(pts, f));
                        if !base_pts.is_empty() {
                            series.push(col(base_pts, f));
                        }
                    }
                }
                robust_range_series(&series)
            } else {
                None
            };
            let base_sfx = baseline_suffix(lang);
            Plot::new("thermo_plot")
                .height(150.0)
                .legend(Legend::default())
                .show(ui, |plot_ui| {
                    if let Some((lo, hi)) = robust {
                        plot_ui.set_plot_bounds_y(lo..=hi);
                    }
                    if !base_pts.is_empty() {
                        if state.analytics.show_ke {
                            let series: Vec<[f64; 2]> = base_pts
                                .iter()
                                .map(|p| [p.time, p.kinetic_energy as f64])
                                .collect();
                            plot_ui.line(
                                Line::new(
                                    format!("{}{base_sfx}", lang.tr("动能 KE", "KE")),
                                    PlotPoints::new(series),
                                )
                                .color(baseline_color(series_blue()))
                                .style(LineStyle::dashed_dense())
                                .width(1.3),
                            );
                        }
                        if state.analytics.show_pe {
                            let series: Vec<[f64; 2]> = base_pts
                                .iter()
                                .map(|p| [p.time, p.potential_energy as f64])
                                .collect();
                            plot_ui.line(
                                Line::new(
                                    format!("{}{base_sfx}", lang.tr("势能 PE", "PE")),
                                    PlotPoints::new(series),
                                )
                                .color(baseline_color(amber()))
                                .style(LineStyle::dashed_dense())
                                .width(1.3),
                            );
                        }
                        if state.analytics.show_tot {
                            let series: Vec<[f64; 2]> = base_pts
                                .iter()
                                .map(|p| [p.time, p.total_energy as f64])
                                .collect();
                            plot_ui.line(
                                Line::new(
                                    format!("{}{base_sfx}", lang.tr("总能 Etot", "Etot")),
                                    PlotPoints::new(series),
                                )
                                .color(baseline_color(emerald()))
                                .style(LineStyle::dashed_dense())
                                .width(1.3),
                            );
                        }
                        if state.analytics.show_temp {
                            let series: Vec<[f64; 2]> = base_pts
                                .iter()
                                .map(|p| [p.time, p.temperature as f64])
                                .collect();
                            plot_ui.line(
                                Line::new(
                                    format!("{}{base_sfx}", lang.tr("温度 T", "T")),
                                    PlotPoints::new(series),
                                )
                                .color(baseline_color(rose()))
                                .style(LineStyle::dashed_dense())
                                .width(1.3),
                            );
                        }
                        if state.analytics.show_msqv {
                            let series: Vec<[f64; 2]> = base_pts
                                .iter()
                                .map(|p| [p.time, p.msqv as f64])
                                .collect();
                            plot_ui.line(
                                Line::new(
                                    format!("{}{base_sfx}", lang.tr("均方速度", "<v^2>")),
                                    PlotPoints::new(series),
                                )
                                .color(baseline_color(series_violet()))
                                .style(LineStyle::dashed_dense())
                                .width(1.3),
                            );
                        }
                        if state.analytics.show_pressure {
                            let series: Vec<[f64; 2]> = base_pts
                                .iter()
                                .map(|p| [p.time, p.pressure as f64])
                                .collect();
                            plot_ui.line(
                                Line::new(
                                    format!("{}{base_sfx}", lang.tr("压强 P", "P")),
                                    PlotPoints::new(series),
                                )
                                .color(baseline_color(series_orange()))
                                .style(LineStyle::dashed_dense())
                                .width(1.3),
                            );
                        }
                    }
                    if state.analytics.show_ke {
                        let series: Vec<[f64; 2]> = pts
                            .iter()
                            .map(|p| [p.time, p.kinetic_energy as f64])
                            .collect();
                        plot_ui.line(
                            Line::new(lang.tr("动能 KE", "KE"), PlotPoints::new(series))
                                .color(series_blue()),
                        );
                    }
                    if state.analytics.show_pe {
                        let series: Vec<[f64; 2]> = pts
                            .iter()
                            .map(|p| [p.time, p.potential_energy as f64])
                            .collect();
                        plot_ui.line(
                            Line::new(lang.tr("势能 PE", "PE"), PlotPoints::new(series))
                                .color(amber()),
                        );
                    }
                    if state.analytics.show_tot {
                        let series: Vec<[f64; 2]> = pts
                            .iter()
                            .map(|p| [p.time, p.total_energy as f64])
                            .collect();
                        plot_ui.line(
                            Line::new(lang.tr("总能 Etot", "Etot"), PlotPoints::new(series))
                                .color(emerald()),
                        );
                    }
                    if state.analytics.show_temp {
                        let series: Vec<[f64; 2]> =
                            pts.iter().map(|p| [p.time, p.temperature as f64]).collect();
                        plot_ui.line(
                            Line::new(lang.tr("温度 T", "T"), PlotPoints::new(series))
                                .color(rose()),
                        );
                    }
                    if state.analytics.show_msqv {
                        let series: Vec<[f64; 2]> =
                            pts.iter().map(|p| [p.time, p.msqv as f64]).collect();
                        plot_ui.line(
                            Line::new(lang.tr("均方速度", "<v^2>"), PlotPoints::new(series))
                                .color(series_violet()),
                        );
                    }
                    if state.analytics.show_pressure {
                        let series: Vec<[f64; 2]> =
                            pts.iter().map(|p| [p.time, p.pressure as f64]).collect();
                        plot_ui.line(
                            Line::new(lang.tr("压强 P", "P"), PlotPoints::new(series))
                                .color(series_orange()),
                        );
                    }
                });

            jump_anchor(ui, state, 1);
            statistics_card(ui, state, cache);

            // 2. Velocity Histogram + Maxwell-Boltzmann overlay
            jump_anchor(ui, state, 2);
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
                    .color(text_secondary()),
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
                                .color(accent().linear_multiply(0.7)),
                        );
                        plot_ui.line(
                            Line::new(
                                lang.tr("Maxwell-Boltzmann 理论曲线", "Maxwell-Boltzmann"),
                                PlotPoints::new(mb_pts),
                            )
                            .color(amber())
                            .width(2.0),
                        );
                    });
            } else {
                ui.label(
                    RichText::new(lang.tr("正在采集速率样本...", "Collecting velocity samples..."))
                        .size(11.0)
                        .color(text_muted()),
                );
            }

            // 3. Radial Distribution Function g(r)
            jump_anchor(ui, state, 3);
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

            if let Some(sh) = &cache.shells {
                let txt = match lang {
                    UiLang::Zh => format!(
                        "第一峰 r={:.3}  g={:.2}   第一谷 r={}   配位数 n={}",
                        sh.first_peak_r,
                        sh.first_peak_g,
                        sh.first_min_r.map_or("—".into(), |v| format!("{v:.3}")),
                        sh.coordination.map_or("—".into(), |v| format!("{v:.2}")),
                    ),
                    UiLang::En => format!(
                        "1st peak r={:.3}  g={:.2}   1st min r={}   coordination n={}",
                        sh.first_peak_r,
                        sh.first_peak_g,
                        sh.first_min_r.map_or("—".into(), |v| format!("{v:.3}")),
                        sh.coordination.map_or("—".into(), |v| format!("{v:.2}")),
                    ),
                };
                ui.label(RichText::new(txt).size(11.0).monospace().color(text_secondary()))
                    .on_hover_text(lang.tr(
                        "配位数 = 第一谷以内的平均近邻数：3D 为 4πρ∫g(r)r²dr，2D 为 2πρ∫g(r)r dr",
                        "Coordination = mean neighbours inside the first minimum: 4πρ∫g r² dr in 3D, 2πρ∫g r dr in 2D",
                    ));
            }
            let base_rdf = active_baseline.and_then(|b| b.rdf.as_ref());
            if cache.rdf.is_some() || base_rdf.is_some() {
                let shells = cache.shells;
                let base_shells = active_baseline.and_then(|b| b.shells);
                Plot::new("rdf_plot")
                    .height(145.0)
                    .legend(Legend::default())
                    .show(ui, |plot_ui| {
                        if let Some(bsh) = base_shells {
                            plot_ui.vline(
                                VLine::new(
                                    format!("{}{base_sfx}", lang.tr("第一峰", "1st peak")),
                                    bsh.first_peak_r,
                                )
                                .color(baseline_color(text_muted()))
                                .style(LineStyle::dashed_dense()),
                            );
                        }
                        if let Some(brdf) = base_rdf {
                            let btotal: Vec<[f64; 2]> = brdf
                                .r_bins
                                .iter()
                                .zip(brdf.total_gr.iter())
                                .map(|(&r, &g)| [r as f64, g as f64])
                                .collect();
                            plot_ui.line(
                                Line::new(
                                    lang.tr("基线 g(r)", "Baseline g(r)"),
                                    PlotPoints::new(btotal),
                                )
                                .color(baseline_color(strong()))
                                .style(LineStyle::dashed_dense())
                                .width(1.3),
                            );
                        }
                        if let Some(sh) = shells {
                            plot_ui.vline(
                                VLine::new(lang.tr("第一峰", "1st peak"), sh.first_peak_r)
                                    .color(accent().gamma_multiply(0.6)),
                            );
                            if let Some(m) = sh.first_min_r {
                                plot_ui.vline(
                                    VLine::new(lang.tr("第一谷", "1st min"), m)
                                        .color(amber().gamma_multiply(0.6)),
                                );
                            }
                        }
                        if let Some(rdf) = &cache.rdf {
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
                                .color(strong())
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
                                    plot_ui
                                        .line(Line::new(pair_name, PlotPoints::new(pts)).color(col));
                                }
                            }
                        }
                    });
            }

            // 4. Order Parameters & MSD(t)
            jump_anchor(ui, state, 4);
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
                        ui.label(RichText::new(txt).size(11.5).monospace().color(accent()));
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
                        ui.label(RichText::new(txt).size(11.5).monospace().color(accent()));
                    }
                } else {
                    ui.label(
                        RichText::new(lang.tr("尚未采样序参量", "Order metrics not yet sampled"))
                            .size(11.0)
                            .color(text_muted()),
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
                            .color(emerald()),
                    );
                }
            });

            let is_3d = state.effective_config.simulation.three_dimensions;
            let fit = diffusion_fit(
                cache.msd_tracker.history(),
                is_3d,
                state.analytics.msd_fit_skip as f64,
            );
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(lang.tr("拟合跳过前", "Fit skips first"))
                        .size(11.5)
                        .color(text_secondary()),
                );
                ui.add(
                    Slider::new(&mut state.analytics.msd_fit_skip, 0.0..=0.8)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                )
                .on_hover_text(lang.tr(
                    "短时间内粒子做弹道运动（MSD∝t²），扩散系数只能从长时间的线性段读取",
                    "At short times motion is ballistic (MSD ∝ t²); D comes from the long-time linear part",
                ));
            });
            if let Some(f) = fit {
                let regime = match f.alpha {
                    Some(a) if a > 1.6 => lang.tr("弹道", "ballistic"),
                    Some(a) if a > 0.8 => lang.tr("扩散", "diffusive"),
                    Some(_) => lang.tr("亚扩散 / 笼蔽", "sub-diffusive / caged"),
                    None => "—",
                };
                let txt = match lang {
                    UiLang::Zh => format!(
                        "拟合 D = {:.5}  (R² = {:.3})   α = {}  {}",
                        f.d,
                        f.r2,
                        f.alpha.map_or("—".into(), |a| format!("{a:.2}")),
                        regime
                    ),
                    UiLang::En => format!(
                        "fit D = {:.5}  (R² = {:.3})   α = {}  {}",
                        f.d,
                        f.r2,
                        f.alpha.map_or("—".into(), |a| format!("{a:.2}")),
                        regime
                    ),
                };
                ui.label(RichText::new(txt).size(11.5).monospace().color(emerald()))
                    .on_hover_text(lang.tr(
                        "爱因斯坦关系 MSD = 2dDt 的线性拟合；α 为 MSD ∝ t^α 的双对数斜率",
                        "Least squares on MSD = 2dDt (Einstein); α is the log–log slope of MSD ∝ t^α",
                    ));
            }
            let msd_pts: Vec<[f64; 2]> = cache
                .msd_tracker
                .history()
                .iter()
                .map(|m| [m.time, m.msd as f64])
                .collect();
            let base_msd_pts: Vec<[f64; 2]> = active_baseline
                .map(|b| {
                    b.msd_history
                        .iter()
                        .map(|m| [m.time, m.msd as f64])
                        .collect()
                })
                .unwrap_or_default();
            Plot::new("msd_plot")
                .height(125.0)
                .legend(Legend::default())
                .show(ui, |plot_ui| {
                    if !base_msd_pts.is_empty() {
                        plot_ui.line(
                            Line::new(
                                format!("MSD(t){base_sfx}"),
                                PlotPoints::new(base_msd_pts),
                            )
                            .color(baseline_color(emerald()))
                            .style(LineStyle::dashed_dense())
                            .width(1.3),
                        );
                    }
                    plot_ui.line(
                        Line::new("MSD(t)", PlotPoints::new(msd_pts))
                            .color(emerald())
                            .width(2.0),
                    );
                    if let Some(f) = fit {
                        let line = vec![
                            [f.t_from, f.slope * f.t_from + f.intercept],
                            [f.t_to, f.slope * f.t_to + f.intercept],
                        ];
                        plot_ui.line(
                            Line::new(lang.tr("线性拟合", "Linear fit"), PlotPoints::new(line))
                                .color(amber())
                                .style(LineStyle::dashed_dense())
                                .width(1.5),
                        );
                    }
                });
            let base_order = active_baseline
                .filter(|b| b.order_history.len() >= 2)
                .map(|b| (b.is_3d, b.order_history.as_slice()));
            if cache.order_history.len() >= 2 || base_order.is_some() {
                let name = if is_3d { "q₆(t)" } else { "ψ₆(t)" };
                let pts = cache.order_history.clone();
                Plot::new("order_history_plot")
                    .height(100.0)
                    .legend(Legend::default())
                    .include_y(0.0)
                    .include_y(1.0)
                    .show(ui, |plot_ui| {
                        if let Some((base_is_3d, bpts)) = base_order {
                            let bname = if base_is_3d { "q₆(t)" } else { "ψ₆(t)" };
                            plot_ui.line(
                                Line::new(
                                    format!("{bname}{base_sfx}"),
                                    PlotPoints::new(bpts.to_vec()),
                                )
                                .color(baseline_color(accent()))
                                .style(LineStyle::dashed_dense())
                                .width(1.3),
                            );
                        }
                        if pts.len() >= 2 {
                            plot_ui.line(
                                Line::new(name, PlotPoints::new(pts))
                                    .color(accent())
                                    .width(1.8),
                            );
                        }
                    });
            }

            // 5. Universal DBSCAN Clustering
            jump_anchor(ui, state, 5);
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
                    .button(RichText::new(lang.tr("立即计算", "Calculate")).color(accent()))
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
                        pill_badge(ui, &cl_txt, accent(), accent_dim());
                        pill_badge(ui, &noise_txt, amber(), amber_dim());
                        pill_badge(ui, &max_txt, emerald(), emerald_dim());
                    });
                    let mean_txt = match lang {
                        UiLang::Zh => format!("平均簇规模: {:.2}", cl.mean_size),
                        UiLang::En => format!("Mean cluster size: {:.2}", cl.mean_size),
                    };
                    ui.label(
                        RichText::new(mean_txt)
                            .size(11.0)
                            .monospace()
                            .color(text_primary()),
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
                                .color(accent()),
                        );
                    });
            }

            jump_anchor(ui, state, 6);
            structure_section(ui, state, cache);
            jump_anchor(ui, state, 7);
            density_section(ui, state, cache, &mut action);
        });

    action
}

/// Single-row baseline pin bar displayed beneath the Analytics quick-jump chips.
fn baseline_pin_bar(
    ui: &mut Ui,
    state: &mut StudioState,
    cache: &AnalyticsCache,
    action: &mut AnalyticsAction,
) {
    let lang = state.lang;
    let has_baseline = cache.baseline.is_some();

    card_frame(has_baseline).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;

            // Rightmost: Clear button
            if ui
                .add_enabled(
                    has_baseline,
                    egui::Button::new(
                        RichText::new(lang.tr("清除", "Clear"))
                            .size(11.0)
                            .color(if has_baseline {
                                text_secondary()
                            } else {
                                text_muted()
                            }),
                    )
                    .small(),
                )
                .on_hover_text(lang.tr(
                    "移除已固定的基线快照并隐藏对比叠加",
                    "Remove the pinned baseline snapshot and hide overlay comparisons",
                ))
                .clicked()
            {
                *action = AnalyticsAction::ClearBaseline;
            }

            // Middle: Overlay toggle button
            let overlay_on = has_baseline && state.analytics.show_baseline_overlay;
            let overlay_btn = egui::Button::new(
                RichText::new(lang.tr("叠加", "Overlay"))
                    .size(11.0)
                    .color(if overlay_on {
                        accent()
                    } else if has_baseline {
                        text_secondary()
                    } else {
                        text_muted()
                    }),
            )
            .fill(if overlay_on { accent_dim() } else { wash(8) })
            .small();
            if ui
                .add_enabled(has_baseline, overlay_btn)
                .on_hover_text(lang.tr(
                    "切换在所有图表和统计表中显示/隐藏基线虚线叠加",
                    "Toggle dashed baseline curve overlays and delta readouts",
                ))
                .clicked()
            {
                state.analytics.show_baseline_overlay = !state.analytics.show_baseline_overlay;
            }

            // Leftmost button: Pin current
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(lang.tr("固定当前", "Pin current"))
                            .size(11.0)
                            .color(text_primary()),
                    )
                    .fill(wash(10))
                    .small(),
                )
                .on_hover_text(lang.tr(
                    "将当前运行的分析曲线固定为内存基线，切换预设或重置后仍保留用于对比",
                    "Pin the current analytics curves in memory as a baseline across resets and preset switches",
                ))
                .clicked()
            {
                *action = AnalyticsAction::PinBaseline;
            }

            // Remaining space on the left: pinned baseline label (truncated cleanly)
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                if let Some(base) = &cache.baseline {
                    let full = match lang {
                        UiLang::Zh => format!("基线: {} · 步 {}", base.label, base.step),
                        UiLang::En => format!("Baseline: {} · step {}", base.label, base.step),
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(&full)
                                .size(11.0)
                                .monospace()
                                .color(accent()),
                        )
                        .truncate(),
                    )
                    .on_hover_text(full);
                } else {
                    ui.add(
                        egui::Label::new(
                            RichText::new(lang.tr("基线：未固定", "Baseline: none"))
                                .size(11.0)
                                .color(text_muted()),
                        )
                        .truncate(),
                    );
                }
            });
        });
    });
}

/// The statistics card under the thermodynamics plot: means with block-averaged errors,
/// spreads and drifts, the heat capacity and the number of independent samples.
fn statistics_card(ui: &mut Ui, state: &mut StudioState, cache: &AnalyticsCache) {
    let lang = state.lang;
    let is_3d = state.effective_config.simulation.three_dimensions;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(lang.tr("统计摘要 · 舍弃前", "Statistics · discard first"))
                .size(11.5)
                .strong()
                .color(text_secondary()),
        );
        ui.add(
            Slider::new(&mut state.analytics.stats_discard, 0.0..=0.8)
                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
        )
        .on_hover_text(lang.tr(
            "前一段视为平衡期，不计入统计",
            "The first part is treated as equilibration and left out",
        ));
    });
    let (ensemble, canonical) = ensemble_of(&state.effective_config, state.annealing_enabled);
    let Some(sum) = thermo_summary(
        cache.thermo_history.points(),
        cache.n_particles.max(1),
        is_3d,
        ensemble,
        state.analytics.stats_discard as f64,
    ) else {
        ui.label(
            RichText::new(lang.tr(
                "样本不足（至少需要 4 个）",
                "Not enough samples yet (4 needed)",
            ))
            .size(11.0)
            .color(text_muted()),
        );
        return;
    };
    let base_sum = if state.analytics.show_baseline_overlay {
        cache.baseline.as_ref().and_then(|b| {
            thermo_summary(
                &b.thermo_points,
                b.n_particles.max(1),
                b.is_3d,
                b.ensemble,
                state.analytics.stats_discard as f64,
            )
        })
    } else {
        None
    };
    let show_delta = base_sum.is_some();
    let rows: [(&str, &SeriesStats, Option<&SeriesStats>); 5] = [
        (
            lang.tr("温度 T", "T"),
            &sum.temperature,
            base_sum.as_ref().map(|b| &b.temperature),
        ),
        (
            lang.tr("动能 KE", "KE"),
            &sum.kinetic,
            base_sum.as_ref().map(|b| &b.kinetic),
        ),
        (
            lang.tr("势能 PE", "PE"),
            &sum.potential,
            base_sum.as_ref().map(|b| &b.potential),
        ),
        (
            lang.tr("总能 E", "Etot"),
            &sum.total,
            base_sum.as_ref().map(|b| &b.total),
        ),
        (
            lang.tr("压强 P", "P"),
            &sum.pressure,
            base_sum.as_ref().map(|b| &b.pressure),
        ),
    ];
    card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::Grid::new(if show_delta {
            "stats_grid_delta"
        } else {
            "stats_grid"
        })
        .num_columns(if show_delta { 5 } else { 4 })
        .striped(true)
        .spacing([8.0, 3.0])
        .show(ui, |ui| {
            let head = |ui: &mut Ui, t: &str| {
                ui.label(RichText::new(t).size(10.5).color(text_muted()));
            };
            head(ui, "");
            head(ui, lang.tr("均值 ± SEM", "mean ± SEM"));
            if show_delta {
                head(ui, lang.tr("Δ 基线", "Δ base"));
            }
            head(ui, "σ");
            head(ui, lang.tr("漂移 /t", "drift /t"));
            ui.end_row();
            for (name, st, base_st) in rows {
                ui.label(RichText::new(name).size(11.5).color(text_primary()));
                ui.label(
                    RichText::new(format_pm(st.mean, st.sem))
                        .size(11.0)
                        .monospace()
                        .color(accent()),
                );
                if let Some(bst) = base_st {
                    let delta = st.mean - bst.mean;
                    let delta_col = if !delta.is_finite() || delta.abs() < 1e-9 {
                        text_muted()
                    } else if delta > 0.0 {
                        amber()
                    } else {
                        accent()
                    };
                    ui.label(
                        RichText::new(format_signed_short(delta))
                            .size(11.0)
                            .monospace()
                            .color(delta_col),
                    )
                    .on_hover_text(match lang {
                        UiLang::Zh => format!("基线均值: {}", format_pm(bst.mean, bst.sem)),
                        UiLang::En => format!("Baseline mean: {}", format_pm(bst.mean, bst.sem)),
                    });
                }
                ui.label(RichText::new(format_short(st.std)).size(11.0).monospace());
                // Three standard errors of the slope: a trend, not noise.
                let significant = st.drift.abs() > 3.0 * st.drift_err;
                ui.label(
                    RichText::new(format_short(st.drift))
                        .size(11.0)
                        .monospace()
                        .color(if significant { amber() } else { text_secondary() }),
                )
                .on_hover_text(match lang {
                    UiLang::Zh => format!(
                        "斜率 {:.3e} ± {:.1e}{}",
                        st.drift,
                        st.drift_err,
                        if significant { "：显著趋势，可能尚未平衡" } else { "：与噪声相当" }
                    ),
                    UiLang::En => format!(
                        "slope {:.3e} ± {:.1e}{}",
                        st.drift,
                        st.drift_err,
                        if significant { ": a real trend, maybe not equilibrated" } else { ": within noise" }
                    ),
                });
                ui.end_row();
            }
        });
        ui.add_space(3.0);
        let ens = match (ensemble, lang) {
            (Ensemble::Nve, UiLang::Zh) => "NVE · 动能涨落 (Lebowitz)",
            (Ensemble::Nve, UiLang::En) => "NVE · kinetic fluctuations (Lebowitz)",
            (Ensemble::Nvt, UiLang::Zh) => "NVT · 总能涨落",
            (Ensemble::Nvt, UiLang::En) => "NVT · total-energy fluctuations",
        };
        let cv = sum
            .cv_per_particle
            .map_or("—".to_string(), |v| format!("{v:.3}"));
        let warn = if canonical {
            ""
        } else {
            lang.tr("  ⚠ 非正则涨落，仅供参考", "  ⚠ not canonical: indicative only")
        };
        ui.label(
            RichText::new(format!("C_V/(N k_B) = {cv}   [{ens}]{warn}"))
                .size(11.0)
                .monospace()
                .color(if canonical { emerald() } else { amber() }),
        )
        .on_hover_text(lang.tr(
            "NVT: C_V = ⟨δE²⟩/T²；NVE: ⟨δK²⟩ = (dNT²/2)(1 − dN/2C_V)。Berendsen 恒温器压制涨落，退火时目标温度在变，两者都不给正则涨落",
            "NVT: C_V = ⟨δE²⟩/T²; NVE: ⟨δK²⟩ = (dNT²/2)(1 − dN/2C_V). Berendsen damps fluctuations and annealing moves the target: neither is canonical",
        ));
        let g = sum.temperature.inefficiency.max(1.0);
        ui.label(
            RichText::new(match lang {
                UiLang::Zh => format!(
                    "样本 {} · 统计低效度 g≈{:.1} · 独立样本≈{:.0}",
                    sum.temperature.n,
                    g,
                    sum.temperature.n as f64 / g
                ),
                UiLang::En => format!(
                    "{} samples · inefficiency g≈{:.1} · ≈{:.0} independent",
                    sum.temperature.n,
                    g,
                    sum.temperature.n as f64 / g
                ),
            })
            .size(10.5)
            .color(text_muted()),
        )
        .on_hover_text(lang.tr(
            "相邻样本相关：SEM 用 Flyvbjerg–Petersen 块平均估计，而不是 σ/√n",
            "Neighbouring samples are correlated: the SEM comes from Flyvbjerg–Petersen blocking, not σ/√n",
        ));
        if ui
            .small_button(lang.tr("复制为表格", "Copy as table"))
            .on_hover_text(lang.tr("Markdown 表格，可直接粘贴到笔记或论文草稿", "A Markdown table for notes or drafts"))
            .clicked()
        {
            let mut md = String::from("| quantity | mean | SEM | σ | drift/t | n | g |\n|---|---|---|---|---|---|---|\n");
            for (name, st) in [
                ("T", &sum.temperature),
                ("KE", &sum.kinetic),
                ("PE", &sum.potential),
                ("Etot", &sum.total),
                ("P", &sum.pressure),
            ] {
                md.push_str(&format!(
                    "| {name} | {:.6} | {:.2e} | {:.4e} | {:.3e} | {} | {:.1} |\n",
                    st.mean, st.sem, st.std, st.drift, st.n, st.inefficiency
                ));
            }
            md.push_str(&format!("\nC_V/(N k_B) = {cv} ({ens})\n"));
            ui.ctx().copy_text(md);
        }
    });
}

/// `S(q)` from `g(r)`, with its main peak.
fn structure_section(ui: &mut Ui, state: &StudioState, cache: &AnalyticsCache) {
    let lang = state.lang;
    section_header(
        ui,
        lang.tr("6. 静态结构因子 S(q)", "6. Static structure factor S(q)"),
    );
    let base_sq = if state.analytics.show_baseline_overlay {
        cache.baseline.as_ref().and_then(|b| b.structure.as_ref())
    } else {
        None
    };
    if cache.structure.is_none() && base_sq.is_none() {
        ui.label(
            RichText::new(lang.tr("等待 g(r) 计算…", "Waiting for g(r)…"))
                .size(11.0)
                .color(text_muted()),
        );
        return;
    }
    if let Some(sq) = &cache.structure {
        if let Some((q, s)) = sq.peak {
            ui.label(
                RichText::new(format!(
                    "q* = {q:.3}   S(q*) = {s:.2}   2π/q* = {:.3}",
                    2.0 * std::f64::consts::PI / q
                ))
                .size(11.0)
                .monospace()
                .color(text_secondary()),
            )
            .on_hover_text(lang.tr(
                "由 g(r) 经傅里叶变换（Lorch 窗）得到；S(q*) 超过约 2.8（3D）是 Hansen–Verlet 结晶判据",
                "Fourier transform of g(r) with a Lorch window; S(q*) above ~2.8 in 3D is the Hansen–Verlet freezing criterion",
            ));
        }
    }
    let base_sfx = baseline_suffix(lang);
    Plot::new("sq_plot")
        .height(120.0)
        .legend(Legend::default())
        .show(ui, |plot_ui| {
            if let Some(bsq) = base_sq {
                let bpts: Vec<[f64; 2]> = bsq.q.iter().zip(&bsq.s).map(|(&q, &s)| [q, s]).collect();
                plot_ui.line(
                    Line::new(format!("S(q){base_sfx}"), PlotPoints::new(bpts))
                        .color(baseline_color(accent()))
                        .style(LineStyle::dashed_dense())
                        .width(1.3),
                );
            }
            if let Some(sq) = &cache.structure {
                let pts: Vec<[f64; 2]> = sq.q.iter().zip(&sq.s).map(|(&q, &s)| [q, s]).collect();
                plot_ui.line(
                    Line::new("S(q)", PlotPoints::new(pts))
                        .color(accent())
                        .width(1.8),
                );
                if let Some((q, s)) = sq.peak {
                    plot_ui.points(Points::new("q*", vec![[q, s]]).radius(4.0).color(amber()));
                }
            }
        });
}

/// Slab densities along an axis, per species, and how segregated the species are.
fn density_section(
    ui: &mut Ui,
    state: &mut StudioState,
    cache: &AnalyticsCache,
    action: &mut AnalyticsAction,
) {
    let lang = state.lang;
    let is_3d = state.effective_config.simulation.three_dimensions;
    section_header(ui, lang.tr("7. 密度剖面 ρ(x)", "7. Density profile ρ(x)"));
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(lang.tr("方向", "Axis"))
                .size(11.5)
                .color(text_secondary()),
        );
        let axes: &[&str] = if is_3d { &["x", "y", "z"] } else { &["x", "y"] };
        for (k, name) in axes.iter().enumerate() {
            if ui
                .selectable_label(state.analytics.density_axis == k, *name)
                .clicked()
                && state.analytics.density_axis != k
            {
                state.analytics.density_axis = k;
                *action = AnalyticsAction::RefreshDistributions;
            }
        }
        let mut bins = state.analytics.density_bins as u32;
        if ui
            .add(Slider::new(&mut bins, 8..=120).text(lang.tr("分层", "slabs")))
            .changed()
        {
            state.analytics.density_bins = bins as usize;
            *action = AnalyticsAction::RefreshDistributions;
        }
    });
    let base_density = if state.analytics.show_baseline_overlay {
        cache.baseline.as_ref().and_then(|b| b.density.as_ref())
    } else {
        None
    };
    if cache.density.is_none() && base_density.is_none() {
        return;
    }
    if let Some(d) = &cache.density {
        if d.per_species.len() > 1 {
            let seg = d.segregation;
            let (fg, bg) = if seg > 0.5 {
                (amber(), amber_dim())
            } else {
                (emerald(), emerald_dim())
            };
            ui.horizontal(|ui| {
                pill_badge(
                    ui,
                    &match lang {
                        UiLang::Zh => format!("分离度 {seg:.2}"),
                        UiLang::En => format!("segregation {seg:.2}"),
                    },
                    fg,
                    bg,
                );
                ui.label(
                    RichText::new(lang.tr(
                        "0 = 均匀混合，1 = 完全分相",
                        "0 = mixed, 1 = fully separated",
                    ))
                    .size(10.5)
                    .color(text_muted()),
                );
            });
        }
    }
    let base_sfx = baseline_suffix(lang);
    Plot::new("density_plot")
        .height(125.0)
        .legend(Legend::default())
        .include_y(0.0)
        .show(ui, |plot_ui| {
            if let Some(bd) = base_density {
                let btotal: Vec<[f64; 2]> = bd
                    .centers
                    .iter()
                    .zip(&bd.total)
                    .map(|(&x, &y)| [x, y])
                    .collect();
                plot_ui.line(
                    Line::new(
                        format!("{}{base_sfx}", lang.tr("总密度", "Total")),
                        PlotPoints::new(btotal),
                    )
                    .color(baseline_color(strong()))
                    .style(LineStyle::dashed_dense())
                    .width(1.3),
                );
            }
            if let Some(d) = &cache.density {
                let total: Vec<[f64; 2]> = d
                    .centers
                    .iter()
                    .zip(&d.total)
                    .map(|(&x, &y)| [x, y])
                    .collect();
                let species: Vec<(String, Vec<[f64; 2]>)> = d
                    .per_species
                    .iter()
                    .map(|(name, v)| {
                        (
                            name.clone(),
                            d.centers.iter().zip(v).map(|(&x, &y)| [x, y]).collect(),
                        )
                    })
                    .collect();
                plot_ui.line(
                    Line::new(lang.tr("总密度", "Total"), PlotPoints::new(total))
                        .color(strong())
                        .width(1.8),
                );
                if species.len() > 1 {
                    for (i, (name, pts)) in species.into_iter().enumerate() {
                        plot_ui.line(
                            Line::new(name, PlotPoints::new(pts))
                                .color(PAIR_PALETTE[i % PAIR_PALETTE.len()]),
                        );
                    }
                }
            }
        });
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

    #[test]
    fn a_short_history_still_hides_its_start_up_samples() {
        // 40 samples: the first three come from the violent relaxation of a random start,
        // more than the 2 % a percentile trims.
        let mut e: Vec<f64> = (0..40).map(|i| -100.0 - i as f64 * 0.5).collect();
        e[0] = 2.0e5;
        e[1] = 6.0e4;
        e[2] = 1.5e4;
        let (lo, hi) = robust_range_series(&[e.clone()]).expect("spike hidden");
        assert!(lo > -130.0 && hi < -90.0, "{lo}..{hi}");
        // A calm series keeps the plot's own bounds.
        let calm: Vec<f64> = (0..40).map(|i| (i as f64).sin()).collect();
        assert_eq!(robust_range_series(&[calm]), None);
    }

    #[test]
    fn ensembles_and_error_formatting() {
        let mut cfg = hive_core::parse_yaml_config(hive_core::builtin_presets()[0].yaml).unwrap();
        cfg.simulation.integrator = IntegratorMode::VelocityVerlet;
        cfg.simulation.thermostat = ThermostatMode::None;
        assert_eq!(ensemble_of(&cfg, false), (Ensemble::Nve, true));
        assert_eq!(ensemble_of(&cfg, true), (Ensemble::Nvt, false));
        cfg.simulation.thermostat = ThermostatMode::Berendsen;
        assert_eq!(ensemble_of(&cfg, false), (Ensemble::Nvt, false));
        cfg.simulation.thermostat = ThermostatMode::Langevin;
        assert_eq!(ensemble_of(&cfg, false), (Ensemble::Nvt, true));
        assert_eq!(format_pm(1.23456, 0.012), "1.235 ± 0.012");
        assert_eq!(format_pm(-18000.0, 30.0), "-18000 ± 30");
        assert!(format_pm(3.0e7, 1.0e4).contains('e'));
        assert_eq!(format_pm(f64::NAN, 1.0), "—");
    }

    #[test]
    fn baseline_survives_clear_all_and_clears_explicitly() {
        let mut cache = AnalyticsCache::new();
        cache.n_particles = 512;
        cache.thermo_history.push(ThermoPoint {
            step: 100,
            time: 1.0,
            kinetic_energy: 50.0,
            potential_energy: -80.0,
            total_energy: -30.0,
            temperature: 1.43,
            msqv: 2.0,
            pressure: 0.5,
            per_species_msqv: vec![2.0],
        });
        cache.order_history.push([0.0, 0.2]);
        cache.order_history.push([1.0, 0.5]);

        cache.pin_baseline("Morse Liquids", 100, false, Ensemble::Nvt);
        assert!(cache.baseline.is_some());

        cache.clear_all();
        assert!(cache.thermo_history.is_empty());
        assert!(cache.order_history.is_empty());
        let base = cache
            .baseline
            .as_ref()
            .expect("baseline preserved on clear_all");
        assert_eq!(base.label, "Morse Liquids");
        assert_eq!(base.step, 100);
        assert_eq!(base.thermo_points.len(), 1);
        assert_eq!(base.order_history.len(), 2);

        cache.clear_baseline();
        assert!(cache.baseline.is_none());
    }

    #[test]
    fn signed_delta_formatting_handles_scales_and_non_finite() {
        assert_eq!(format_signed_short(0.39), "+0.390");
        assert_eq!(format_signed_short(-142.4), "-142.4");
        assert_eq!(format_signed_short(0.0), "0.000");
        assert_eq!(format_signed_short(f64::NAN), "—");
        assert!(format_signed_short(2.5e5).starts_with('+'));
        assert!(format_signed_short(-2.5e-5).starts_with('-'));
    }
}
