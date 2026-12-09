use egui::{Color32, ComboBox, RichText, ScrollArea, Slider, Ui};
use egui_plot::{Bar, BarChart, Legend, Line, Plot, PlotPoint, PlotPoints, Points, VLine};
use hive_analytics::{
    density_profile, diffusion_fit, number_density, rdf_shells, structure_factor, thermo_summary,
    ClusterResult, DensityProfile, DiffusionFit, Ensemble, MsdTracker, OrderMetrics, RdfResult,
    RdfShells, SeriesStats, StructureFactor, ThermoHistory, ThermoPoint, ThermoSummary,
    VelocityHistogram,
};
use hive_core::{IntegratorMode, ParticleSnapshot, SimulationConfig, ThermostatMode};

use crate::app_state::{AnalyticsUiState, StudioState};
use crate::ui::i18n::UiLang;
use crate::ui::theme::{
    accent, accent_dim, amber, amber_dim, card_frame, compact_button, emerald, emerald_dim,
    pill_badge, rose, section_header, strong, text_muted, text_primary, text_secondary, wash,
};

/// Packs the six thermodynamics series visibility toggles into a single bitmask.
pub(crate) fn thermo_visibility_mask(ui: &AnalyticsUiState) -> u8 {
    (u8::from(ui.show_ke))
        | (u8::from(ui.show_pe) << 1)
        | (u8::from(ui.show_tot) << 2)
        | (u8::from(ui.show_temp) << 3)
        | (u8::from(ui.show_msqv) << 4)
        | (u8::from(ui.show_pressure) << 5)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RobustRangeKey {
    thermo_gen: u64,
    visibility_mask: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ThermoSummaryKey {
    thermo_gen: u64,
    n_particles: usize,
    is_3d: bool,
    ensemble: Ensemble,
    stats_discard_bits: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DiffusionFitKey {
    msd_gen: u64,
    is_3d: bool,
    msd_fit_skip_bits: u32,
}

#[cfg(test)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DerivedRecomputeCounters {
    pub robust_range: u64,
    pub thermo_summary: u64,
    pub diffusion_fit: u64,
    pub thermo_points: u64,
    pub velocity_plot: u64,
    pub rdf_points: u64,
    pub sq_points: u64,
    pub msd_points: u64,
    pub order_history_points: u64,
    pub cluster_bars: u64,
    pub density_points: u64,
}

/// Lazy derived UI computations and plot buffers memoized on `AnalyticsCache` generations.
/// Generation `0` is reserved for uninitialized entries; live generations start at `1`.
#[derive(Default)]
struct AnalyticsDerivedCache {
    robust_range_key: Option<RobustRangeKey>,
    robust_range: Option<(f64, f64)>,

    thermo_summary_key: Option<ThermoSummaryKey>,
    thermo_summary: Option<ThermoSummary>,

    diffusion_fit_key: Option<DiffusionFitKey>,
    diffusion_fit: Option<DiffusionFit>,

    thermo_points_gen: u64,
    thermo_ke: Vec<PlotPoint>,
    thermo_pe: Vec<PlotPoint>,
    thermo_tot: Vec<PlotPoint>,
    thermo_temp: Vec<PlotPoint>,
    thermo_msqv: Vec<PlotPoint>,
    thermo_pressure: Vec<PlotPoint>,

    velocity_gen: u64,
    velocity_bars: Vec<Bar>,
    velocity_mb: Vec<PlotPoint>,

    rdf_points_gen: u64,
    rdf_total: Vec<PlotPoint>,
    rdf_pairs: Vec<(String, Vec<PlotPoint>)>,

    sq_points_gen: u64,
    sq_points: Vec<PlotPoint>,

    msd_points_gen: u64,
    msd_points: Vec<PlotPoint>,

    order_history_gen: u64,
    order_history_points: Vec<PlotPoint>,

    cluster_bars_gen: u64,
    cluster_bars: Vec<Bar>,

    density_points_gen: u64,
    density_total: Vec<PlotPoint>,
    density_species: Vec<(String, Vec<PlotPoint>)>,

    #[cfg(test)]
    counters: DerivedRecomputeCounters,
}

impl AnalyticsDerivedCache {
    /// Drops cached derived values and resets cache keys to uninitialized (`0`/`None`)
    /// without resetting test instrumentation counters.
    fn clear_entries(&mut self) {
        self.robust_range_key = None;
        self.robust_range = None;
        self.thermo_summary_key = None;
        self.thermo_summary = None;
        self.diffusion_fit_key = None;
        self.diffusion_fit = None;
        self.thermo_points_gen = 0;
        self.thermo_ke.clear();
        self.thermo_pe.clear();
        self.thermo_tot.clear();
        self.thermo_temp.clear();
        self.thermo_msqv.clear();
        self.thermo_pressure.clear();
        self.velocity_gen = 0;
        self.velocity_bars.clear();
        self.velocity_mb.clear();
        self.rdf_points_gen = 0;
        self.rdf_total.clear();
        self.rdf_pairs.clear();
        self.sq_points_gen = 0;
        self.sq_points.clear();
        self.msd_points_gen = 0;
        self.msd_points.clear();
        self.order_history_gen = 0;
        self.order_history_points.clear();
        self.cluster_bars_gen = 0;
        self.cluster_bars.clear();
        self.density_points_gen = 0;
        self.density_total.clear();
        self.density_species.clear();
    }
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

    thermo_gen: u64,
    msd_gen: u64,
    velocity_gen: u64,
    rdf_gen: u64,
    order_gen: u64,
    cluster_gen: u64,
    density_gen: u64,

    derived: AnalyticsDerivedCache,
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
            thermo_gen: 1,
            msd_gen: 1,
            velocity_gen: 1,
            rdf_gen: 1,
            order_gen: 1,
            cluster_gen: 1,
            density_gen: 1,
            derived: AnalyticsDerivedCache::default(),
        }
    }

    pub fn order_gen(&self) -> u64 {
        self.order_gen
    }

    #[cfg(test)]
    pub(crate) fn derived_counters(&self) -> DerivedRecomputeCounters {
        self.derived.counters
    }

    pub fn push_thermo(&mut self, point: ThermoPoint) {
        self.thermo_history.push(point);
        self.thermo_gen = self.thermo_gen.wrapping_add(1);
    }

    pub fn clear_thermo(&mut self) {
        self.thermo_history.clear();
        self.energy_reference = None;
        self.thermo_gen = self.thermo_gen.wrapping_add(1);
    }

    pub fn sample_msd(&mut self, snapshot: &ParticleSnapshot) {
        self.msd_tracker.sample(snapshot);
        self.msd_gen = self.msd_gen.wrapping_add(1);
    }

    pub fn reset_msd(&mut self, snapshot: &ParticleSnapshot) {
        self.msd_tracker.reset(snapshot);
        self.msd_gen = self.msd_gen.wrapping_add(1);
    }

    pub fn set_velocity_hist(&mut self, hist: VelocityHistogram) {
        self.velocity_hist = Some(hist);
        self.velocity_gen = self.velocity_gen.wrapping_add(1);
    }

    pub fn set_clusters(&mut self, clusters: ClusterResult) {
        self.clusters = Some(clusters);
        self.cluster_gen = self.cluster_gen.wrapping_add(1);
    }

    /// Stores order metrics with the ids of the snapshot they belong to, and records the
    /// global order (ψ₆ in 2D, q₆ in 3D) over time.
    pub fn set_order(&mut self, order: OrderMetrics, snapshot: &ParticleSnapshot) {
        self.set_order_values(
            order,
            snapshot.orig_ids.clone(),
            snapshot.sim_time,
            snapshot.is_3d,
        );
    }

    /// Stores precomputed order metrics and snapshot metadata from a background worker.
    pub fn set_order_values(
        &mut self,
        order: OrderMetrics,
        orig_ids: Vec<u32>,
        sim_time: f64,
        is_3d: bool,
    ) {
        let value = if is_3d {
            order.q6_global
        } else {
            order.psi6_global
        } as f64;
        let t = sim_time;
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
        self.order_orig_ids = orig_ids;
        self.order_gen = self.order_gen.wrapping_add(1);
    }

    /// Stores a fresh `g(r)` and what follows from it: the first shell and `S(q)`.
    pub fn set_rdf(&mut self, rdf: RdfResult, snapshot: &ParticleSnapshot) {
        let rho = number_density(snapshot);
        let shells = rdf_shells(&rdf.r_bins, &rdf.total_gr, rho, snapshot.is_3d);
        let structure = structure_factor(&rdf.r_bins, &rdf.total_gr, rho, snapshot.is_3d, 140);
        self.set_rdf_values(rdf, shells, structure);
    }

    /// Stores precomputed `g(r)`, shells, and `S(q)` from a background worker.
    pub fn set_rdf_values(
        &mut self,
        rdf: RdfResult,
        shells: Option<RdfShells>,
        structure: Option<StructureFactor>,
    ) {
        self.shells = shells;
        self.structure = structure;
        self.rdf = Some(rdf);
        self.rdf_gen = self.rdf_gen.wrapping_add(1);
    }

    pub fn set_density(&mut self, snapshot: &ParticleSnapshot, axis: usize, bins: usize) {
        self.density = density_profile(snapshot, axis, bins);
        self.density_gen = self.density_gen.wrapping_add(1);
    }

    /// Stores a precomputed density profile from a background worker.
    pub fn set_density_value(&mut self, density: DensityProfile) {
        self.density = Some(density);
        self.density_gen = self.density_gen.wrapping_add(1);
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
        self.thermo_gen = self.thermo_gen.wrapping_add(1);
        self.msd_gen = self.msd_gen.wrapping_add(1);
        self.velocity_gen = self.velocity_gen.wrapping_add(1);
        self.rdf_gen = self.rdf_gen.wrapping_add(1);
        self.order_gen = self.order_gen.wrapping_add(1);
        self.cluster_gen = self.cluster_gen.wrapping_add(1);
        self.density_gen = self.density_gen.wrapping_add(1);
        self.derived.clear_entries();
    }

    /// Returns the cached robust y-range for the active thermodynamics series, computing it
    /// lazily only when `ui.robust_y` is enabled and `(thermo_gen, visibility_mask)` changed.
    pub(crate) fn thermo_robust_range(&mut self, ui: &AnalyticsUiState) -> Option<(f64, f64)> {
        if !ui.robust_y {
            return None;
        }
        let key = RobustRangeKey {
            thermo_gen: self.thermo_gen,
            visibility_mask: thermo_visibility_mask(ui),
        };
        if self.derived.robust_range_key != Some(key) {
            let pts = self.thermo_history.points();
            let col = |f: fn(&ThermoPoint) -> f32| -> Vec<f64> {
                pts.iter().map(|p| f(p) as f64).collect()
            };
            let mut series = Vec::new();
            for (on, f) in [
                (
                    ui.show_ke,
                    (|p| p.kinetic_energy) as fn(&ThermoPoint) -> f32,
                ),
                (ui.show_pe, |p| p.potential_energy),
                (ui.show_tot, |p| p.total_energy),
                (ui.show_temp, |p| p.temperature),
                (ui.show_msqv, |p| p.msqv),
                (ui.show_pressure, |p| p.pressure),
            ] {
                if on {
                    series.push(col(f));
                }
            }
            self.derived.robust_range = robust_range_series(&series);
            self.derived.robust_range_key = Some(key);
            #[cfg(test)]
            {
                self.derived.counters.robust_range += 1;
            }
        }
        self.derived.robust_range
    }

    /// Returns the cached thermodynamics summary, recomputing only when its inputs change.
    pub(crate) fn thermo_summary_cached(
        &mut self,
        is_3d: bool,
        ensemble: Ensemble,
        stats_discard: f32,
    ) -> Option<&ThermoSummary> {
        let n_particles = self.n_particles.max(1);
        let key = ThermoSummaryKey {
            thermo_gen: self.thermo_gen,
            n_particles,
            is_3d,
            ensemble,
            stats_discard_bits: stats_discard.to_bits(),
        };
        if self.derived.thermo_summary_key != Some(key) {
            self.derived.thermo_summary = thermo_summary(
                self.thermo_history.points(),
                n_particles,
                is_3d,
                ensemble,
                stats_discard as f64,
            );
            self.derived.thermo_summary_key = Some(key);
            #[cfg(test)]
            {
                self.derived.counters.thermo_summary += 1;
            }
        }
        self.derived.thermo_summary.as_ref()
    }

    /// Returns the cached MSD diffusion fit, recomputing only when its inputs change.
    pub(crate) fn diffusion_fit_cached(
        &mut self,
        is_3d: bool,
        msd_fit_skip: f32,
    ) -> Option<DiffusionFit> {
        let key = DiffusionFitKey {
            msd_gen: self.msd_gen,
            is_3d,
            msd_fit_skip_bits: msd_fit_skip.to_bits(),
        };
        if self.derived.diffusion_fit_key != Some(key) {
            self.derived.diffusion_fit =
                diffusion_fit(self.msd_tracker.history(), is_3d, msd_fit_skip as f64);
            self.derived.diffusion_fit_key = Some(key);
            #[cfg(test)]
            {
                self.derived.counters.diffusion_fit += 1;
            }
        }
        self.derived.diffusion_fit
    }

    pub(crate) fn ensure_thermo_plot_points(&mut self) {
        if self.derived.thermo_points_gen == self.thermo_gen {
            return;
        }
        let pts = self.thermo_history.points();
        let n = pts.len();
        self.derived.thermo_ke.clear();
        self.derived.thermo_pe.clear();
        self.derived.thermo_tot.clear();
        self.derived.thermo_temp.clear();
        self.derived.thermo_msqv.clear();
        self.derived.thermo_pressure.clear();
        self.derived.thermo_ke.reserve(n);
        self.derived.thermo_pe.reserve(n);
        self.derived.thermo_tot.reserve(n);
        self.derived.thermo_temp.reserve(n);
        self.derived.thermo_msqv.reserve(n);
        self.derived.thermo_pressure.reserve(n);
        for p in pts {
            self.derived
                .thermo_ke
                .push(PlotPoint::new(p.time, p.kinetic_energy as f64));
            self.derived
                .thermo_pe
                .push(PlotPoint::new(p.time, p.potential_energy as f64));
            self.derived
                .thermo_tot
                .push(PlotPoint::new(p.time, p.total_energy as f64));
            self.derived
                .thermo_temp
                .push(PlotPoint::new(p.time, p.temperature as f64));
            self.derived
                .thermo_msqv
                .push(PlotPoint::new(p.time, p.msqv as f64));
            self.derived
                .thermo_pressure
                .push(PlotPoint::new(p.time, p.pressure as f64));
        }
        self.derived.thermo_points_gen = self.thermo_gen;
        #[cfg(test)]
        {
            self.derived.counters.thermo_points += 1;
        }
    }

    pub(crate) fn ensure_velocity_plot_data(&mut self) {
        if self.derived.velocity_gen == self.velocity_gen {
            return;
        }
        self.derived.velocity_bars.clear();
        self.derived.velocity_mb.clear();
        if let Some(vh) = &self.velocity_hist {
            let width = if vh.bin_centers.len() >= 2 {
                ((vh.bin_centers[1] - vh.bin_centers[0]) * 0.85) as f64
            } else {
                0.2
            };
            self.derived.velocity_bars.extend(
                vh.bin_centers
                    .iter()
                    .zip(vh.densities.iter())
                    .map(|(&x, &y)| Bar::new(x as f64, y as f64).width(width)),
            );
            self.derived.velocity_mb.extend(
                vh.bin_centers
                    .iter()
                    .zip(vh.maxwell_boltzmann.iter())
                    .map(|(&x, &y)| PlotPoint::new(x as f64, y as f64)),
            );
        }
        self.derived.velocity_gen = self.velocity_gen;
        #[cfg(test)]
        {
            self.derived.counters.velocity_plot += 1;
        }
    }

    pub(crate) fn ensure_rdf_plot_points(&mut self) {
        if self.derived.rdf_points_gen == self.rdf_gen {
            return;
        }
        self.derived.rdf_total.clear();
        self.derived.rdf_pairs.clear();
        if let Some(rdf) = &self.rdf {
            self.derived.rdf_total.extend(
                rdf.r_bins
                    .iter()
                    .zip(rdf.total_gr.iter())
                    .map(|(&r, &g)| PlotPoint::new(r as f64, g as f64)),
            );
            self.derived.rdf_pairs.reserve(rdf.pair_gr.len());
            for (pair_name, vals) in &rdf.pair_gr {
                let pts: Vec<PlotPoint> = rdf
                    .r_bins
                    .iter()
                    .zip(vals.iter())
                    .map(|(&r, &g)| PlotPoint::new(r as f64, g as f64))
                    .collect();
                self.derived.rdf_pairs.push((pair_name.clone(), pts));
            }
        }
        self.derived.rdf_points_gen = self.rdf_gen;
        #[cfg(test)]
        {
            self.derived.counters.rdf_points += 1;
        }
    }

    pub(crate) fn ensure_sq_plot_points(&mut self) {
        if self.derived.sq_points_gen == self.rdf_gen {
            return;
        }
        self.derived.sq_points.clear();
        if let Some(sq) = &self.structure {
            self.derived
                .sq_points
                .extend(sq.q.iter().zip(&sq.s).map(|(&q, &s)| PlotPoint::new(q, s)));
        }
        self.derived.sq_points_gen = self.rdf_gen;
        #[cfg(test)]
        {
            self.derived.counters.sq_points += 1;
        }
    }

    pub(crate) fn ensure_msd_plot_points(&mut self) {
        if self.derived.msd_points_gen == self.msd_gen {
            return;
        }
        self.derived.msd_points.clear();
        self.derived.msd_points.extend(
            self.msd_tracker
                .history()
                .iter()
                .map(|m| PlotPoint::new(m.time, m.msd as f64)),
        );
        self.derived.msd_points_gen = self.msd_gen;
        #[cfg(test)]
        {
            self.derived.counters.msd_points += 1;
        }
    }

    pub(crate) fn ensure_order_history_plot_points(&mut self) {
        if self.derived.order_history_gen == self.order_gen {
            return;
        }
        self.derived.order_history_points.clear();
        self.derived
            .order_history_points
            .extend(self.order_history.iter().map(|&p| PlotPoint::from(p)));
        self.derived.order_history_gen = self.order_gen;
        #[cfg(test)]
        {
            self.derived.counters.order_history_points += 1;
        }
    }

    pub(crate) fn ensure_cluster_bars(&mut self) {
        if self.derived.cluster_bars_gen == self.cluster_gen {
            return;
        }
        self.derived.cluster_bars.clear();
        if let Some(cl) = &self.clusters {
            self.derived.cluster_bars.extend(
                cl.size_histogram
                    .iter()
                    .map(|&(size, count)| Bar::new(size as f64, count as f64).width(0.75)),
            );
        }
        self.derived.cluster_bars_gen = self.cluster_gen;
        #[cfg(test)]
        {
            self.derived.counters.cluster_bars += 1;
        }
    }

    pub(crate) fn ensure_density_plot_points(&mut self) {
        if self.derived.density_points_gen == self.density_gen {
            return;
        }
        self.derived.density_total.clear();
        self.derived.density_species.clear();
        if let Some(d) = &self.density {
            self.derived.density_total.extend(
                d.centers
                    .iter()
                    .zip(&d.total)
                    .map(|(&x, &y)| PlotPoint::new(x, y)),
            );
            self.derived.density_species.reserve(d.per_species.len());
            for (name, v) in &d.per_species {
                let pts: Vec<PlotPoint> = d
                    .centers
                    .iter()
                    .zip(v)
                    .map(|(&x, &y)| PlotPoint::new(x, y))
                    .collect();
                self.derived.density_species.push((name.clone(), pts));
            }
        }
        self.derived.density_points_gen = self.density_gen;
        #[cfg(test)]
        {
            self.derived.counters.density_points += 1;
        }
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
    cache: &mut AnalyticsCache,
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
                if compact_button(ui, lang.tr("清空", "Clear")).clicked() {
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
            let robust = cache.thermo_robust_range(&state.analytics);
            cache.ensure_thermo_plot_points();
            Plot::new("thermo_plot")
                .height(150.0)
                .legend(Legend::default())
                .show(ui, |plot_ui| {
                    if let Some((lo, hi)) = robust {
                        plot_ui.set_plot_bounds_y(lo..=hi);
                    }
                    if state.analytics.show_ke {
                        plot_ui.line(
                            Line::new(
                                lang.tr("动能 KE", "KE"),
                                PlotPoints::Borrowed(&cache.derived.thermo_ke),
                            )
                            .color(series_blue()),
                        );
                    }
                    if state.analytics.show_pe {
                        plot_ui.line(
                            Line::new(
                                lang.tr("势能 PE", "PE"),
                                PlotPoints::Borrowed(&cache.derived.thermo_pe),
                            )
                            .color(amber()),
                        );
                    }
                    if state.analytics.show_tot {
                        plot_ui.line(
                            Line::new(
                                lang.tr("总能 Etot", "Etot"),
                                PlotPoints::Borrowed(&cache.derived.thermo_tot),
                            )
                            .color(emerald()),
                        );
                    }
                    if state.analytics.show_temp {
                        plot_ui.line(
                            Line::new(
                                lang.tr("温度 T", "T"),
                                PlotPoints::Borrowed(&cache.derived.thermo_temp),
                            )
                            .color(rose()),
                        );
                    }
                    if state.analytics.show_msqv {
                        plot_ui.line(
                            Line::new(
                                lang.tr("均方速度", "<v^2>"),
                                PlotPoints::Borrowed(&cache.derived.thermo_msqv),
                            )
                            .color(series_violet()),
                        );
                    }
                    if state.analytics.show_pressure {
                        plot_ui.line(
                            Line::new(
                                lang.tr("压强 P", "P"),
                                PlotPoints::Borrowed(&cache.derived.thermo_pressure),
                            )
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
                let resp = ui.add(Slider::new(&mut bins, 12..=64));
                if resp.changed() {
                    state.analytics.velocity_bins = bins as usize;
                }
                if resp.drag_stopped() || resp.lost_focus() {
                    action = AnalyticsAction::RefreshDistributions;
                }
                if compact_button(ui, lang.tr("刷新", "Refresh")).clicked() {
                    action = AnalyticsAction::RefreshDistributions;
                }
            });

            if let Some((mean_speed, rms_speed)) =
                cache.velocity_hist.as_ref().map(|vh| (vh.mean_speed, vh.rms_speed))
            {
                ui.label(
                    RichText::new(format!(
                        "<|v|>={mean_speed:.3}   v_rms={rms_speed:.3}"
                    ))
                    .size(11.0)
                    .monospace()
                    .color(text_secondary()),
                );
                cache.ensure_velocity_plot_data();
                let bars = cache.derived.velocity_bars.clone();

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
                                PlotPoints::Borrowed(&cache.derived.velocity_mb),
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
                let resp = ui.add(Slider::new(&mut state.analytics.rdf_r_max, 4.0..=40.0));
                if resp.drag_stopped() || resp.lost_focus() {
                    action = AnalyticsAction::RefreshDistributions;
                }
            });
            ui.horizontal(|ui| {
                let mut bins = state.analytics.rdf_bins as u32;
                ui.label(lang.tr("分箱数", "Bins"));
                let resp = ui.add(Slider::new(&mut bins, 24..=160));
                if resp.changed() {
                    state.analytics.rdf_bins = bins as usize;
                }
                if resp.drag_stopped() || resp.lost_focus() {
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
            if cache.rdf.is_some() {
                cache.ensure_rdf_plot_points();
                let shells = cache.shells;
                Plot::new("rdf_plot")
                    .height(145.0)
                    .legend(Legend::default())
                    .show(ui, |plot_ui| {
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
                        plot_ui.line(
                            Line::new(
                                lang.tr("总径向分布 g(r)", "Total g(r)"),
                                PlotPoints::Borrowed(&cache.derived.rdf_total),
                            )
                            .color(strong())
                            .width(2.0),
                        );
                        if state.analytics.rdf_show_pairs {
                            for (idx, (pair_name, pts)) in cache.derived.rdf_pairs.iter().enumerate()
                            {
                                let col = PAIR_PALETTE[idx % PAIR_PALETTE.len()];
                                plot_ui.line(
                                    Line::new(pair_name, PlotPoints::Borrowed(pts)).color(col),
                                );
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
                if compact_button(ui, lang.tr("计算序参量", "Compute Order")).clicked() {
                    action = AnalyticsAction::ComputeOrder;
                }
                if compact_button(ui, lang.tr("重置 MSD 起点", "Reset MSD t0")).clicked() {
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
            let fit = cache.diffusion_fit_cached(is_3d, state.analytics.msd_fit_skip);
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
            cache.ensure_msd_plot_points();
            let fit_line = fit.map(|f| {
                [
                    PlotPoint::new(f.t_from, f.slope * f.t_from + f.intercept),
                    PlotPoint::new(f.t_to, f.slope * f.t_to + f.intercept),
                ]
            });
            Plot::new("msd_plot")
                .height(125.0)
                .legend(Legend::default())
                .show(ui, |plot_ui| {
                    plot_ui.line(
                        Line::new("MSD(t)", PlotPoints::Borrowed(&cache.derived.msd_points))
                            .color(emerald())
                            .width(2.0),
                    );
                    if let Some(line) = &fit_line {
                        plot_ui.line(
                            Line::new(
                                lang.tr("线性拟合", "Linear fit"),
                                PlotPoints::Borrowed(line),
                            )
                            .color(amber())
                            .style(egui_plot::LineStyle::dashed_dense())
                            .width(1.5),
                        );
                    }
                });
            if cache.order_history.len() >= 2 {
                let name = if is_3d { "q₆(t)" } else { "ψ₆(t)" };
                cache.ensure_order_history_plot_points();
                Plot::new("order_history_plot")
                    .height(100.0)
                    .legend(Legend::default())
                    .include_y(0.0)
                    .include_y(1.0)
                    .show(ui, |plot_ui| {
                        plot_ui.line(
                            Line::new(
                                name,
                                PlotPoints::Borrowed(&cache.derived.order_history_points),
                            )
                            .color(accent())
                            .width(1.8),
                        );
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

            if let Some((num_clusters, noise_count, largest_cluster, mean_size)) =
                cache.clusters.as_ref().map(|cl| {
                    (
                        cl.num_clusters,
                        cl.noise_count,
                        cl.largest_cluster,
                        cl.mean_size,
                    )
                })
            {
                card_frame(false).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let cl_txt = match lang {
                            UiLang::Zh => format!("{num_clusters} 个簇"),
                            UiLang::En => format!("{num_clusters} clusters"),
                        };
                        let noise_txt = match lang {
                            UiLang::Zh => format!("{noise_count} 噪声"),
                            UiLang::En => format!("{noise_count} noise"),
                        };
                        let max_txt = match lang {
                            UiLang::Zh => format!("最大 {largest_cluster}"),
                            UiLang::En => format!("max {largest_cluster}"),
                        };
                        pill_badge(ui, &cl_txt, accent(), accent_dim());
                        pill_badge(ui, &noise_txt, amber(), amber_dim());
                        pill_badge(ui, &max_txt, emerald(), emerald_dim());
                    });
                    let mean_txt = match lang {
                        UiLang::Zh => format!("平均簇规模: {mean_size:.2}"),
                        UiLang::En => format!("Mean cluster size: {mean_size:.2}"),
                    };
                    ui.label(
                        RichText::new(mean_txt)
                            .size(11.0)
                            .monospace()
                            .color(text_primary()),
                    );
                });

                cache.ensure_cluster_bars();
                let bars = cache.derived.cluster_bars.clone();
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

/// The statistics card under the thermodynamics plot: means with block-averaged errors,
/// spreads and drifts, the heat capacity and the number of independent samples.
fn statistics_card(ui: &mut Ui, state: &mut StudioState, cache: &mut AnalyticsCache) {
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
    let Some(sum) = cache.thermo_summary_cached(is_3d, ensemble, state.analytics.stats_discard)
    else {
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
    let rows: [(&str, &SeriesStats); 5] = [
        (lang.tr("温度 T", "T"), &sum.temperature),
        (lang.tr("动能 KE", "KE"), &sum.kinetic),
        (lang.tr("势能 PE", "PE"), &sum.potential),
        (lang.tr("总能 E", "Etot"), &sum.total),
        (lang.tr("压强 P", "P"), &sum.pressure),
    ];
    card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::Grid::new("stats_grid")
            .num_columns(4)
            .striped(true)
            .spacing([10.0, 3.0])
            .show(ui, |ui| {
                let head = |ui: &mut Ui, t: &str| {
                    ui.label(RichText::new(t).size(10.5).color(text_muted()));
                };
                head(ui, "");
                head(ui, lang.tr("均值 ± SEM", "mean ± SEM"));
                head(ui, "σ");
                head(ui, lang.tr("漂移 /t", "drift /t"));
                ui.end_row();
                for (name, st) in rows {
                    ui.label(RichText::new(name).size(11.5).color(text_primary()));
                    ui.label(
                        RichText::new(format_pm(st.mean, st.sem))
                            .size(11.0)
                            .monospace()
                            .color(accent()),
                    );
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
        if compact_button(ui, lang.tr("复制为表格", "Copy as table"))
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
fn structure_section(ui: &mut Ui, state: &StudioState, cache: &mut AnalyticsCache) {
    let lang = state.lang;
    section_header(
        ui,
        lang.tr("6. 静态结构因子 S(q)", "6. Static structure factor S(q)"),
    );
    let Some(peak) = cache.structure.as_ref().map(|sq| sq.peak) else {
        ui.label(
            RichText::new(lang.tr("等待 g(r) 计算…", "Waiting for g(r)…"))
                .size(11.0)
                .color(text_muted()),
        );
        return;
    };
    if let Some((q, s)) = peak {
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
    cache.ensure_sq_plot_points();
    let peak_pt = peak.map(|(q, s)| PlotPoint::new(q, s));
    Plot::new("sq_plot")
        .height(120.0)
        .legend(Legend::default())
        .show(ui, |plot_ui| {
            plot_ui.line(
                Line::new("S(q)", PlotPoints::Borrowed(&cache.derived.sq_points))
                    .color(accent())
                    .width(1.8),
            );
            if let Some(pt) = &peak_pt {
                plot_ui.points(
                    Points::new("q*", PlotPoints::Borrowed(std::slice::from_ref(pt)))
                        .radius(4.0)
                        .color(amber()),
                );
            }
        });
}

/// Slab densities along an axis, per species, and how segregated the species are.
fn density_section(
    ui: &mut Ui,
    state: &mut StudioState,
    cache: &mut AnalyticsCache,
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
        let resp = ui.add(Slider::new(&mut bins, 8..=120).text(lang.tr("分层", "slabs")));
        if resp.changed() {
            state.analytics.density_bins = bins as usize;
        }
        if resp.drag_stopped() || resp.lost_focus() {
            *action = AnalyticsAction::RefreshDistributions;
        }
    });
    let Some((species_count, seg)) = cache
        .density
        .as_ref()
        .map(|d| (d.per_species.len(), d.segregation))
    else {
        return;
    };
    if species_count > 1 {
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
    cache.ensure_density_plot_points();
    Plot::new("density_plot")
        .height(125.0)
        .legend(Legend::default())
        .include_y(0.0)
        .show(ui, |plot_ui| {
            plot_ui.line(
                Line::new(
                    lang.tr("总密度", "Total"),
                    PlotPoints::Borrowed(&cache.derived.density_total),
                )
                .color(strong())
                .width(1.8),
            );
            if cache.derived.density_species.len() > 1 {
                for (i, (name, pts)) in cache.derived.density_species.iter().enumerate() {
                    plot_ui.line(
                        Line::new(name, PlotPoints::Borrowed(pts))
                            .color(PAIR_PALETTE[i % PAIR_PALETTE.len()]),
                    );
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

    fn build_populated_analytics_cache(
        n_history: usize,
    ) -> (StudioState, AnalyticsCache, ParticleSnapshot) {
        let yaml = hive_core::builtin_presets()[0].yaml;
        let state =
            StudioState::from_yaml(yaml, Some("01_morse_liquids".into()), None, 42, UiLang::En)
                .expect("preset yaml");

        let mut snap = ParticleSnapshot {
            positions: (0..24)
                .map(|i| [(i % 6) as f32 * 5.0 + 2.0, (i / 6) as f32 * 5.0 + 2.0, 0.0])
                .collect(),
            velocities: (0..24)
                .map(|i| [(i as f32 * 0.3).sin(), (i as f32 * 0.5).cos(), 0.0])
                .collect(),
            forces: vec![[0.0; 3]; 24],
            potential_energies: vec![-1.5; 24],
            unwrapped_positions: (0..24)
                .map(|i| [(i % 6) as f32 * 5.0 + 2.0, (i / 6) as f32 * 5.0 + 2.0, 0.0])
                .collect(),
            types: (0..24).map(|i| (i % 2) as u32).collect(),
            orig_ids: (0..24u32).collect(),
            local_counts: vec![3.0; 24],
            cluster_ids: None,
            step: 0,
            sim_time: 0.0,
            box_size: [40.0, 40.0, 40.0],
            is_3d: false,
            boundary: hive_core::BoundaryMode::Periodic,
            species_names: vec!["A".into(), "B".into()],
            species_masses: vec![1.0, 1.0],
            species_radii: vec![1.0, 1.0],
        };

        let mut cache = AnalyticsCache::new();
        cache.n_particles = snap.len();
        cache.reset_msd(&snap);

        for i in 0..n_history {
            let t = i as f64 * 0.1;
            let spike = if i == 0 { 1.0e5_f32 } else { 0.0 };
            let ke = 50.0 + (i as f32 * 0.1).sin() * 2.0;
            let pe = -120.0 + spike + (i as f32 * 0.07).cos() * 3.0;
            cache.push_thermo(ThermoPoint {
                step: i as u64,
                time: t,
                kinetic_energy: ke,
                potential_energy: pe,
                total_energy: ke + pe,
                temperature: 2.0 + (i as f32 * 0.1).sin() * 0.1,
                msqv: 4.0 + (i as f32 * 0.1).sin() * 0.2,
                pressure: 0.5 + (i as f32 * 0.05).cos() * 0.05,
                per_species_msqv: vec![4.0, 4.0],
            });
            snap.step = i as u64 + 1;
            snap.sim_time = t + 0.1;
            for (k, p) in snap.unwrapped_positions.iter_mut().enumerate() {
                p[0] += 0.05 * ((k % 3) as f32 + 1.0);
                p[1] += 0.03 * ((k % 2) as f32 + 1.0);
            }
            cache.sample_msd(&snap);
        }

        cache.set_velocity_hist(hive_analytics::compute_velocity_histogram(&snap, 32));
        let rdf = hive_analytics::compute_rdf(&snap, &state.effective_config, 16.0, 64);
        cache.set_rdf(rdf, &snap);

        let ord1 = hive_analytics::compute_order_metrics(&snap, None);
        let mut snap_earlier = snap.clone();
        snap_earlier.sim_time = 0.1;
        cache.set_order(ord1.clone(), &snap_earlier);
        cache.set_order(ord1, &snap);

        let clusters = hive_analytics::dbscan_clusters(
            &snap,
            &hive_analytics::ClusterOptions {
                species_filter: None,
                radius: 6.0,
                min_points: 2,
            },
        );
        cache.set_clusters(clusters);
        cache.set_density(&snap, 0, 20);

        (state, cache, snap)
    }

    fn run_analytics_tab_frame(
        ctx: &egui::Context,
        state: &mut StudioState,
        cache: &mut AnalyticsCache,
    ) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(420.0, 2400.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = show_analytics_tab(ui, state, cache);
            });
        });
        out.textures_delta.clear();
    }

    #[test]
    fn analytics_derived_cache_parity_hits_and_selective_invalidation() {
        let (mut state, mut cache, snap) = build_populated_analytics_cache(48);
        let ctx = egui::Context::default();

        // Frame 1 populates all derived caches lazily.
        run_analytics_tab_frame(&ctx, &mut state, &mut cache);
        let c1 = cache.derived_counters();
        assert_eq!(c1.robust_range, 1);
        assert_eq!(c1.thermo_summary, 1);
        assert_eq!(c1.diffusion_fit, 1);
        assert_eq!(c1.thermo_points, 1);
        assert_eq!(c1.velocity_plot, 1);
        assert_eq!(c1.rdf_points, 1);
        assert_eq!(c1.sq_points, 1);
        assert_eq!(c1.msd_points, 1);
        assert_eq!(c1.order_history_points, 1);
        assert_eq!(c1.cluster_bars, 1);
        assert_eq!(c1.density_points, 1);

        // Exact numerical parity against uncached computations.
        let pts_vec = cache.thermo_history.points().to_vec();
        let expected_robust = robust_range_series(&[
            pts_vec.iter().map(|p| p.kinetic_energy as f64).collect(),
            pts_vec.iter().map(|p| p.potential_energy as f64).collect(),
            pts_vec.iter().map(|p| p.total_energy as f64).collect(),
            pts_vec.iter().map(|p| p.temperature as f64).collect(),
        ]);
        assert_eq!(cache.thermo_robust_range(&state.analytics), expected_robust);

        let (ens, _) = ensemble_of(&state.effective_config, state.annealing_enabled);
        let expected_sum = thermo_summary(
            &pts_vec,
            cache.n_particles.max(1),
            state.effective_config.simulation.three_dimensions,
            ens,
            state.analytics.stats_discard as f64,
        );
        assert_eq!(
            cache.thermo_summary_cached(
                state.effective_config.simulation.three_dimensions,
                ens,
                state.analytics.stats_discard,
            ),
            expected_sum.as_ref()
        );

        let expected_fit = diffusion_fit(
            cache.msd_tracker.history(),
            state.effective_config.simulation.three_dimensions,
            state.analytics.msd_fit_skip as f64,
        );
        assert_eq!(
            cache.diffusion_fit_cached(
                state.effective_config.simulation.three_dimensions,
                state.analytics.msd_fit_skip,
            ),
            expected_fit
        );
        assert_eq!(cache.derived.thermo_ke.len(), pts_vec.len());
        assert_eq!(
            cache.derived.thermo_ke[5],
            PlotPoint::new(pts_vec[5].time, pts_vec[5].kinetic_energy as f64)
        );

        // Frames 2 and 3 with unchanged data/UI state perform ZERO recomputations.
        run_analytics_tab_frame(&ctx, &mut state, &mut cache);
        run_analytics_tab_frame(&ctx, &mut state, &mut cache);
        assert_eq!(cache.derived_counters(), c1);

        // Changing stats_discard recomputes ONLY thermo_summary.
        state.analytics.stats_discard = 0.35;
        run_analytics_tab_frame(&ctx, &mut state, &mut cache);
        let c2 = cache.derived_counters();
        assert_eq!(c2.thermo_summary, c1.thermo_summary + 1);
        assert_eq!(c2.robust_range, c1.robust_range);
        assert_eq!(c2.diffusion_fit, c1.diffusion_fit);
        assert_eq!(c2.thermo_points, c1.thermo_points);

        // Changing msd_fit_skip recomputes ONLY diffusion_fit.
        state.analytics.msd_fit_skip = 0.45;
        run_analytics_tab_frame(&ctx, &mut state, &mut cache);
        let c3 = cache.derived_counters();
        assert_eq!(c3.diffusion_fit, c2.diffusion_fit + 1);
        assert_eq!(c3.thermo_summary, c2.thermo_summary);
        assert_eq!(c3.msd_points, c2.msd_points);

        // Toggling a show_* flag recomputes ONLY robust_range (not thermo_points or summary).
        state.analytics.show_pressure = true;
        run_analytics_tab_frame(&ctx, &mut state, &mut cache);
        let c4 = cache.derived_counters();
        assert_eq!(c4.robust_range, c3.robust_range + 1);
        assert_eq!(c4.thermo_points, c3.thermo_points);
        assert_eq!(c4.thermo_summary, c3.thermo_summary);

        // Disabling robust_y returns None without recomputing.
        state.analytics.robust_y = false;
        assert_eq!(cache.thermo_robust_range(&state.analytics), None);
        run_analytics_tab_frame(&ctx, &mut state, &mut cache);
        assert_eq!(cache.derived_counters(), c4);

        // Changing ensemble (e.g. NVE) recomputes ONLY thermo_summary.
        state.effective_config.simulation.integrator = IntegratorMode::VelocityVerlet;
        state.effective_config.simulation.thermostat = ThermostatMode::None;
        state.annealing_enabled = false;
        run_analytics_tab_frame(&ctx, &mut state, &mut cache);
        let c5 = cache.derived_counters();
        assert_eq!(c5.thermo_summary, c4.thermo_summary + 1);
        assert_eq!(c5.diffusion_fit, c4.diffusion_fit);
        assert_eq!(c5.thermo_points, c4.thermo_points);

        // Changing is_3d recomputes ONLY thermo_summary and diffusion_fit.
        state.effective_config.simulation.three_dimensions = true;
        run_analytics_tab_frame(&ctx, &mut state, &mut cache);
        let c6 = cache.derived_counters();
        assert_eq!(c6.thermo_summary, c5.thermo_summary + 1);
        assert_eq!(c6.diffusion_fit, c5.diffusion_fit + 1);
        assert_eq!(c6.thermo_points, c5.thermo_points);
        assert_eq!(c6.msd_points, c5.msd_points);

        // Clearing thermo history advances thermo_gen and clears stale outputs.
        cache.clear_thermo();
        state.analytics.robust_y = true;
        assert_eq!(cache.thermo_robust_range(&state.analytics), None);
        assert!(cache
            .thermo_summary_cached(true, Ensemble::Nve, state.analytics.stats_discard)
            .is_none());
        cache.ensure_thermo_plot_points();
        assert!(cache.derived.thermo_ke.is_empty());

        // Resetting MSD advances msd_gen and clears stale fit/points.
        cache.reset_msd(&snap);
        assert!(cache
            .diffusion_fit_cached(true, state.analytics.msd_fit_skip)
            .is_none());
        cache.ensure_msd_plot_points();
        assert!(cache.derived.msd_points.is_empty());

        // clear_all advances all generations and clears all derived buffers.
        let prev_order_gen = cache.order_gen();
        cache.clear_all();
        assert_ne!(cache.order_gen(), prev_order_gen);
        assert!(cache.derived.rdf_total.is_empty());
        assert!(cache.derived.sq_points.is_empty());
        assert!(cache.derived.density_total.is_empty());
    }

    #[test]
    #[ignore]
    fn bench_analytics_derived_2048_history() {
        let (state, mut cache, _) = build_populated_analytics_cache(2048);
        let (ens, _) = ensemble_of(&state.effective_config, state.annealing_enabled);
        let is_3d = state.effective_config.simulation.three_dimensions;
        let iters = 200u32;

        // Baseline: uncached per-frame derived work on 2,048 history points.
        let t0 = std::time::Instant::now();
        for _ in 0..iters {
            let pts = cache.thermo_history.points();
            let series = vec![
                pts.iter().map(|p| p.kinetic_energy as f64).collect(),
                pts.iter().map(|p| p.potential_energy as f64).collect(),
                pts.iter().map(|p| p.total_energy as f64).collect(),
                pts.iter().map(|p| p.temperature as f64).collect(),
            ];
            std::hint::black_box(robust_range_series(&series));
            std::hint::black_box(thermo_summary(
                pts,
                cache.n_particles.max(1),
                is_3d,
                ens,
                state.analytics.stats_discard as f64,
            ));
            std::hint::black_box(diffusion_fit(
                cache.msd_tracker.history(),
                is_3d,
                state.analytics.msd_fit_skip as f64,
            ));
            let ke: Vec<[f64; 2]> = pts
                .iter()
                .map(|p| [p.time, p.kinetic_energy as f64])
                .collect();
            let pe: Vec<[f64; 2]> = pts
                .iter()
                .map(|p| [p.time, p.potential_energy as f64])
                .collect();
            let tot: Vec<[f64; 2]> = pts
                .iter()
                .map(|p| [p.time, p.total_energy as f64])
                .collect();
            let temp: Vec<[f64; 2]> = pts.iter().map(|p| [p.time, p.temperature as f64]).collect();
            let msd: Vec<[f64; 2]> = cache
                .msd_tracker
                .history()
                .iter()
                .map(|m| [m.time, m.msd as f64])
                .collect();
            std::hint::black_box((ke, pe, tot, temp, msd));
        }
        let uncached_us = t0.elapsed().as_secs_f64() * 1e6 / iters as f64;

        // Warm caches once.
        let _ = cache.thermo_robust_range(&state.analytics);
        let _ = cache.thermo_summary_cached(is_3d, ens, state.analytics.stats_discard);
        let _ = cache.diffusion_fit_cached(is_3d, state.analytics.msd_fit_skip);
        cache.ensure_thermo_plot_points();
        cache.ensure_velocity_plot_data();
        cache.ensure_rdf_plot_points();
        cache.ensure_sq_plot_points();
        cache.ensure_msd_plot_points();
        cache.ensure_order_history_plot_points();
        cache.ensure_cluster_bars();
        cache.ensure_density_plot_points();

        // Cached hit path.
        let t1 = std::time::Instant::now();
        for _ in 0..iters {
            std::hint::black_box(cache.thermo_robust_range(&state.analytics));
            std::hint::black_box(cache.thermo_summary_cached(
                is_3d,
                ens,
                state.analytics.stats_discard,
            ));
            std::hint::black_box(cache.diffusion_fit_cached(is_3d, state.analytics.msd_fit_skip));
            cache.ensure_thermo_plot_points();
            cache.ensure_velocity_plot_data();
            cache.ensure_rdf_plot_points();
            cache.ensure_sq_plot_points();
            cache.ensure_msd_plot_points();
            cache.ensure_order_history_plot_points();
            cache.ensure_cluster_bars();
            cache.ensure_density_plot_points();
            std::hint::black_box((
                PlotPoints::Borrowed(&cache.derived.thermo_ke),
                PlotPoints::Borrowed(&cache.derived.thermo_pe),
                PlotPoints::Borrowed(&cache.derived.thermo_tot),
                PlotPoints::Borrowed(&cache.derived.thermo_temp),
                PlotPoints::Borrowed(&cache.derived.msd_points),
            ));
        }
        let cached_us = t1.elapsed().as_secs_f64() * 1e6 / iters as f64;
        let speedup = uncached_us / cached_us.max(1e-6);
        println!(
            "analytics derived (2048 history): uncached={uncached_us:.2} us/frame, cached={cached_us:.4} us/frame, speedup={speedup:.1}x"
        );
        assert!(speedup >= 10.0, "expected >=10x speedup, got {speedup:.1}x");
    }
}
