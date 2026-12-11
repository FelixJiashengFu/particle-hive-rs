use egui::{Color32, RichText, ScrollArea, Slider, Ui};
use egui_plot::{Bar, BarChart, Legend, Line, Plot, PlotPoint, PlotPoints, Points, Polygon, VLine};
use hive_analytics::{
    density_profile, diffusion_fit_with_origin, number_density, rdf_shells, structure_factor,
    thermo_summary, ClusterResult, DensityProfile, DiffusionFit, Ensemble, MsdPoint, MsdTracker,
    OrderMetrics, RdfResult, RdfShells, SeriesStats, StructureFactor, ThermoHistory, ThermoPoint,
    ThermoSummary, VelocityHistogram,
};
use hive_core::ParticleSnapshot;
#[cfg(test)]
use hive_core::{IntegratorMode, ThermostatMode};

use crate::app_state::{ActivePlotBrush, StudioState};
use crate::ui::i18n::UiLang;
use crate::ui::math::{formula, formula_styled};
use crate::ui::theme::{
    accent, accent_dim, amber, amber_dim, card_frame, compact_button, emerald, emerald_dim,
    labeled_combo_box, pill_badge, rose, scientific_notation, section_header, strong, text_muted,
    text_primary, text_secondary, wash,
};

/// Particle count above which automatic heavy analytics (RDF, S(q), order parameters) are paused
/// to avoid UI stalls; users can still trigger them manually.
pub const HEAVY_ANALYTICS_LIMIT: usize = 12_000;

/// Returns `true` when automatic heavy analytics (RDF, S(q), order parameters) are paused for the
/// current particle count.
pub fn heavy_analytics_paused(n_particles: usize) -> bool {
    n_particles > HEAVY_ANALYTICS_LIMIT
}

fn heavy_analytics_notice_text(
    lang: UiLang,
    metric_zh: &str,
    metric_en: &str,
    hint_zh: &str,
    hint_en: &str,
) -> String {
    match lang {
        UiLang::Zh => format!("粒子数超过 {HEAVY_ANALYTICS_LIMIT}，已暂停自动更新{metric_zh}；{hint_zh}"),
        UiLang::En => format!("Automatic {metric_en} updates are paused above {HEAVY_ANALYTICS_LIMIT} particles; {hint_en}"),
        UiLang::Uk => format!(
            "Понад {HEAVY_ANALYTICS_LIMIT} частинок. Автооновлення ({}) призупинено. {}",
            lang.tr(metric_zh, metric_en),
            lang.tr(hint_zh, hint_en)
        ),
    }
}

fn show_heavy_analytics_notice(
    ui: &mut Ui,
    lang: UiLang,
    metric_zh: &str,
    metric_en: &str,
    hint_zh: &str,
    hint_en: &str,
) {
    let text = heavy_analytics_notice_text(lang, metric_zh, metric_en, hint_zh, hint_en);
    ui.label(RichText::new(text).size(10.5).color(amber()));
}

type RobustRangeKey = (u64, u8);
type ThermoSummaryKey = (u64, usize, bool, Ensemble, u64);
type DiffusionFitKey = (u64, bool, u64);
type ThermoField = fn(&ThermoPoint) -> f32;

/// Cached analytics results displayed in the right-hand Analytics panel.
/// Identifies one cached plot series: a static name plus an index (pair, species, ...).
pub type PlotBufferId = (&'static str, usize);

/// `egui_plot` point buffers built from analytics data and drawn with `PlotPoints::Borrowed`,
/// so a frame whose data and options are unchanged allocates and converts nothing.
#[derive(Default)]
pub struct PlotBufferCache {
    entries: std::collections::HashMap<PlotBufferId, (Option<u64>, Vec<PlotPoint>)>,
    #[cfg(test)]
    rebuilds: usize,
}

impl PlotBufferCache {
    /// Hashes the generation and options a buffer depends on into its cache key.
    pub fn key(parts: impl std::hash::Hash) -> u64 {
        use std::hash::Hasher;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        parts.hash(&mut h);
        h.finish()
    }

    /// Rebuilds the buffer for `id` only when `key` changed since it was last built.
    pub fn ensure(&mut self, id: PlotBufferId, key: u64, build: impl FnOnce(&mut Vec<PlotPoint>)) {
        let entry = self.entries.entry(id).or_insert((None, Vec::new()));
        if entry.0 != Some(key) {
            entry.1.clear();
            build(&mut entry.1);
            entry.0 = Some(key);
            #[cfg(test)]
            {
                self.rebuilds += 1;
            }
        }
    }

    /// The buffer last built for `id` (empty if never built).
    pub fn get(&self, id: PlotBufferId) -> &[PlotPoint] {
        self.entries.get(&id).map_or(&[], |(_, pts)| pts.as_slice())
    }

    #[cfg(test)]
    pub fn rebuild_count(&self) -> usize {
        self.rebuilds
    }
}

pub struct AnalyticsCache {
    pub thermo_history: ThermoHistory,
    pub kinetic_only_pressure_through_step: Option<u64>,
    pub velocity_hist: Option<VelocityHistogram>,
    pub rdf: Option<RdfResult>,
    pub msd_tracker: MsdTracker,
    pub order: Option<OrderMetrics>,
    /// `orig_id`s of the snapshot `order` was computed on, in its index order.
    pub order_orig_ids: Vec<u32>,
    pub clusters: Option<ClusterResult>,
    pub materials: Option<hive_analytics::MaterialMorphology>,
    pub materials_pending: Option<u64>,
    pub materials_error: Option<String>,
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
    /// Simulation step at which heavy/snapshot observables were last computed.
    pub last_heavy_step: Option<u64>,
    /// Generation counters bumped whenever underlying raw histories change.
    pub thermo_gen: u64,
    pub msd_gen: u64,
    pub order_gen: u64,
    pub velocity_gen: u64,
    pub rdf_gen: u64,
    pub density_gen: u64,
    pub cluster_gen: u64,
    /// Plot point buffers derived from the series above, rebuilt only when their key changes.
    pub plot_buffers: PlotBufferCache,
    cached_robust_range: Option<(RobustRangeKey, Option<(f64, f64)>)>,
    cached_thermo_summary: Option<(ThermoSummaryKey, Option<ThermoSummary>)>,
    cached_diffusion_fit: Option<(DiffusionFitKey, Option<DiffusionFit>)>,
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
            kinetic_only_pressure_through_step: None,
            velocity_hist: None,
            rdf: None,
            msd_tracker: MsdTracker::new(),
            order: None,
            order_orig_ids: Vec::new(),
            clusters: None,
            materials: None,
            materials_pending: None,
            materials_error: None,
            last_sample_step: 0,
            energy_reference: None,
            shells: None,
            structure: None,
            density: None,
            order_history: Vec::new(),
            n_particles: 0,
            last_heavy_step: None,
            thermo_gen: 0,
            msd_gen: 0,
            order_gen: 0,
            velocity_gen: 0,
            rdf_gen: 0,
            density_gen: 0,
            cluster_gen: 0,
            plot_buffers: PlotBufferCache::default(),
            cached_robust_range: None,
            cached_thermo_summary: None,
            cached_diffusion_fit: None,
        }
    }

    /// Appends a thermodynamic sample and invalidates derived thermo caches.
    pub fn push_thermo(&mut self, point: ThermoPoint) {
        let restarted = self
            .thermo_history
            .latest()
            .is_some_and(|p| point.step < p.step || point.time < p.time);
        self.thermo_history.push(point);
        if restarted
            || self.kinetic_only_pressure_through_step.is_some_and(|step| {
                self.thermo_history
                    .points()
                    .first()
                    .is_some_and(|p| p.step > step)
            })
        {
            self.kinetic_only_pressure_through_step = None;
        }
        self.thermo_gen = self.thermo_gen.wrapping_add(1);
        self.cached_robust_range = None;
        self.cached_thermo_summary = None;
    }

    /// Clears the thermodynamic history and invalidates derived thermo caches.
    pub fn clear_thermo(&mut self) {
        self.thermo_history.clear();
        self.kinetic_only_pressure_through_step = None;
        self.energy_reference = None;
        self.thermo_gen = self.thermo_gen.wrapping_add(1);
        self.cached_robust_range = None;
        self.cached_thermo_summary = None;
    }

    /// Drops thermodynamic samples after `max_step` (branching live from a historical frame)
    /// and invalidates derived thermo caches. The NVE energy reference is kept: a branch
    /// continues the same run.
    pub fn truncate_thermo_after_step(&mut self, max_step: u64) {
        self.thermo_history.truncate_after_step(max_step);
        self.kinetic_only_pressure_through_step =
            self.kinetic_only_pressure_through_step.and_then(|step| {
                self.thermo_history
                    .points()
                    .iter()
                    .rev()
                    .find(|p| p.step <= step)
                    .map(|p| p.step)
            });
        self.thermo_gen = self.thermo_gen.wrapping_add(1);
        self.cached_robust_range = None;
        self.cached_thermo_summary = None;
    }

    /// Samples MSD from `snapshot` and invalidates the cached diffusion fit.
    pub fn sample_msd(&mut self, snapshot: &ParticleSnapshot) -> MsdPoint {
        let pt = self.msd_tracker.sample(snapshot);
        self.msd_gen = self.msd_gen.wrapping_add(1);
        self.cached_diffusion_fit = None;
        pt
    }

    /// Appends a precomputed MSD sample from the background worker and invalidates the cached
    /// diffusion fit.
    pub fn push_msd_sample(&mut self, point: MsdPoint) {
        self.msd_tracker.push_sample(point);
        self.msd_gen = self.msd_gen.wrapping_add(1);
        self.cached_diffusion_fit = None;
    }

    /// Resets the MSD reference frame to `snapshot` and invalidates the cached diffusion fit.
    pub fn reset_msd(&mut self, snapshot: &ParticleSnapshot) {
        self.msd_tracker.reset(snapshot);
        self.msd_gen = self.msd_gen.wrapping_add(1);
        self.cached_diffusion_fit = None;
    }

    /// Cached robust y-range for the enabled thermodynamic series bitmask.
    pub fn robust_range(&mut self, series_mask: u8) -> Option<(f64, f64)> {
        let key = (self.thermo_gen, series_mask);
        if let Some((cached_key, cached_val)) = self.cached_robust_range {
            if cached_key == key {
                return cached_val;
            }
        }
        let pts = self.thermo_history.points();
        let extractors: [(u8, ThermoField); 6] = [
            (1 << 0, |p| p.kinetic_energy),
            (1 << 1, |p| p.potential_energy),
            (1 << 2, |p| p.total_energy),
            (1 << 3, |p| p.temperature),
            (1 << 4, |p| p.msqv),
            (1 << 5, |p| p.pressure),
        ];
        let mut series = Vec::new();
        for (bit, f) in extractors {
            if series_mask & bit != 0 {
                series.push(pts.iter().map(|p| f(p) as f64).collect());
            }
        }
        let val = robust_range_series(&series);
        self.cached_robust_range = Some((key, val));
        val
    }

    /// Cached thermodynamic statistics summary keyed by history generation and parameters.
    pub fn thermo_summary(
        &mut self,
        n_particles: usize,
        is_3d: bool,
        ensemble: Ensemble,
        stats_discard: f64,
    ) -> Option<&ThermoSummary> {
        let key = (
            self.thermo_gen,
            n_particles,
            is_3d,
            ensemble,
            stats_discard.to_bits(),
        );
        let hit = self
            .cached_thermo_summary
            .as_ref()
            .is_some_and(|(k, _)| *k == key);
        if !hit {
            let computed = thermo_summary(
                self.thermo_history.points(),
                n_particles,
                is_3d,
                ensemble,
                stats_discard,
            );
            self.cached_thermo_summary = Some((key, computed));
        }
        self.cached_thermo_summary
            .as_ref()
            .and_then(|(_, v)| v.as_ref())
    }

    /// Cached Einstein diffusion fit keyed by MSD generation and fit parameters.
    pub fn diffusion_fit(&mut self, is_3d: bool, msd_fit_skip: f64) -> Option<DiffusionFit> {
        let key = (self.msd_gen, is_3d, msd_fit_skip.to_bits());
        if let Some((cached_key, cached_val)) = self.cached_diffusion_fit {
            if cached_key == key {
                return cached_val;
            }
        }
        let val = diffusion_fit_with_origin(
            self.msd_tracker.history(),
            is_3d,
            msd_fit_skip,
            Some(self.msd_tracker.origin_time()),
        );
        self.cached_diffusion_fit = Some((key, val));
        val
    }

    /// Stores order metrics with the ids of the snapshot they belong to, and records the
    /// global order (ψ₆ in 2D, q₆ in 3D) over time.
    pub fn set_order(&mut self, order: OrderMetrics, snapshot: &ParticleSnapshot) {
        self.set_order_precomputed(
            order,
            snapshot.orig_ids.clone(),
            snapshot.sim_time,
            snapshot.is_3d,
            true,
        );
    }

    /// Stores precomputed order metrics from the background analytics worker.
    /// When `record_history` is `false` (e.g. during replay scrubbing), only the displayed
    /// current-frame order metrics are updated and `order_history` is left intact.
    pub fn set_order_precomputed(
        &mut self,
        order: OrderMetrics,
        orig_ids: Vec<u32>,
        sim_time: f64,
        is_3d: bool,
        record_history: bool,
    ) {
        if record_history {
            let value = if is_3d {
                order.q6_global
            } else {
                order.psi6_global
            } as f64;
            if self.order_history.last().is_some_and(|p| sim_time < p[0]) {
                // Time went back: a reset or a new preset.
                self.order_history.clear();
            }
            if value.is_finite() && self.order_history.last().is_none_or(|p| sim_time > p[0]) {
                self.order_history.push([sim_time, value]);
                if self.order_history.len() > 1024 {
                    self.order_history.drain(0..self.order_history.len() - 1024);
                }
            }
        }
        self.order = Some(order);
        self.order_orig_ids = orig_ids;
        self.order_gen = self.order_gen.wrapping_add(1);
    }

    /// Drops order-history samples strictly after `max_time` (used when resuming live from a
    /// historical frame).
    pub fn truncate_order_after_time(&mut self, max_time: f64) {
        self.order_history.retain(|p| p[0] <= max_time);
        self.order_gen = self.order_gen.wrapping_add(1);
    }

    /// Stores a fresh `g(r)` and what follows from it: the first shell and `S(q)`.
    pub fn set_rdf(&mut self, rdf: RdfResult, snapshot: &ParticleSnapshot) {
        let rho = number_density(snapshot);
        let shells = rdf_shells(&rdf.r_bins, &rdf.total_gr, rho, snapshot.is_3d);
        let structure = structure_factor(&rdf.r_bins, &rdf.total_gr, rho, snapshot.is_3d, 140);
        self.set_rdf_precomputed(rdf, shells, structure);
    }

    /// Stores precomputed `g(r)`, coordination shells, and `S(q)` from the background worker.
    pub fn set_rdf_precomputed(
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

    /// Replaces the speed histogram (and invalidates its plot buffers).
    pub fn set_velocity_hist(&mut self, hist: Option<VelocityHistogram>) {
        self.velocity_hist = hist;
        self.velocity_gen = self.velocity_gen.wrapping_add(1);
    }

    /// Replaces the density profile (and invalidates its plot buffers).
    pub fn set_density_profile(&mut self, density: Option<DensityProfile>) {
        self.density = density;
        self.density_gen = self.density_gen.wrapping_add(1);
    }

    /// Replaces the DBSCAN clusters (and invalidates derived views).
    pub fn set_clusters(&mut self, clusters: Option<ClusterResult>) {
        self.clusters = clusters;
        self.cluster_gen = self.cluster_gen.wrapping_add(1);
    }

    /// Returns the RDF first-shell minimum radius for order-parameter neighbor cutoff, if available.
    pub fn rdf_order_cutoff(&self) -> Option<f32> {
        self.shells
            .and_then(|sh| sh.first_min_r)
            .map(|r| r as f32)
            .filter(|r| r.is_finite() && *r > 0.0)
    }

    pub fn set_density(&mut self, snapshot: &ParticleSnapshot, axis: usize, bins: usize) {
        self.set_density_profile(density_profile(snapshot, axis, bins));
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
        self.kinetic_only_pressure_through_step = None;
        self.velocity_hist = None;
        self.rdf = None;
        self.msd_tracker.clear();
        self.order = None;
        self.order_orig_ids.clear();
        self.clusters = None;
        self.materials = None;
        self.materials_pending = None;
        self.materials_error = None;
        self.last_sample_step = 0;
        self.energy_reference = None;
        self.shells = None;
        self.structure = None;
        self.density = None;
        self.order_history.clear();
        self.last_heavy_step = None;
        self.thermo_gen = self.thermo_gen.wrapping_add(1);
        self.msd_gen = self.msd_gen.wrapping_add(1);
        self.order_gen = self.order_gen.wrapping_add(1);
        self.velocity_gen = self.velocity_gen.wrapping_add(1);
        self.rdf_gen = self.rdf_gen.wrapping_add(1);
        self.density_gen = self.density_gen.wrapping_add(1);
        self.cluster_gen = self.cluster_gen.wrapping_add(1);
        self.cached_robust_range = None;
        self.cached_thermo_summary = None;
        self.cached_diffusion_fit = None;
    }
}

pub use hive_analytics::ensemble_of;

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
        format!(
            "{} ± {}",
            scientific_notation(value, 3),
            scientific_notation(err, 1)
        )
    } else {
        format!("{value:.digits$} ± {err:.digits$}")
    }
}

fn format_short(v: f64) -> String {
    if !v.is_finite() {
        "—".into()
    } else if v != 0.0 && (v.abs() >= 1e5 || v.abs() < 1e-3) {
        scientific_notation(v, 2)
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

/// Which distribution(s) should be recomputed on the background analytics worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DistributionTarget {
    Velocity,
    Rdf,
    Density,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalyticsAction {
    None,
    ClearThermo,
    RefreshDistribution {
        target: DistributionTarget,
        debounced: bool,
    },
    ResetMsd,
    ComputeOrder,
    ComputeClusters,
    ComputeMaterials,
    SaveMaterialsCsv,
    SaveThermoCsv,
    SaveSpeedsCsv,
    SaveRdfCsv,
    SaveMsdCsv,
    SaveOrderHistoryCsv,
    SaveClustersCsv,
    SaveStructureFactorCsv,
    SaveDensityProfileCsv,
}

/// Section header with a right-aligned `Save CSV` button (disabled until data is available).
pub(super) fn section_header_with_csv(
    ui: &mut Ui,
    title: &str,
    equation: Option<&str>,
    enabled: bool,
    lang: UiLang,
) -> bool {
    let mut clicked = false;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title.to_uppercase())
                .size(10.5)
                .strong()
                .extra_letter_spacing(0.6)
                .color(text_muted()),
        );
        if let Some(tex) = equation {
            formula_styled(ui, tex, 13.0, text_secondary());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(
                    enabled,
                    egui::Button::new(RichText::new(lang.tr("导出 CSV", "Save CSV")).size(11.0))
                        .small(),
                )
                .clicked()
            {
                clicked = true;
            }
        });
    });
    ui.add_space(2.0);
    clicked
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
const SECTIONS: [(&str, &str); 9] = [
    ("热力学", "Thermo"),
    ("统计", "Stats"),
    ("速率", "Speeds"),
    ("径向分布", "RDF"),
    ("序参量·MSD", "Order·MSD"),
    ("聚类", "Clusters"),
    ("结构因子", "Structure factor"),
    ("密度", "Density"),
    ("材料形貌", "Materials"),
];
const MATERIALS_SECTION: usize = SECTIONS.len() - 1;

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
    let lang = state.chrome.lang;

    // Quick jumps: the tab is long.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        for (k, label) in SECTIONS.iter().enumerate() {
            let text = lang.tr(label.0, label.1);
            if ui
                .add(
                    egui::Button::new(RichText::new(text).size(11.0).color(text_secondary()))
                        .fill(
                            if k == MATERIALS_SECTION && state.analytics.show_materials {
                                accent_dim()
                            } else {
                                wash(8)
                            },
                        )
                        .corner_radius(9),
                )
                .clicked()
            {
                state.analytics.show_materials = k == MATERIALS_SECTION;
                state.analytics.jump_to = (!state.analytics.show_materials).then_some(k as u8);
            }
        }
    });
    ui.add_space(2.0);
    if state.analytics.show_materials {
        ScrollArea::vertical()
            .id_salt("materials_scroll")
            .show(ui, |ui| {
                super::materials_tab::materials_section(ui, state, cache, &mut action);
            });
        return action;
    }
    ScrollArea::vertical()
        .id_salt("analytics_scroll")
        .show(ui, |ui| {
            jump_anchor(ui, state, 0);
            thermo_section(ui, state, cache, &mut action);
            jump_anchor(ui, state, 1);
            statistics_card(ui, state, cache);
            jump_anchor(ui, state, 2);
            velocity_section(ui, state, cache, &mut action);
            jump_anchor(ui, state, 3);
            rdf_section(ui, state, cache, &mut action);
            jump_anchor(ui, state, 4);
            order_msd_section(ui, state, cache, &mut action);
            jump_anchor(ui, state, 5);
            clusters_section(ui, state, cache, &mut action);
            jump_anchor(ui, state, 6);
            structure_section(ui, state, cache, &mut action);
            jump_anchor(ui, state, 7);
            density_section(ui, state, cache, &mut action);
        });

    action
}

fn thermo_series_mask(state: &StudioState) -> u8 {
    let a = &state.analytics;
    (u8::from(a.show_ke))
        | (u8::from(a.show_pe) << 1)
        | (u8::from(a.show_tot) << 2)
        | (u8::from(a.show_temp) << 3)
        | (u8::from(a.show_msqv) << 4)
        | (u8::from(a.show_pressure) << 5)
}

fn thermo_section(
    ui: &mut Ui,
    state: &mut StudioState,
    cache: &mut AnalyticsCache,
    action: &mut AnalyticsAction,
) {
    let lang = state.chrome.lang;
    if section_header_with_csv(
        ui,
        lang.tr("1. 热力学曲线", "1. Thermodynamics Time-Series"),
        None,
        !cache.thermo_history.is_empty(),
        lang,
    ) {
        *action = AnalyticsAction::SaveThermoCsv;
    }
    if let Some(step) = cache.kinetic_only_pressure_through_step {
        ui.label(format!("{} {step}.", lang.tr(
            "导入的 XYZ 帧缺少相互作用维里项，压强仅含动能项，直至步数",
            "Imported XYZ frames omit the interaction virial. Pressure is kinetic only through step",
        )));
    }
    ui.horizontal_wrapped(|ui| {
        for (enabled, caption, symbol) in [
            (
                &mut state.analytics.show_ke,
                lang.tr("动能", "Kinetic energy"),
                "K",
            ),
            (
                &mut state.analytics.show_pe,
                lang.tr("势能", "Potential energy"),
                "U",
            ),
            (
                &mut state.analytics.show_tot,
                lang.tr("总能", "Total energy"),
                r"E_{\mathrm{tot}}",
            ),
            (
                &mut state.analytics.show_temp,
                lang.tr("温度", "Temperature"),
                "T",
            ),
            (
                &mut state.analytics.show_msqv,
                lang.tr("均方速度", "Mean squared speed"),
                "⟨v^2⟩",
            ),
            (
                &mut state.analytics.show_pressure,
                lang.tr("压强", "Pressure"),
                "P",
            ),
        ] {
            ui.checkbox(enabled, caption).on_hover_ui(|ui| {
                formula(ui, symbol);
            });
        }
        if compact_button(ui, lang.tr("清空", "Clear")).clicked() {
            *action = AnalyticsAction::ClearThermo;
        }
    });

    if let Some(latest) = cache.thermo_history.latest() {
        ui.horizontal_wrapped(|ui| {
            for expression in [
                format!("T = {:.3}", latest.temperature),
                format!("⟨v^2⟩ = {:.3}", latest.msqv),
                format!("P = {:.3}", latest.pressure),
                format!(r"E_{{\mathrm{{tot}}}} = {:.1}", latest.total_energy),
            ] {
                formula_styled(ui, &expression, 14.0, accent());
            }
        });
    }

    ui.checkbox(
        &mut state.analytics.robust_y,
        lang.tr("忽略初始尖峰（稳健纵轴）", "Ignore start-up spikes (robust y-axis)"),
    )
    .on_hover_text(lang.tr(
        "随机初始构型中重叠的粒子会让最初的样本高出许多个数量级；纵轴改按前 1/4 之后样本的 1%–99% 分位范围",
        "Overlapping particles in a random start can put the first samples orders of magnitude off; the y-axis then spans the 1st–99th percentile of the samples after the first quarter",
    ));
    let robust = state
        .analytics
        .robust_y
        .then(|| cache.robust_range(thermo_series_mask(state)))
        .flatten();
    let pts = cache.thermo_history.points();
    let a = &state.analytics;
    let lines: [(bool, &str, Color32, ThermoField); 6] = [
        (
            a.show_ke,
            lang.tr("动能", "Kinetic energy"),
            series_blue(),
            |p| p.kinetic_energy,
        ),
        (
            a.show_pe,
            lang.tr("势能", "Potential energy"),
            amber(),
            |p| p.potential_energy,
        ),
        (
            a.show_tot,
            lang.tr("总能", "Total energy"),
            emerald(),
            |p| p.total_energy,
        ),
        (a.show_temp, lang.tr("温度", "Temperature"), rose(), |p| {
            p.temperature
        }),
        (
            a.show_msqv,
            lang.tr("均方速度", "Mean squared speed"),
            series_violet(),
            |p| p.msqv,
        ),
        (
            a.show_pressure,
            lang.tr("压强", "Pressure"),
            series_orange(),
            |p| p.pressure,
        ),
    ];
    // Point buffers are rebuilt only when the thermo history changes (not every frame).
    let thermo_key = PlotBufferCache::key(cache.thermo_gen);
    for (idx, (enabled, _, _, extract)) in lines.iter().enumerate() {
        if *enabled {
            cache
                .plot_buffers
                .ensure(("thermo", idx), thermo_key, |buf| {
                    buf.extend(
                        pts.iter()
                            .map(|p| PlotPoint::new(p.time, extract(p) as f64)),
                    );
                });
        }
    }
    let buffers = &cache.plot_buffers;
    Plot::new("thermo_plot")
        .height(150.0)
        .legend(Legend::default())
        .show(ui, |plot_ui| {
            if let Some((lo, hi)) = robust {
                plot_ui.set_plot_bounds_y(lo..=hi);
            }
            for (idx, (enabled, label, color, _)) in lines.into_iter().enumerate() {
                if enabled {
                    let series = PlotPoints::Borrowed(buffers.get(("thermo", idx)));
                    plot_ui.line(Line::new(label, series).color(color));
                }
            }
        });
}

fn apply_distribution_slider_response(
    resp: &egui::Response,
    target: DistributionTarget,
    action: &mut AnalyticsAction,
) {
    if resp.changed() {
        *action = AnalyticsAction::RefreshDistribution {
            target,
            debounced: resp.dragged(),
        };
    } else if resp.drag_stopped() || resp.lost_focus() {
        *action = AnalyticsAction::RefreshDistribution {
            target,
            debounced: false,
        };
    }
}

fn velocity_section(
    ui: &mut Ui,
    state: &mut StudioState,
    cache: &AnalyticsCache,
    action: &mut AnalyticsAction,
) {
    let lang = state.chrome.lang;
    if section_header_with_csv(
        ui,
        lang.tr(
            "2. 速率分布 & Maxwell-Boltzmann",
            "2. Velocity & Maxwell-Boltzmann",
        ),
        Some("P(v)"),
        cache.velocity_hist.is_some(),
        lang,
    ) {
        *action = AnalyticsAction::SaveSpeedsCsv;
    }
    ui.horizontal(|ui| {
        let mut bins = state.analytics.velocity_bins as u32;
        ui.label(lang.tr("分箱数", "Bins"));
        let resp = ui.add(Slider::new(&mut bins, 12..=64));
        if resp.changed() {
            state.analytics.velocity_bins = bins as usize;
        }
        apply_distribution_slider_response(&resp, DistributionTarget::Velocity, action);
        if compact_button(ui, lang.tr("刷新", "Refresh")).clicked() {
            *action = AnalyticsAction::RefreshDistribution {
                target: DistributionTarget::All,
                debounced: false,
            };
        }
    });

    if let Some(vh) = &cache.velocity_hist {
        ui.horizontal_wrapped(|ui| {
            formula_styled(
                ui,
                &format!("⟨|v|⟩ = {:.3}", vh.mean_speed),
                14.0,
                text_secondary(),
            );
            formula_styled(
                ui,
                &format!(r"v_{{\mathrm{{rms}}}} = {:.3}", vh.rms_speed),
                14.0,
                text_secondary(),
            );
        });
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

        let active_vel_brush = match state.analytics.active_brush {
            Some(ActivePlotBrush::Velocity { min, max }) => Some((min as f64, max as f64)),
            _ => None,
        };
        brush_status_row(
            ui,
            lang,
            active_vel_brush
                .map(|(lo, hi)| format!("{} {lo:.2}–{hi:.2}", lang.tr("速率", "Speed"))),
            &mut state.analytics.active_brush,
        );
        let resp = Plot::new("velocity_plot")
            .height(140.0)
            .allow_drag(false)
            .legend(Legend::default())
            .show(ui, |plot_ui| {
                plot_ui.bar_chart(
                    BarChart::new(lang.tr("速率分布", "Speed distribution"), bars)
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
                if let Some((lo, hi)) = active_vel_brush {
                    draw_brush_band(plot_ui, lo, hi);
                }
            });
        if let Some((lo, hi)) = read_horizontal_brush(
            &resp,
            0,
            &mut state.analytics.brush_drag_anchor,
            width * 0.5,
        ) {
            state.analytics.active_brush = Some(ActivePlotBrush::Velocity {
                min: lo as f32,
                max: hi as f32,
            });
        }
    } else {
        ui.label(
            RichText::new(lang.tr("正在采集速率样本...", "Collecting velocity samples..."))
                .size(11.0)
                .color(text_muted()),
        );
    }
}

fn rdf_section(
    ui: &mut Ui,
    state: &mut StudioState,
    cache: &mut AnalyticsCache,
    action: &mut AnalyticsAction,
) {
    let lang = state.chrome.lang;
    if section_header_with_csv(
        ui,
        lang.tr("3. 径向分布函数", "3. Radial distribution"),
        Some("g(r)"),
        cache.rdf.is_some(),
        lang,
    ) {
        *action = AnalyticsAction::SaveRdfCsv;
    }
    ui.horizontal(|ui| {
        ui.label(lang.tr("截断半径", "Cutoff radius"));
        formula(ui, r"r_{\mathrm{max}}");
        let resp = ui.add(Slider::new(&mut state.analytics.rdf_r_max, 4.0..=40.0));
        apply_distribution_slider_response(&resp, DistributionTarget::Rdf, action);
    });
    ui.horizontal(|ui| {
        let mut bins = state.analytics.rdf_bins as u32;
        ui.label(lang.tr("分箱数", "Bins"));
        let resp = ui.add(Slider::new(&mut bins, 24..=160));
        if resp.changed() {
            state.analytics.rdf_bins = bins as usize;
        }
        apply_distribution_slider_response(&resp, DistributionTarget::Rdf, action);
        ui.checkbox(
            &mut state.analytics.rdf_show_pairs,
            lang.tr("显示分对曲线", "Per-pair"),
        );
    });
    ui.horizontal(|ui| {
        if compact_button(ui, lang.tr("计算径向分布", "Compute RDF"))
            .on_hover_text(lang.tr(
                "刷新径向分布函数与静态结构因子",
                "Refresh the radial distribution and static structure factor",
            ))
            .clicked()
        {
            *action = AnalyticsAction::RefreshDistribution {
                target: DistributionTarget::Rdf,
                debounced: false,
            };
        }
    });
    if heavy_analytics_paused(cache.n_particles) {
        show_heavy_analytics_notice(
            ui,
            lang,
            "径向分布与结构因子",
            "RDF and structure-factor",
            "点击“计算径向分布”手动刷新。",
            "click \"Compute RDF\" to refresh manually.",
        );
    }

    if let Some(sh) = &cache.shells {
        let minimum = sh.first_min_r.map_or("—".into(), |v| format!("{v:.3}"));
        let coordination = sh.coordination.map_or("—".into(), |v| format!("{v:.2}"));
        ui.horizontal_wrapped(|ui| {
            ui.label(lang.tr("第一配位壳", "First coordination shell"));
            for expression in [
                format!(r"r_{{\mathrm{{peak}}}} = {:.3}", sh.first_peak_r),
                format!(r"g_{{\mathrm{{peak}}}} = {:.2}", sh.first_peak_g),
                format!(r"r_{{\mathrm{{min}}}} = {minimum}"),
                format!(r"n = {coordination}"),
            ] {
                formula_styled(ui, &expression, 13.0, text_secondary());
            }
        })
        .response
        .on_hover_ui(|ui| {
            ui.label(lang.tr(
                "第一谷以内的平均近邻数",
                "Mean neighbour count inside the first minimum",
            ));
            let integral = if state.sim.effective_config.simulation.three_dimensions {
                r"n = 4πρ ∫_{0}^{r_{\mathrm{min}}} g(r)r^2\,\mathrm{d}r"
            } else {
                r"n = 2πρ ∫_{0}^{r_{\mathrm{min}}} g(r)r\,\mathrm{d}r"
            };
            formula(ui, integral);
        });
    }
    if let Some(rdf) = &cache.rdf {
        let key = PlotBufferCache::key(cache.rdf_gen);
        cache.plot_buffers.ensure(("rdf_total", 0), key, |buf| {
            buf.extend(
                rdf.r_bins
                    .iter()
                    .zip(&rdf.total_gr)
                    .map(|(&r, &g)| PlotPoint::new(r as f64, g as f64)),
            );
        });
        if state.analytics.rdf_show_pairs {
            for (idx, (_, vals)) in rdf.pair_gr.iter().enumerate() {
                cache.plot_buffers.ensure(("rdf_pair", idx), key, |buf| {
                    buf.extend(
                        rdf.r_bins
                            .iter()
                            .zip(vals)
                            .map(|(&r, &g)| PlotPoint::new(r as f64, g as f64)),
                    );
                });
            }
        }
    }
    if let Some(rdf) = &cache.rdf {
        let shells = cache.shells;
        let buffers = &cache.plot_buffers;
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
                        lang.tr("总径向分布", "Total RDF"),
                        PlotPoints::Borrowed(buffers.get(("rdf_total", 0))),
                    )
                    .color(strong())
                    .width(2.0),
                );
                if state.analytics.rdf_show_pairs {
                    for (idx, (pair_name, _)) in rdf.pair_gr.iter().enumerate() {
                        let col = PAIR_PALETTE[idx % PAIR_PALETTE.len()];
                        let pts = PlotPoints::Borrowed(buffers.get(("rdf_pair", idx)));
                        plot_ui.line(Line::new(pair_name, pts).color(col));
                    }
                }
            });
    }
}

fn order_msd_summary_card(ui: &mut Ui, lang: UiLang, is_3d: bool, cache: &AnalyticsCache) {
    card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let Some(ord) = &cache.order {
            let (symbol, global_a, global_b, local_a, local_b) = if is_3d {
                (
                    "q",
                    ord.q4_global,
                    ord.q6_global,
                    ord.q4_local_mean,
                    ord.q6_local_mean,
                )
            } else {
                (
                    "ψ",
                    ord.psi4_global,
                    ord.psi6_global,
                    ord.psi4_local_mean,
                    ord.psi6_local_mean,
                )
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(if is_3d {
                    lang.tr("三维 Steinhardt 序参量", "3D Steinhardt order")
                } else {
                    lang.tr("二维键取向序参量", "2D bond-orientational order")
                });
                for (degree, value) in [(4, global_a), (6, global_b)] {
                    let global = if is_3d {
                        format!("Q_{degree}")
                    } else {
                        format!("|Ψ_{degree}|")
                    };
                    formula_styled(ui, &format!("{global} = {value:.4}"), 13.0, accent());
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(lang.tr("局部", "local"));
                for (degree, value) in [(4, local_a), (6, local_b)] {
                    let local = if is_3d {
                        format!("⟨{symbol}_{degree}⟩")
                    } else {
                        format!("⟨|{symbol}_{degree}|⟩")
                    };
                    formula_styled(ui, &format!("{local} = {value:.3}"), 13.0, text_secondary());
                }
                formula_styled(
                    ui,
                    &format!("r_c = {:.2}", ord.cutoff_used),
                    13.0,
                    text_secondary(),
                );
                ui.label(lang.tr("合格粒子", "Qualified sites"));
                formula_styled(
                    ui,
                    &format!("{:.0}%", ord.qualified_fraction * 100.0),
                    13.0,
                    text_secondary(),
                );
                formula_styled(
                    ui,
                    &format!(r"⟨n_{{\mathrm{{nb}}}}⟩ = {:.1}", ord.mean_neighbors),
                    13.0,
                    text_secondary(),
                );
            });
        } else {
            ui.label(
                RichText::new(lang.tr("尚未采样序参量", "Order metrics not yet sampled"))
                    .size(11.0)
                    .color(text_muted()),
            );
        }

        if let Some(msd) = cache.msd_tracker.latest() {
            ui.horizontal_wrapped(|ui| {
                formula_styled(
                    ui,
                    &format!(r"\mathrm{{MSD}} = {:.4}", msd.msd),
                    13.5,
                    emerald(),
                );
                ui.label(lang.tr("扩散系数", "Diffusion coefficient"));
                formula_styled(
                    ui,
                    &format!("D = {:.5}", msd.diffusion_coeff),
                    13.5,
                    emerald(),
                );
            });
        }
    });
}

fn order_msd_section(
    ui: &mut Ui,
    state: &mut StudioState,
    cache: &mut AnalyticsCache,
    action: &mut AnalyticsAction,
) {
    let lang = state.chrome.lang;
    let is_3d = state.sim.effective_config.simulation.three_dimensions;
    if section_header_with_csv(
        ui,
        lang.tr("4. 晶序参量与均方位移", "4. Order parameters and MSD"),
        None,
        !cache.msd_tracker.history().is_empty(),
        lang,
    ) {
        *action = AnalyticsAction::SaveMsdCsv;
    }
    ui.horizontal(|ui| {
        ui.checkbox(
            &mut state.analytics.auto_order,
            lang.tr("自动计算序参量", "Auto Order"),
        );
        if compact_button(ui, lang.tr("计算序参量", "Compute Order")).clicked() {
            *action = AnalyticsAction::ComputeOrder;
        }
        if compact_button(ui, lang.tr("重置 MSD 起点", "Reset MSD origin")).clicked() {
            *action = AnalyticsAction::ResetMsd;
        }
        if ui
            .add_enabled(
                !cache.order_history.is_empty(),
                egui::Button::new(RichText::new(lang.tr("导出序参量 CSV", "Order CSV")).size(11.0))
                    .small(),
            )
            .clicked()
        {
            *action = AnalyticsAction::SaveOrderHistoryCsv;
        }
    });
    if heavy_analytics_paused(cache.n_particles) {
        show_heavy_analytics_notice(
            ui,
            lang,
            "序参量",
            "order parameter",
            "点击“计算序参量”手动计算。",
            "click \"Compute Order\" to compute manually.",
        );
    }

    order_msd_summary_card(ui, lang, is_3d, cache);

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
        .on_hover_ui(|ui| {
            ui.label(lang.tr(
                "拟合时跳过早期弹道区间，选取后期线性段。",
                "Skip the initial ballistic regime and fit the late linear interval.",
            ));
            formula(ui, r"\mathrm{MSD} ∝ t^2");
        });
    });
    let fit = cache.diffusion_fit(is_3d, state.analytics.msd_fit_skip as f64);
    if let Some(f) = fit {
        let regime = match f.alpha {
            Some(a) if a > 1.6 => lang.tr("弹道", "ballistic"),
            Some(a) if a > 0.8 => lang.tr("扩散", "diffusive"),
            Some(_) => lang.tr("亚扩散 / 笼蔽", "sub-diffusive / caged"),
            None => "—",
        };
        let alpha_txt = f.alpha.map_or("—".into(), |a| format!("{a:.2}"));
        ui.horizontal_wrapped(|ui| {
            ui.label(lang.tr("线性拟合", "Linear fit"));
            for expression in [
                format!("D = {:.5}", f.d),
                format!("R^2 = {:.3}", f.r2),
                format!("α = {alpha_txt}"),
            ] {
                formula_styled(ui, &expression, 13.5, emerald());
            }
            ui.label(regime);
        })
        .response
        .on_hover_ui(|ui| {
            ui.label(lang.tr(
                "爱因斯坦关系与双对数斜率",
                "Einstein relation and log–log slope",
            ));
            formula(ui, r"\mathrm{MSD} = 2dDt");
            formula(ui, r"\mathrm{MSD} ∝ t^{α}");
        });
    }
    msd_and_order_plots(ui, lang, is_3d, cache, fit);
}

fn msd_and_order_plots(
    ui: &mut Ui,
    lang: UiLang,
    is_3d: bool,
    cache: &AnalyticsCache,
    fit: Option<DiffusionFit>,
) {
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
                Line::new(lang.tr("均方位移", "MSD"), PlotPoints::new(msd_pts))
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
                        .style(egui_plot::LineStyle::dashed_dense())
                        .width(1.5),
                );
            }
        });
    if cache.order_history.len() >= 2 {
        let name = if is_3d {
            lang.tr("六阶 Steinhardt 序", "Sixth-order Steinhardt parameter")
        } else {
            lang.tr("六重键取向序", "Sixfold bond order")
        };
        let pts = cache.order_history.clone();
        Plot::new("order_history_plot")
            .height(100.0)
            .legend(Legend::default())
            .include_y(0.0)
            .include_y(1.0)
            .show(ui, |plot_ui| {
                plot_ui.line(
                    Line::new(name, PlotPoints::new(pts))
                        .color(accent())
                        .width(1.8),
                );
            });
    }
}

fn clusters_section(
    ui: &mut Ui,
    state: &mut StudioState,
    cache: &AnalyticsCache,
    action: &mut AnalyticsAction,
) {
    let lang = state.chrome.lang;
    section_header(
        ui,
        lang.tr("5. DBSCAN 聚类分析", "5. Universal DBSCAN Clustering"),
    );
    let selected_label = match state.analytics.dbscan_species {
        None => lang.tr("全部物种", "ALL Species").to_string(),
        Some(idx) => state
            .sim
            .effective_config
            .particles
            .get(idx)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| format!("{} {idx}", lang.tr("物种", "Species"))),
    };

    ui.horizontal(|ui| {
        labeled_combo_box(
            ui,
            lang.tr("物种筛选", "Species"),
            "dbscan_species_combo",
            selected_label,
            None,
            |ui| {
                ui.selectable_value(
                    &mut state.analytics.dbscan_species,
                    None,
                    lang.tr("全部物种", "ALL Species"),
                );
                for (idx, sp) in state.sim.effective_config.particles.iter().enumerate() {
                    ui.selectable_value(&mut state.analytics.dbscan_species, Some(idx), &sp.name);
                }
            },
        );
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
            *action = AnalyticsAction::ComputeClusters;
        }
        ui.checkbox(&mut state.analytics.dbscan_auto, lang.tr("自动", "Auto"));
        if ui
            .add_enabled(
                cache.clusters.is_some(),
                egui::Button::new(lang.tr("导出 CSV", "Save CSV")),
            )
            .clicked()
        {
            *action = AnalyticsAction::SaveClustersCsv;
        }
    });

    if let Some(cl) = &cache.clusters {
        cluster_summary_and_plot(ui, state, cl);
    }
}

fn cluster_summary_and_plot(ui: &mut Ui, state: &mut StudioState, cl: &ClusterResult) {
    let lang = state.chrome.lang;
    card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            let cl_txt = match lang {
                UiLang::Zh => format!("{} 个簇", cl.num_clusters),
                UiLang::En => format!("{} clusters", cl.num_clusters),
                UiLang::Uk => format!("Кластерів: {}", cl.num_clusters),
            };
            let noise_txt = match lang {
                UiLang::Zh => format!("{} 噪声", cl.noise_count),
                UiLang::En => format!("{} noise", cl.noise_count),
                UiLang::Uk => format!("Шумових точок: {}", cl.noise_count),
            };
            let max_txt = match lang {
                UiLang::Zh => format!("最大 {}", cl.largest_cluster),
                UiLang::En => format!("max {}", cl.largest_cluster),
                UiLang::Uk => format!("макс. {}", cl.largest_cluster),
            };
            pill_badge(ui, &cl_txt, accent(), accent_dim());
            pill_badge(ui, &noise_txt, amber(), amber_dim());
            pill_badge(ui, &max_txt, emerald(), emerald_dim());
        });
        let mean_txt = match lang {
            UiLang::Zh => format!("平均簇规模: {:.2}", cl.mean_size),
            UiLang::En => format!("Mean cluster size: {:.2}", cl.mean_size),
            UiLang::Uk => format!("Середній розмір кластера: {:.2}", cl.mean_size),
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
    let active_cl_brush = match state.analytics.active_brush {
        Some(ActivePlotBrush::ClusterSize { min_size, max_size }) => {
            Some((min_size as f64, max_size as f64))
        }
        _ => None,
    };
    brush_status_row(
        ui,
        lang,
        active_cl_brush.map(|(lo, hi)| {
            format!(
                "{} {:.0}–{:.0}",
                lang.tr("簇规模", "size"),
                lo.ceil().max(1.0),
                hi.floor().max(1.0)
            )
        }),
        &mut state.analytics.active_brush,
    );
    let resp = Plot::new("cluster_hist_plot")
        .height(125.0)
        .allow_drag(false)
        .show(ui, |plot_ui| {
            plot_ui.bar_chart(
                BarChart::new(lang.tr("簇大小分布", "Cluster Sizes"), bars).color(accent()),
            );
            if let Some((lo, hi)) = active_cl_brush {
                draw_brush_band(plot_ui, lo, hi);
            }
        });
    if let Some((lo, hi)) =
        read_horizontal_brush(&resp, 1, &mut state.analytics.brush_drag_anchor, 0.45)
    {
        // Snap single-bar clicks to nearest integer bar width, keep drags inclusive.
        let (min_s, max_s) = if (hi - lo) <= 1.0 {
            let center = ((lo + hi) * 0.5).round().max(1.0);
            (center - 0.45, center + 0.45)
        } else {
            (lo, hi)
        };
        state.analytics.active_brush = Some(ActivePlotBrush::ClusterSize {
            min_size: min_s as f32,
            max_size: max_s as f32,
        });
    }
}

/// The statistics card under the thermodynamics plot: means with block-averaged errors,
/// spreads and drifts, the heat capacity and the number of independent samples.
fn statistics_card(ui: &mut Ui, state: &mut StudioState, cache: &mut AnalyticsCache) {
    let lang = state.chrome.lang;
    let is_3d = state.sim.effective_config.simulation.three_dimensions;
    let kinetic_only_pressure_through_step = cache.kinetic_only_pressure_through_step;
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
    let (ensemble, canonical) =
        ensemble_of(&state.sim.effective_config, state.sim.annealing_enabled);
    let n_particles = cache.n_particles.max(1);
    let Some(sum) = cache.thermo_summary(
        n_particles,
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
    card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        statistics_grid(ui, lang, sum);
        ui.add_space(3.0);
        let ens = match (ensemble, lang) {
            (Ensemble::Nve, UiLang::Zh) => "NVE · 动能涨落 (Lebowitz)",
            (Ensemble::Nve, UiLang::Uk) => "NVE · флуктуації кінетичної енергії (Лебовіц)",
            (Ensemble::Nve, UiLang::En) => "NVE · kinetic fluctuations (Lebowitz)",
            (Ensemble::Nvt, UiLang::Zh) => "NVT · 总能涨落",
            (Ensemble::Nvt, UiLang::Uk) => "NVT · флуктуації повної енергії",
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
        let cv_color = if canonical { emerald() } else { amber() };
        ui.horizontal_wrapped(|ui| {
            formula_styled(ui, &format!(r"\frac{{C_V}}{{Nk_{{\mathrm{{B}}}}}} = {cv}"), 14.5, cv_color);
            ui.label(RichText::new(ens).size(11.0).color(cv_color));
            if !warn.is_empty() {
                ui.label(RichText::new(warn.trim()).size(11.0).color(amber()));
            }
        }).response.on_hover_ui(|ui| {
            ui.label("NVT");
            formula(ui, r"\frac{C_V}{Nk_{\mathrm{B}}} = \frac{⟨(δE)^2⟩}{N(k_{\mathrm{B}}T)^2}");
            ui.label("NVE");
            formula(ui, r"⟨(δK)^2⟩ = \frac{dN(k_{\mathrm{B}}T)^2}{2} (1 - \frac{dNk_{\mathrm{B}}}{2C_V})");
            ui.label(lang.tr(
                "Berendsen 恒温器抑制能量涨落。退火期间目标温度随时间变化。",
                "The Berendsen thermostat damps energy fluctuations. The target temperature varies during annealing.",
            ));
        });
        let g = sum.temperature.inefficiency.max(1.0);
        ui.horizontal_wrapped(|ui| {
            for (label, value) in [
                (lang.tr("样本数", "Samples"), format!("n = {}", sum.temperature.n)),
                (lang.tr("统计低效度", "Inefficiency"), format!("g ≈ {g:.1}")),
                (lang.tr("有效样本数", "Effective samples"), format!(r"n_{{\mathrm{{eff}}}} ≈ {:.0}", sum.temperature.n as f64 / g)),
            ] {
                // Each caption and its value wrap as a single item on a narrow panel.
                let item = format!(r"\text{{{label}}}\; {value}");
                formula_styled(ui, &item, 12.5, text_secondary());
            }
        }).response.on_hover_ui(|ui| {
            ui.label(lang.tr(
                "相邻样本存在相关性。均值标准误采用 Flyvbjerg–Petersen 分块估计。",
                "The standard error of the mean uses Flyvbjerg–Petersen blocking to account for correlated samples.",
            ));
            formula(ui, r"n_{\mathrm{eff}} = \frac{n}{g}");
        });
        if compact_button(ui, lang.tr("复制为表格", "Copy as table"))
            .on_hover_text(lang.tr(
                "Markdown 表格，可直接粘贴到笔记或论文草稿",
                "A Markdown table for notes or drafts",
            ))
            .clicked()
        {
            let export_cfg = crate::export_helpers::export_config_from_ui(&state.analytics, false);
            let provenance =
                crate::export_helpers::provenance_from_studio(state, &export_cfg, "gpu", kinetic_only_pressure_through_step);
            let caveats = hive_analytics::ExportCaveats {
                canonical_fluctuations: canonical,
                non_canonical_reason: hive_analytics::non_canonical_reason(
                    &state.sim.effective_config,
                    state.sim.annealing_enabled,
                ),
                drift_significant: Some(hive_analytics::DriftSignificance::from_thermo_summary(
                    sum,
                )),
                omitted_reason: None,
                omitted_observables: Vec::new(),
            };
            let md = hive_analytics::format_thermo_markdown_table(sum, &provenance, &caveats);
            ui.ctx().copy_text(md);
        }
    });
}

fn statistics_grid(ui: &mut Ui, lang: UiLang, sum: &ThermoSummary) {
    let rows: [(&str, &str, &SeriesStats); 5] = [
        (lang.tr("温度", "Temp."), "T", &sum.temperature),
        (lang.tr("动能", "Kinetic"), "K", &sum.kinetic),
        (lang.tr("势能", "Potential"), "U", &sum.potential),
        (lang.tr("总能", "Total"), r"E_{\mathrm{tot}}", &sum.total),
        (lang.tr("压强", "Press."), "P", &sum.pressure),
    ];
    // A nested full-width card can leave just over 200 points on the smallest dock.
    // Keep each measurement intact there; horizontal scrolling hides the drift column.
    if ui.available_width() < 286.0 {
        for (i, (name, symbol, st)) in rows.into_iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            ui.horizontal_wrapped(|ui| {
                formula_styled(
                    ui,
                    &format!(r"\text{{{name}}}\; {symbol}"),
                    13.0,
                    text_primary(),
                );
                formula_styled(ui, &format_pm(st.mean, st.sem), 12.5, accent())
                    .on_hover_text(lang.tr("均值 ± SEM", "mean ± SEM"));
            });
            ui.horizontal_wrapped(|ui| {
                formula_styled(
                    ui,
                    &format!("σ = {}", format_short(st.std)),
                    12.5,
                    text_secondary(),
                );
                let drift = format!(
                    r"\text{{{}}}\; {}",
                    lang.tr("漂移率", "Drift rate"),
                    format_short(st.drift)
                );
                drift_readout(ui, lang, st, &drift);
            });
        }
        return;
    }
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
            formula_styled(ui, "σ", 13.0, text_muted());
            head(ui, lang.tr("漂移率", "Drift rate"));
            ui.end_row();
            for (name, symbol, st) in rows {
                formula_styled(
                    ui,
                    &format!(r"\text{{{name}}}\; {symbol}"),
                    13.0,
                    text_primary(),
                );
                formula_styled(ui, &format_pm(st.mean, st.sem), 12.5, accent());
                formula_styled(ui, &format_short(st.std), 12.5, text_primary());
                drift_readout(ui, lang, st, &format_short(st.drift));
                ui.end_row();
            }
        });
}

fn drift_readout(ui: &mut Ui, lang: UiLang, st: &SeriesStats, expression: &str) {
    // Three standard errors of the slope: a trend, not noise.
    let significant = st.drift_err.is_some_and(|err| st.drift.abs() > 3.0 * err);

    formula_styled(
        ui,
        expression,
        12.5,
        if significant {
            amber()
        } else {
            text_secondary()
        },
    )
    .on_hover_ui(|ui| {
        let note = match st.drift_err {
            Some(err) => {
                formula(
                    ui,
                    &format!(
                        "{} ± {}",
                        scientific_notation(st.drift, 3),
                        scientific_notation(err, 1)
                    ),
                );
                if significant {
                    lang.tr(
                        "漂移显著，可能尚未达到平衡。",
                        "Significant drift suggests the system may still be equilibrating.",
                    )
                } else {
                    lang.tr("漂移与噪声相当。", "Drift is within the noise.")
                }
            }
            None => lang.tr("采样时间跨度为零。", "The sample time span is zero."),
        };
        ui.label(note);
    });
}

/// `S(q)` from `g(r)`, with its main peak.
fn structure_section(
    ui: &mut Ui,
    state: &StudioState,
    cache: &AnalyticsCache,
    action: &mut AnalyticsAction,
) {
    let lang = state.chrome.lang;
    if section_header_with_csv(
        ui,
        lang.tr("6. 静态结构因子", "6. Static structure factor"),
        Some("S(q)"),
        cache.structure.is_some(),
        lang,
    ) {
        *action = AnalyticsAction::SaveStructureFactorCsv;
    }
    if heavy_analytics_paused(cache.n_particles) {
        show_heavy_analytics_notice(
            ui,
            lang,
            "结构因子",
            "structure-factor",
            "可在径向分布区域手动刷新。",
            "refresh it in the radial distribution section above.",
        );
    }
    let Some(sq) = &cache.structure else {
        if !heavy_analytics_paused(cache.n_particles) {
            ui.label(
                RichText::new(lang.tr("等待径向分布计算…", "Waiting for the radial distribution…"))
                    .size(11.0)
                    .color(text_muted()),
            );
        }
        return;
    };
    if let Some((q, s)) = sq.peak {
        ui.horizontal_wrapped(|ui| {
            for expression in [
                format!("q^* = {q:.3}"),
                format!("S(q^*) = {s:.2}"),
                format!(r"\frac{{2π}}{{q^*}} = {:.3}", 2.0 * std::f64::consts::PI / q),
            ] {
                formula_styled(ui, &expression, 13.0, text_secondary());
            }
        }).response.on_hover_ui(|ui| {
            ui.label(lang.tr("Lorch 窗傅里叶变换。三维简单液体的 Hansen–Verlet 冻结经验判据", "Lorch-windowed Fourier transform. Hansen–Verlet empirical freezing criterion for simple 3D liquids"));
            formula(ui, "S(q^*) ≈ 2.8");
        });
    }
    let pts: Vec<[f64; 2]> = sq.q.iter().zip(&sq.s).map(|(&q, &s)| [q, s]).collect();
    let peak = sq.peak;
    Plot::new("sq_plot")
        .height(120.0)
        .legend(Legend::default())
        .show(ui, |plot_ui| {
            plot_ui.line(
                Line::new(
                    lang.tr("结构因子", "Structure factor"),
                    PlotPoints::new(pts),
                )
                .color(accent())
                .width(1.8),
            );
            if let Some((q, s)) = peak {
                plot_ui.points(
                    Points::new(lang.tr("主峰", "Main peak"), vec![[q, s]])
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
    cache: &AnalyticsCache,
    action: &mut AnalyticsAction,
) {
    let lang = state.chrome.lang;
    let is_3d = state.sim.effective_config.simulation.three_dimensions;
    if section_header_with_csv(
        ui,
        lang.tr("7. 密度剖面", "7. Density profile"),
        Some(match state.analytics.density_axis {
            1 => "ρ(y)",
            2 => "ρ(z)",
            _ => "ρ(x)",
        }),
        cache.density.is_some(),
        lang,
    ) {
        *action = AnalyticsAction::SaveDensityProfileCsv;
    }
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
                *action = AnalyticsAction::RefreshDistribution {
                    target: DistributionTarget::Density,
                    debounced: false,
                };
            }
        }
        let mut bins = state.analytics.density_bins as u32;
        let resp = ui.add(Slider::new(&mut bins, 8..=120).text(lang.tr("分层", "slabs")));
        if resp.changed() {
            state.analytics.density_bins = bins as usize;
        }
        apply_distribution_slider_response(&resp, DistributionTarget::Density, action);
    });
    let Some(d) = &cache.density else {
        return;
    };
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
                    UiLang::Uk => format!("Розділення {seg:.2}"),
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
    let cur_axis = state.analytics.density_axis;
    if let Some(ActivePlotBrush::Density { axis, .. }) = state.analytics.active_brush {
        if axis != cur_axis {
            state.analytics.active_brush = None;
        }
    }
    let active_dens_brush = match state.analytics.active_brush {
        Some(ActivePlotBrush::Density { axis, min, max }) if axis == cur_axis => {
            Some((min as f64, max as f64))
        }
        _ => None,
    };
    let axis_name = match cur_axis {
        0 => "X",
        1 => "Y",
        _ => "Z",
    };
    brush_status_row(
        ui,
        lang,
        active_dens_brush.map(|(lo, hi)| format!("{axis_name} {lo:.1}–{hi:.1}")),
        &mut state.analytics.active_brush,
    );
    let bin_half_w = if d.centers.len() >= 2 {
        (d.centers[1] - d.centers[0]).abs() * 0.5
    } else {
        0.5
    };
    let resp = Plot::new("density_plot")
        .height(125.0)
        .allow_drag(false)
        .legend(Legend::default())
        .include_y(0.0)
        .show(ui, |plot_ui| {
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
            if let Some((lo, hi)) = active_dens_brush {
                draw_brush_band(plot_ui, lo, hi);
            }
        });
    if let Some((lo, hi)) =
        read_horizontal_brush(&resp, 2, &mut state.analytics.brush_drag_anchor, bin_half_w)
    {
        state.analytics.active_brush = Some(ActivePlotBrush::Density {
            axis: cur_axis,
            min: lo as f32,
            max: hi as f32,
        });
    }
}

/// Renders a translucent cyan vertical selection band over `[x_min, x_max]` on an `egui_plot`.
fn draw_brush_band(plot_ui: &mut egui_plot::PlotUi<'_>, x_min: f64, x_max: f64) {
    let bounds = plot_ui.plot_bounds();
    let y_lo = bounds.min()[1];
    let y_hi = bounds.max()[1];
    if !y_lo.is_finite() || !y_hi.is_finite() || y_hi <= y_lo {
        return;
    }
    let pts = PlotPoints::new(vec![
        [x_min, y_lo],
        [x_max, y_lo],
        [x_max, y_hi],
        [x_min, y_hi],
    ]);
    plot_ui.polygon(
        Polygon::new("", pts)
            .fill_color(Color32::from_rgba_unmultiplied(64, 224, 255, 42))
            .stroke(egui::Stroke::new(1.2, Color32::from_rgb(64, 235, 255))),
    );
}

/// Shows the active brushed range badge and a `Clear brush` action above a brushable plot.
fn brush_status_row(
    ui: &mut Ui,
    lang: UiLang,
    active_label: Option<String>,
    active_brush: &mut Option<ActivePlotBrush>,
) {
    ui.horizontal(|ui| {
        if let Some(label) = active_label {
            pill_badge(
                ui,
                &format!("{} {label}", lang.tr("刷选", "Brush")),
                Color32::from_rgb(64, 235, 255),
                Color32::from_rgba_unmultiplied(64, 224, 255, 36),
            );
            if compact_button(ui, lang.tr("清除刷选", "Clear brush")).clicked() {
                *active_brush = None;
            }
        } else {
            ui.label(
                RichText::new(lang.tr(
                    "水平拖拽或点击柱条以在 3D 视口高亮匹配粒子",
                    "Drag horizontally or click a bar to highlight particles in 3D",
                ))
                .size(10.5)
                .color(text_muted()),
            );
        }
    });
}

/// Reads primary-button horizontal drag ranges or single clicks from a `PlotResponse`.
fn read_horizontal_brush<R>(
    resp: &egui_plot::PlotResponse<R>,
    plot_id: u8,
    anchor: &mut Option<(u8, f64)>,
    click_half_width: f64,
) -> Option<(f64, f64)> {
    let r = &resp.response;
    if r.drag_started_by(egui::PointerButton::Primary) {
        if let Some(pos) = r.interact_pointer_pos() {
            let x = resp.transform.value_from_position(pos).x;
            if x.is_finite() {
                *anchor = Some((plot_id, x));
            }
        }
    }
    if r.dragged_by(egui::PointerButton::Primary) {
        if let (Some((id, start_x)), Some(pos)) = (*anchor, r.interact_pointer_pos()) {
            if id == plot_id {
                let cur_x = resp.transform.value_from_position(pos).x;
                if cur_x.is_finite() {
                    return Some((start_x.min(cur_x), start_x.max(cur_x)));
                }
            }
        }
    }
    if r.drag_stopped() && anchor.is_some_and(|(id, _)| id == plot_id) {
        *anchor = None;
    }
    if r.clicked_by(egui::PointerButton::Primary) {
        if let Some(pos) = r.interact_pointer_pos() {
            let x = resp.transform.value_from_position(pos).x;
            if x.is_finite() {
                let hw = click_half_width.max(1e-3);
                return Some((x - hw, x + hw));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heavy_analytics_threshold_and_bilingual_notices() {
        assert_eq!(HEAVY_ANALYTICS_LIMIT, 12_000);
        assert!(!heavy_analytics_paused(0));
        assert!(!heavy_analytics_paused(HEAVY_ANALYTICS_LIMIT));
        assert!(heavy_analytics_paused(HEAVY_ANALYTICS_LIMIT + 1));

        let en = heavy_analytics_notice_text(
            UiLang::En,
            "径向分布与结构因子",
            "RDF and structure-factor",
            "点击“计算径向分布”手动刷新。",
            "click \"Compute RDF\" to refresh manually.",
        );
        assert!(en.contains("12000"));
        assert!(en.contains("paused"));
        assert!(en.contains("Compute RDF"));

        let zh = heavy_analytics_notice_text(
            UiLang::Zh,
            "序参量",
            "order parameter",
            "点击“计算序参量”手动计算。",
            "click \"Compute Order\" to compute manually.",
        );
        assert!(zh.contains("12000"));
        assert!(zh.contains("暂停"));
        assert!(zh.contains("计算序参量"));
    }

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
        assert_eq!(format_pm(3.0e7, 1.0e4), "3.000 × 10^{7} ± 1.0 × 10^{4}");
        assert_eq!(format_pm(f64::NAN, 1.0), "—");
    }

    #[test]
    fn plot_buffers_rebuild_only_when_their_data_changes() {
        let preset = &hive_core::builtin_presets()[0];
        let mut state =
            StudioState::from_yaml(preset.yaml, None, None, 1, UiLang::En).expect("state");
        state.chrome.panels.inspector.open = true;
        state.chrome.right_tab = crate::app_state::RightTab::Analytics;
        let mut cache = AnalyticsCache::new();
        for i in 0..64 {
            cache.push_thermo(sample_thermo_point(i, false));
        }
        let ctx = egui::Context::default();
        let frame = |state: &mut StudioState, cache: &mut AnalyticsCache| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let _ = show_analytics_tab(ui, state, cache);
            });
            out.textures_delta.clear();
        };

        frame(&mut state, &mut cache);
        let after_first = cache.plot_buffers.rebuild_count();
        assert!(after_first > 0, "the first frame builds the thermo buffers");
        let ke = cache.plot_buffers.get(("thermo", 0));
        assert_eq!(ke.len(), 64);
        assert_eq!(ke[3].x, sample_thermo_point(3, false).time);
        assert_eq!(ke[3].y, sample_thermo_point(3, false).kinetic_energy as f64);

        frame(&mut state, &mut cache);
        assert_eq!(
            cache.plot_buffers.rebuild_count(),
            after_first,
            "an unchanged frame rebuilds nothing"
        );

        cache.push_thermo(sample_thermo_point(64, false));
        frame(&mut state, &mut cache);
        assert!(cache.plot_buffers.rebuild_count() > after_first);
        assert_eq!(cache.plot_buffers.get(("thermo", 0)).len(), 65);
    }

    fn sample_thermo_point(i: usize, spike: bool) -> ThermoPoint {
        let base = -100.0 - i as f32 * 0.5;
        let pe = if spike { 2.0e5 } else { base };
        let ke = 50.0 + (i as f32).sin() * 2.0;
        ThermoPoint {
            step: i as u64,
            time: i as f64 * 0.1,
            kinetic_energy: ke,
            potential_energy: pe,
            total_energy: ke + pe,
            temperature: 1.0 + (i as f32 * 0.3).cos() * 0.05,
            msqv: 2.0,
            pressure: 0.5 + (i as f32 * 0.2).sin() * 0.02,
            per_species_msqv: Vec::new(),
        }
    }

    fn sample_snapshot(time: f64, x_offset: f32) -> ParticleSnapshot {
        ParticleSnapshot {
            step: (time * 10.0) as u64,
            sim_time: time,
            box_size: [20.0, 20.0, 20.0],
            is_3d: false,
            boundary: hive_core::BoundaryMode::Periodic,
            positions: vec![[x_offset, 0.0, 0.0], [1.0 + x_offset * 1.5, 0.0, 0.0]],
            unwrapped_positions: vec![[x_offset, 0.0, 0.0], [1.0 + x_offset * 1.5, 0.0, 0.0]],
            velocities: vec![[1.0, 0.0, 0.0], [1.5, 0.0, 0.0]],
            forces: vec![[0.0, 0.0, 0.0]; 2],
            types: vec![0, 0],
            cluster_ids: None,
            species_names: vec!["A".into()],
            species_masses: vec![1.0],
            species_radii: vec![0.5],
            orig_ids: vec![0, 1],
            potential_energies: vec![-1.0, -1.0],
            local_counts: vec![1.0, 1.0],
        }
    }

    #[test]
    fn narrow_statistics_fit_inside_the_card_in_every_language() {
        let points: Vec<_> = (0..40).map(|i| sample_thermo_point(i, false)).collect();
        let mut summary = thermo_summary(&points, 200, false, Ensemble::Nvt, 0.2).unwrap();
        summary.pressure.drift = -1.03e-6;
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts(&ctx, Default::default());
        for lang in [UiLang::Zh, UiLang::En, UiLang::Uk] {
            let mut frame = ctx.run_ui(Default::default(), |ui| {
                ui.set_width(212.0);
                statistics_grid(ui, lang, &summary);
                assert!(
                    ui.min_rect().width() <= 213.0,
                    "{lang:?}: {:?}",
                    ui.min_rect()
                );
            });
            frame.textures_delta.clear();
        }
    }

    #[test]
    fn analytics_cache_hits_and_invalidates_thermo_derived_entries() {
        let mut cache = AnalyticsCache::new();
        for i in 0..40 {
            cache.push_thermo(sample_thermo_point(i, i < 3));
        }
        let gen0 = cache.thermo_gen;
        assert_eq!(gen0, 40);

        // Robust range: PE (bit 1) has a start-up spike; KE (bit 0) is calm.
        let r_pe = cache.robust_range(1 << 1);
        assert!(r_pe.is_some());
        assert_eq!(
            cache.cached_robust_range.map(|(k, _)| k),
            Some((gen0, 1 << 1))
        );
        // Cache hit on same key.
        assert_eq!(cache.robust_range(1 << 1), r_pe);
        // Changing series_mask misses cache and recomputes.
        assert_eq!(cache.robust_range(1 << 0), None);
        assert_eq!(
            cache.cached_robust_range.map(|(k, _)| k),
            Some((gen0, 1 << 0))
        );

        // Thermo summary: hit on identical params, miss on stats_discard or ensemble change.
        let sum_nvt = cache
            .thermo_summary(64, false, Ensemble::Nvt, 0.2)
            .expect("summary")
            .clone();
        assert_eq!(
            cache.thermo_summary(64, false, Ensemble::Nvt, 0.2),
            Some(&sum_nvt)
        );
        let sum_discard = cache
            .thermo_summary(64, false, Ensemble::Nvt, 0.5)
            .expect("summary with 0.5 discard")
            .clone();
        assert_ne!(sum_discard.temperature.n, sum_nvt.temperature.n);

        let sum_nve = cache
            .thermo_summary(64, false, Ensemble::Nve, 0.5)
            .expect("nve summary")
            .clone();
        assert_eq!(sum_nve.ensemble, Ensemble::Nve);

        // Pushing invalidates both derived thermo caches and bumps thermo_gen.
        cache.push_thermo(sample_thermo_point(40, false));
        assert_eq!(cache.thermo_gen, gen0 + 1);
        assert!(cache.cached_robust_range.is_none());
        assert!(cache.cached_thermo_summary.is_none());

        // Clearing thermo invalidates caches and yields None summary.
        let _ = cache.thermo_summary(64, false, Ensemble::Nvt, 0.2);
        cache.clear_thermo();
        assert_eq!(cache.thermo_gen, gen0 + 2);
        assert!(cache.cached_robust_range.is_none());
        assert!(cache.cached_thermo_summary.is_none());
        assert!(cache
            .thermo_summary(64, false, Ensemble::Nvt, 0.2)
            .is_none());
    }

    #[test]
    fn analytics_cache_hits_and_invalidates_msd_and_order() {
        let mut cache = AnalyticsCache::new();
        let snap0 = sample_snapshot(0.0, 0.0);
        cache.reset_msd(&snap0);
        let gen_after_reset = cache.msd_gen;
        for i in 1..=12 {
            let t = i as f64 * 0.5;
            let snap = sample_snapshot(t, (t as f32).sqrt());
            cache.sample_msd(&snap);
        }
        let gen1 = cache.msd_gen;
        assert_eq!(gen1, gen_after_reset + 12);

        let fit_20 = cache.diffusion_fit(false, 0.2).expect("fit at 0.2 skip");
        assert_eq!(cache.diffusion_fit(false, 0.2), Some(fit_20));
        let fit_50 = cache.diffusion_fit(false, 0.5).expect("fit at 0.5 skip");
        assert_ne!(fit_50.t_from, fit_20.t_from);
        let fit_3d = cache.diffusion_fit(true, 0.5).expect("3d fit");
        assert!((fit_3d.d * 3.0 - fit_50.d * 2.0).abs() < 1e-12);

        // Pushing a worker MSD sample bumps msd_gen and invalidates cached diffusion_fit.
        cache.push_msd_sample(MsdPoint {
            time: 6.5,
            msd: 6.5,
            diffusion_coeff: 0.25,
        });
        assert_eq!(cache.msd_gen, gen1 + 1);
        assert!(cache.cached_diffusion_fit.is_none());
        assert!(cache.diffusion_fit(false, 0.2).is_some());

        // Resetting MSD bumps msd_gen and invalidates cached diffusion_fit.
        cache.reset_msd(&snap0);
        assert_eq!(cache.msd_gen, gen1 + 2);
        assert!(cache.cached_diffusion_fit.is_none());
        assert!(cache.diffusion_fit(false, 0.2).is_none());

        // set_order, set_order_precomputed, and clear_all bump order_gen and clear derived caches.
        let ord_gen0 = cache.order_gen;
        let ord = hive_analytics::compute_order_metrics(&snap0, None);
        cache.set_order(ord.clone(), &snap0);
        assert_eq!(cache.order_gen, ord_gen0 + 1);
        cache.set_order_precomputed(
            ord,
            snap0.orig_ids.clone(),
            snap0.sim_time + 1.0,
            snap0.is_3d,
            true,
        );
        assert_eq!(cache.order_gen, ord_gen0 + 2);

        cache.clear_all();
        assert_eq!(cache.order_gen, ord_gen0 + 3);
        assert!(cache.cached_robust_range.is_none());
        assert!(cache.cached_thermo_summary.is_none());
        assert!(cache.cached_diffusion_fit.is_none());
    }

    #[test]
    fn dbscan_species_combo_links_accesskit_label() {
        let preset = &hive_core::builtin_presets()[0];
        let mut state =
            StudioState::from_yaml(preset.yaml, None, None, 1, UiLang::En).expect("preset");
        let cache = AnalyticsCache::default();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();

        let mut action = AnalyticsAction::None;
        let mut out = ctx.run_ui(Default::default(), |ui| {
            clusters_section(ui, &mut state, &cache, &mut action);
        });
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("accesskit update");

        let combo_labels: Vec<String> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::Role::ComboBox)
            .filter_map(|(_, n)| {
                n.labelled_by().iter().find_map(|id| {
                    update
                        .nodes
                        .iter()
                        .find(|(nid, _)| nid == id)
                        .and_then(|(_, l)| l.value().or_else(|| l.label()))
                        .map(ToOwned::to_owned)
                })
            })
            .collect();
        assert_eq!(combo_labels, vec!["Species".to_string()]);
    }
}
