use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use hive_analytics::{
    compute_order_metrics, compute_rdf, compute_thermo, compute_velocity_histogram,
    dbscan_clusters, density_profile, number_density, rdf_shells, structure_factor, ClusterOptions,
    ClusterResult, DensityProfile, OrderMetrics, RdfResult, RdfShells, StructureFactor,
    VelocityHistogram,
};
use hive_core::{IntegratorMode, ParticleSnapshot, SimulationConfig, ThermostatMode};
use hive_gpu::GpuStatsOut;

use crate::app_state::{RightTab, StudioState};
use crate::cli::ColorModeChoice;
use crate::studio::sim_backend::SimulationBackend;
use crate::ui::analytics_tab::{AnalyticsAction, AnalyticsCache};
use crate::ui::dock::Telemetry;

/// The NVE energy-drift readout measures from the first sample at or after this step.
const ENERGY_REFERENCE_STEP: u64 = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeriodicReadbackPlan {
    pub snapshot: bool,
    pub stats: bool,
}

/// What the periodic readback needs this frame: stats only when analytics sample them.
pub fn periodic_readback_plan(
    paused: bool,
    frame_count: u64,
    has_selection: bool,
    elapsed_since_inspect: Duration,
    elapsed_since_analytics: Duration,
    particle_count: usize,
) -> PeriodicReadbackPlan {
    let analytics_interval = if particle_count > 20_000 {
        Duration::from_millis(450)
    } else {
        Duration::from_millis(160)
    };
    let need_inspect_live =
        has_selection && !paused && elapsed_since_inspect >= Duration::from_millis(50);
    let need_periodic_analytics =
        (!paused || frame_count == 2) && elapsed_since_analytics >= analytics_interval;
    PeriodicReadbackPlan {
        snapshot: need_inspect_live || need_periodic_analytics,
        stats: need_periodic_analytics,
    }
}

/// Particle count cap for automatic / distribution-refresh heavy analytics (RDF, order).
pub const HEAVY_ANALYTICS_PARTICLE_CAP: usize = 12_000;

struct AnalyticsJob {
    sim_generation: u64,
    snapshot: Arc<ParticleSnapshot>,
    config: SimulationConfig,
    compute_distributions: bool,
    compute_rdf: bool,
    velocity_bins: usize,
    rdf_r_max: f32,
    rdf_bins: usize,
    density_axis: usize,
    density_bins: usize,
    compute_order: bool,
    compute_clusters: bool,
    cluster_options: ClusterOptions,
}

struct OrderJobOutput {
    order: OrderMetrics,
    primary_by_orig_id: Vec<f32>,
    orig_ids: Vec<u32>,
    sim_time: f64,
    is_3d: bool,
}

struct AnalyticsJobResult {
    sim_generation: u64,
    velocity_hist: Option<VelocityHistogram>,
    rdf: Option<(RdfResult, Option<RdfShells>, Option<StructureFactor>)>,
    density: Option<DensityProfile>,
    order: Option<OrderJobOutput>,
    clusters: Option<ClusterResult>,
}

struct AnalyticsWorker {
    job_tx: mpsc::Sender<AnalyticsJob>,
    result_rx: mpsc::Receiver<AnalyticsJobResult>,
    generation: Arc<AtomicU64>,
}

impl AnalyticsWorker {
    fn spawn(egui_ctx: Option<egui::Context>) -> Self {
        let (job_tx, job_rx) = mpsc::channel::<AnalyticsJob>();
        let (result_tx, result_rx) = mpsc::channel::<AnalyticsJobResult>();
        let generation = Arc::new(AtomicU64::new(0));
        let worker_gen = Arc::clone(&generation);

        let _ = thread::Builder::new()
            .name("hive-analytics-worker".into())
            .spawn(move || Self::worker_loop(job_rx, result_tx, worker_gen, egui_ctx));

        Self {
            job_tx,
            result_rx,
            generation,
        }
    }

    fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    fn bump_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn submit(&self, job: AnalyticsJob) {
        let _ = self.job_tx.send(job);
    }

    fn try_recv(&self) -> std::result::Result<AnalyticsJobResult, mpsc::TryRecvError> {
        self.result_rx.try_recv()
    }

    fn worker_loop(
        job_rx: mpsc::Receiver<AnalyticsJob>,
        result_tx: mpsc::Sender<AnalyticsJobResult>,
        generation: Arc<AtomicU64>,
        egui_ctx: Option<egui::Context>,
    ) {
        while let Ok(first_job) = job_rx.recv() {
            let cur_gen = generation.load(Ordering::Acquire);
            let mut active: Option<AnalyticsJob> =
                (first_job.sim_generation == cur_gen).then_some(first_job);

            // Coalesce queued jobs so rapid polling/slider updates do not build a backlog,
            // while preserving any requested work flags for the current simulation generation.
            while let Ok(next_job) = job_rx.try_recv() {
                let latest_gen = generation.load(Ordering::Acquire);
                if next_job.sim_generation != latest_gen {
                    continue;
                }
                active = match active {
                    Some(prev) if prev.sim_generation == latest_gen => {
                        let mut merged = next_job;
                        merged.compute_distributions |= prev.compute_distributions;
                        merged.compute_rdf |= prev.compute_rdf;
                        merged.compute_order |= prev.compute_order;
                        merged.compute_clusters |= prev.compute_clusters;
                        Some(merged)
                    }
                    _ => Some(next_job),
                };
            }

            let Some(job) = active else {
                continue;
            };
            let is_stale = || generation.load(Ordering::Acquire) != job.sim_generation;
            if is_stale() {
                continue;
            }

            let mut out = AnalyticsJobResult {
                sim_generation: job.sim_generation,
                velocity_hist: None,
                rdf: None,
                density: None,
                order: None,
                clusters: None,
            };

            if job.compute_distributions {
                out.velocity_hist =
                    Some(compute_velocity_histogram(&job.snapshot, job.velocity_bins));
                if is_stale() {
                    continue;
                }
                if job.compute_rdf {
                    let rdf = compute_rdf(&job.snapshot, &job.config, job.rdf_r_max, job.rdf_bins);
                    let rho = number_density(&job.snapshot);
                    let shells = rdf_shells(&rdf.r_bins, &rdf.total_gr, rho, job.snapshot.is_3d);
                    let structure =
                        structure_factor(&rdf.r_bins, &rdf.total_gr, rho, job.snapshot.is_3d, 140);
                    out.rdf = Some((rdf, shells, structure));
                    if is_stale() {
                        continue;
                    }
                }
                out.density = density_profile(&job.snapshot, job.density_axis, job.density_bins);
                if is_stale() {
                    continue;
                }
            }

            if job.compute_order {
                let order = compute_order_metrics(&job.snapshot, None);
                let primary_by_orig_id = order.primary_by_orig_id(&job.snapshot);
                out.order = Some(OrderJobOutput {
                    order,
                    primary_by_orig_id,
                    orig_ids: job.snapshot.orig_ids.clone(),
                    sim_time: job.snapshot.sim_time,
                    is_3d: job.snapshot.is_3d,
                });
                if is_stale() {
                    continue;
                }
            }

            if job.compute_clusters {
                out.clusters = Some(dbscan_clusters(&job.snapshot, &job.cluster_options));
                if is_stale() {
                    continue;
                }
            }

            if result_tx.send(out).is_err() {
                break;
            }
            if let Some(ctx) = &egui_ctx {
                ctx.request_repaint();
            }
        }
    }
}

/// Owns cached simulation snapshots, thermo/MSD/RDF/order/DBSCAN analytics, worker, and timers.
pub struct AnalyticsController {
    pub cache: AnalyticsCache,
    worker: AnalyticsWorker,
    pub cached_snapshot: Option<Arc<ParticleSnapshot>>,
    pub last_stats: GpuStatsOut,
    last_analytics_poll: Instant,
    last_inspect_poll: Instant,
}

impl AnalyticsController {
    pub fn new(
        state: &StudioState,
        snap: ParticleSnapshot,
        stats: GpuStatsOut,
        egui_ctx: Option<egui::Context>,
    ) -> Self {
        let mut cache = AnalyticsCache::new();
        cache.thermo_history.push(compute_thermo(
            &snap,
            &state.sim.effective_config,
            stats.sum_virial,
        ));
        cache.msd_tracker.reset(&snap);
        cache.velocity_hist = Some(compute_velocity_histogram(
            &snap,
            state.analytics.velocity_bins,
        ));
        cache.n_particles = snap.len();
        cache.set_density(
            &snap,
            state.analytics.density_axis,
            state.analytics.density_bins,
        );
        if state.sim.effective_config.simulation.count <= 8000 {
            let rdf = compute_rdf(
                &snap,
                &state.sim.effective_config,
                state.analytics.rdf_r_max,
                state.analytics.rdf_bins,
            );
            cache.set_rdf(rdf, &snap);
            if state.analytics.auto_order {
                let ord = compute_order_metrics(&snap, None);
                cache.set_order(ord, &snap);
            }
        }
        Self {
            cache,
            worker: AnalyticsWorker::spawn(egui_ctx),
            cached_snapshot: Some(Arc::new(snap)),
            last_stats: stats,
            last_analytics_poll: Instant::now(),
            last_inspect_poll: Instant::now(),
        }
    }

    /// Fresh analytics for a just-(re)initialised simulation: thermo, MSD origin and velocity
    /// histogram. (The drift readout takes its reference once the start-up has relaxed.)
    pub fn restart_analytics(
        &mut self,
        state: &StudioState,
        snap: &ParticleSnapshot,
        stats: GpuStatsOut,
    ) {
        self.worker.bump_generation();
        self.cache.clear_all();
        self.cache.thermo_history.push(compute_thermo(
            snap,
            &state.sim.effective_config,
            stats.sum_virial,
        ));
        self.cache.msd_tracker.reset(snap);
        self.cache.velocity_hist = Some(compute_velocity_histogram(
            snap,
            state.analytics.velocity_bins.max(8),
        ));
        self.cache.n_particles = snap.len();
        self.cache.set_density(
            snap,
            state.analytics.density_axis,
            state.analytics.density_bins,
        );
        self.last_stats = stats;
    }

    pub fn sample_time_series(
        &mut self,
        state: &StudioState,
        snap: &ParticleSnapshot,
        stats: GpuStatsOut,
    ) {
        self.last_stats = stats;
        let point = compute_thermo(
            snap,
            &state.sim.effective_config,
            self.last_stats.sum_virial,
        );
        // Random starts overlap and relax violently (forces are clipped, so energy is not
        // conserved then): the NVE drift is measured from the first sample after that.
        if self.cache.energy_reference.is_none() && snap.step >= ENERGY_REFERENCE_STEP {
            self.cache.energy_reference = Some(point.total_energy as f64);
        }
        self.cache.thermo_history.push(point);
        self.cache.msd_tracker.sample(snap);
        self.cache.last_sample_step = snap.step;
        self.cache.n_particles = snap.len();
    }

    fn build_cluster_options(state: &StudioState) -> ClusterOptions {
        let filter = state.analytics.dbscan_species.map(|idx| vec![idx as u32]);
        ClusterOptions {
            species_filter: filter,
            radius: state.analytics.dbscan_radius,
            min_points: state.analytics.dbscan_min_points,
        }
    }

    fn analytics_bins_vel(state: &StudioState) -> usize {
        state.analytics.velocity_bins.max(8)
    }

    pub fn enqueue_distribution_refresh(&self, state: &StudioState, snap: Arc<ParticleSnapshot>) {
        let compute_rdf = snap.len() <= HEAVY_ANALYTICS_PARTICLE_CAP;
        self.worker.submit(AnalyticsJob {
            sim_generation: self.worker.current_generation(),
            snapshot: snap,
            config: state.sim.effective_config.clone(),
            compute_distributions: true,
            compute_rdf,
            velocity_bins: Self::analytics_bins_vel(state),
            rdf_r_max: state.analytics.rdf_r_max,
            rdf_bins: state.analytics.rdf_bins,
            density_axis: state.analytics.density_axis,
            density_bins: state.analytics.density_bins,
            compute_order: false,
            compute_clusters: false,
            cluster_options: Self::build_cluster_options(state),
        });
    }

    pub fn enqueue_periodic_analytics(&self, state: &StudioState, snap: Arc<ParticleSnapshot>) {
        let analytics_visible =
            state.chrome.panels.inspector.open && state.chrome.right_tab == RightTab::Analytics;
        let compute_distributions = analytics_visible;
        let compute_rdf = analytics_visible && snap.len() <= HEAVY_ANALYTICS_PARTICLE_CAP;
        let need_order = (state.analytics.auto_order && analytics_visible)
            || state.visuals.color_mode == ColorModeChoice::Order
            || state.tool.selected_orig_id.is_some();
        let compute_order = need_order && snap.len() <= HEAVY_ANALYTICS_PARTICLE_CAP;
        let compute_clusters = state.analytics.dbscan_auto && analytics_visible;

        if !(compute_distributions || compute_order || compute_clusters) {
            return;
        }
        self.worker.submit(AnalyticsJob {
            sim_generation: self.worker.current_generation(),
            snapshot: snap,
            config: state.sim.effective_config.clone(),
            compute_distributions,
            compute_rdf,
            velocity_bins: Self::analytics_bins_vel(state),
            rdf_r_max: state.analytics.rdf_r_max,
            rdf_bins: state.analytics.rdf_bins,
            density_axis: state.analytics.density_axis,
            density_bins: state.analytics.density_bins,
            compute_order,
            compute_clusters,
            cluster_options: Self::build_cluster_options(state),
        });
    }

    pub fn enqueue_order_job(&self, state: &StudioState, snap: Arc<ParticleSnapshot>) {
        self.worker.submit(AnalyticsJob {
            sim_generation: self.worker.current_generation(),
            snapshot: snap,
            config: state.sim.effective_config.clone(),
            compute_distributions: false,
            compute_rdf: false,
            velocity_bins: Self::analytics_bins_vel(state),
            rdf_r_max: state.analytics.rdf_r_max,
            rdf_bins: state.analytics.rdf_bins,
            density_axis: state.analytics.density_axis,
            density_bins: state.analytics.density_bins,
            compute_order: true,
            compute_clusters: false,
            cluster_options: Self::build_cluster_options(state),
        });
    }

    pub fn enqueue_cluster_job(&self, state: &StudioState, snap: Arc<ParticleSnapshot>) {
        self.worker.submit(AnalyticsJob {
            sim_generation: self.worker.current_generation(),
            snapshot: snap,
            config: state.sim.effective_config.clone(),
            compute_distributions: false,
            compute_rdf: false,
            velocity_bins: Self::analytics_bins_vel(state),
            rdf_r_max: state.analytics.rdf_r_max,
            rdf_bins: state.analytics.rdf_bins,
            density_axis: state.analytics.density_axis,
            density_bins: state.analytics.density_bins,
            compute_order: false,
            compute_clusters: true,
            cluster_options: Self::build_cluster_options(state),
        });
    }

    pub fn poll_analytics_worker(
        &mut self,
        ctx: &egui::Context,
        state: &mut StudioState,
        sim: &dyn SimulationBackend,
    ) {
        let cur_gen = self.worker.current_generation();
        let mut updated = false;
        while let Ok(res) = self.worker.try_recv() {
            if res.sim_generation != cur_gen {
                continue;
            }
            if let Some(vh) = res.velocity_hist {
                self.cache.velocity_hist = Some(vh);
                updated = true;
            }
            if let Some((rdf, shells, structure)) = res.rdf {
                self.cache.rdf = Some(rdf);
                self.cache.shells = shells;
                self.cache.structure = structure;
                updated = true;
            }
            if let Some(density) = res.density {
                self.cache.density = Some(density);
                updated = true;
            }
            if let Some(ord) = res.order {
                if let Err(err) = sim.upload_order_params(&ord.primary_by_orig_id) {
                    sim.report_lock_error(state, &err);
                }
                self.cache
                    .set_order_values(ord.order, ord.orig_ids, ord.sim_time, ord.is_3d);
                updated = true;
            }
            if let Some(clusters) = res.clusters {
                if let Err(err) = sim.upload_clusters(&clusters.assignments_by_orig_id) {
                    sim.report_lock_error(state, &err);
                }
                self.cache.clusters = Some(clusters);
                updated = true;
            }
        }
        if updated {
            ctx.request_repaint();
        }
    }

    pub fn run_dbscan_on_snapshot(
        &mut self,
        state: &mut StudioState,
        sim: &dyn SimulationBackend,
        snap: &ParticleSnapshot,
    ) {
        let res = dbscan_clusters(snap, &Self::build_cluster_options(state));
        if let Err(err) = sim.upload_clusters(&res.assignments_by_orig_id) {
            sim.report_lock_error(state, &err);
        }
        self.cache.clusters = Some(res);
    }

    /// Order and cluster colouring need their data computed before the first frame shows them.
    pub fn on_color_mode_changed(&mut self, state: &mut StudioState, sim: &dyn SimulationBackend) {
        let Some(snap) = self.cached_snapshot.clone() else {
            return;
        };
        match state.visuals.color_mode {
            ColorModeChoice::Order => {
                let ord = compute_order_metrics(&snap, None);
                if let Err(err) = sim.upload_order_params(&ord.primary_by_orig_id(&snap)) {
                    sim.report_lock_error(state, &err);
                }
                self.cache.set_order(ord, &snap);
            }
            ColorModeChoice::Cluster => self.run_dbscan_on_snapshot(state, sim, &snap),
            _ => {}
        }
    }

    /// Handles an analytics UI action. Returns `true` if the user requested saving clusters CSV.
    pub fn handle_analytics_action(
        &mut self,
        state: &mut StudioState,
        sim: &dyn SimulationBackend,
        action: AnalyticsAction,
    ) -> bool {
        match action {
            AnalyticsAction::None => {}
            AnalyticsAction::ClearThermo => {
                self.cache.thermo_history.clear();
                self.cache.energy_reference = None;
            }
            AnalyticsAction::RefreshDistributions => {
                let snap_opt =
                    self.cached_snapshot
                        .clone()
                        .or_else(|| match sim.readback_snapshot() {
                            Ok(s) => {
                                let snap = Arc::new(s);
                                self.cached_snapshot = Some(Arc::clone(&snap));
                                Some(snap)
                            }
                            Err(err) => {
                                sim.report_lock_error(state, &err);
                                None
                            }
                        });
                if let Some(snap) = snap_opt {
                    self.enqueue_distribution_refresh(state, snap);
                }
            }
            AnalyticsAction::ResetMsd => match sim.readback_snapshot() {
                Ok(snap) => {
                    self.cache.msd_tracker.reset(&snap);
                    self.cached_snapshot = Some(Arc::new(snap));
                }
                Err(err) => sim.report_lock_error(state, &err),
            },
            AnalyticsAction::ComputeOrder => match sim.readback_snapshot() {
                Ok(snap) => {
                    let snap = Arc::new(snap);
                    self.enqueue_order_job(state, Arc::clone(&snap));
                    self.cached_snapshot = Some(snap);
                }
                Err(err) => sim.report_lock_error(state, &err),
            },
            AnalyticsAction::ComputeClusters => match sim.readback_snapshot() {
                Ok(snap) => {
                    let snap = Arc::new(snap);
                    self.enqueue_cluster_job(state, Arc::clone(&snap));
                    self.cached_snapshot = Some(snap);
                }
                Err(err) => sim.report_lock_error(state, &err),
            },
            AnalyticsAction::SaveClustersCsv => return true,
        }
        false
    }

    /// Throttled snapshot readback for the inspector, follow-cam, and analytics.
    pub fn poll_if_needed(
        &mut self,
        ctx: &egui::Context,
        state: &mut StudioState,
        sim: &dyn SimulationBackend,
        cur_count: usize,
    ) {
        let readback_plan = periodic_readback_plan(
            state.sim.paused,
            state.timing.frame_count,
            state.tool.selected_orig_id.is_some(),
            self.last_inspect_poll.elapsed(),
            self.last_analytics_poll.elapsed(),
            cur_count,
        );
        if readback_plan.snapshot {
            match sim.readback_snapshot_with_stats(readback_plan.stats) {
                Ok((snap, stats)) => {
                    let snap = Arc::new(snap);
                    if let Some(stats) = stats {
                        self.sample_time_series(state, &snap, stats);
                        self.enqueue_periodic_analytics(state, Arc::clone(&snap));
                        self.last_analytics_poll = Instant::now();
                    }
                    self.last_inspect_poll = Instant::now();
                    self.cached_snapshot = Some(snap);
                }
                Err(err) => sim.report_lock_error(state, &err),
            }
        }
        self.poll_analytics_worker(ctx, state, sim);
    }

    pub fn telemetry(&self, state: &StudioState, step: u64, time: f64, count: usize) -> Telemetry {
        let nve = state.sim.effective_config.simulation.integrator
            == IntegratorMode::VelocityVerlet
            && state.sim.effective_config.simulation.thermostat == ThermostatMode::None
            && !state.sim.annealing_enabled;
        Telemetry {
            step,
            time,
            count,
            temperature: self.cache.thermo_history.latest().map(|p| p.temperature),
            energy_drift: if nve { self.cache.energy_drift() } else { None },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::sim_backend::mock::MockSimBackend;
    use crate::ui::i18n::UiLang;
    use hive_core::{builtin_presets, BoundaryMode};

    #[test]
    fn ordinary_unpaused_frame_skips_stats_and_snapshot_readback() {
        let plan = periodic_readback_plan(
            false,
            10,
            false,
            Duration::from_millis(16),
            Duration::from_millis(16),
            20_000,
        );
        assert_eq!(
            plan,
            PeriodicReadbackPlan {
                snapshot: false,
                stats: false
            }
        );
    }

    #[test]
    fn inspect_only_poll_skips_stats_readback() {
        let plan = periodic_readback_plan(
            false,
            10,
            true,
            Duration::from_millis(60),
            Duration::from_millis(60),
            20_000,
        );
        assert_eq!(
            plan,
            PeriodicReadbackPlan {
                snapshot: true,
                stats: false
            }
        );
    }

    #[test]
    fn periodic_analytics_poll_reads_stats_at_particle_count_thresholds() {
        let below_limit = periodic_readback_plan(
            false,
            10,
            false,
            Duration::from_millis(10),
            Duration::from_millis(160),
            20_000,
        );
        assert_eq!(
            below_limit,
            PeriodicReadbackPlan {
                snapshot: true,
                stats: true
            }
        );
        let large_too_soon = periodic_readback_plan(
            false,
            10,
            false,
            Duration::from_millis(10),
            Duration::from_millis(200),
            20_001,
        );
        assert_eq!(
            large_too_soon,
            PeriodicReadbackPlan {
                snapshot: false,
                stats: false
            }
        );
        let large_due = periodic_readback_plan(
            false,
            10,
            false,
            Duration::from_millis(10),
            Duration::from_millis(450),
            20_001,
        );
        assert_eq!(
            large_due,
            PeriodicReadbackPlan {
                snapshot: true,
                stats: true
            }
        );
    }

    #[test]
    fn paused_frame_only_reads_stats_on_initial_warmup_frame() {
        let paused_normal = periodic_readback_plan(
            true,
            10,
            true,
            Duration::from_millis(500),
            Duration::from_millis(500),
            5_000,
        );
        assert_eq!(
            paused_normal,
            PeriodicReadbackPlan {
                snapshot: false,
                stats: false
            }
        );
        let paused_warmup = periodic_readback_plan(
            true,
            2,
            false,
            Duration::from_millis(0),
            Duration::from_millis(160),
            5_000,
        );
        assert_eq!(
            paused_warmup,
            PeriodicReadbackPlan {
                snapshot: true,
                stats: true
            }
        );
    }

    #[test]
    fn sample_and_worker_updates_history_uploads_order_and_dbscan() {
        let preset = &builtin_presets()[0];
        let mut state =
            StudioState::from_yaml(preset.yaml, None, None, 1, UiLang::En).expect("state");
        state.chrome.panels.inspector.open = true;
        state.chrome.right_tab = RightTab::Analytics;
        state.analytics.auto_order = true;
        state.analytics.dbscan_auto = true;

        let init_snap = MockSimBackend::snapshot_for_config(&state.sim.effective_config, 16, 0);
        let backend = MockSimBackend::new(init_snap.clone());
        let mut ctrl = AnalyticsController::new(&state, init_snap, GpuStatsOut::default(), None);

        let step_snap = Arc::new(MockSimBackend::snapshot_for_config(
            &state.sim.effective_config,
            16,
            250,
        ));
        ctrl.sample_time_series(&state, &step_snap, GpuStatsOut::default());
        ctrl.enqueue_periodic_analytics(&state, Arc::clone(&step_snap));

        let ctx = egui::Context::default();
        let deadline = Instant::now() + Duration::from_secs(5);
        while ctrl.cache.clusters.is_none() && Instant::now() < deadline {
            ctrl.poll_analytics_worker(&ctx, &mut state, &backend);
            thread::sleep(Duration::from_millis(5));
        }

        assert_eq!(ctrl.cache.last_sample_step, 250);
        assert!(ctrl.cache.energy_reference.is_some());
        assert!(ctrl.cache.thermo_history.len() >= 2);
        assert!(ctrl.cache.order.is_some());
        assert!(ctrl.cache.clusters.is_some());

        let (_, _, order_uploads, cluster_uploads, _) = backend.log_snapshot();
        assert_eq!(order_uploads, 1);
        assert_eq!(cluster_uploads, 1);
    }

    #[test]
    fn analytics_worker_computes_distributions_and_drops_stale_generations() {
        let snap = Arc::new(ParticleSnapshot {
            step: 5,
            sim_time: 0.25,
            is_3d: false,
            boundary: BoundaryMode::Periodic,
            box_size: [20.0, 20.0, 0.0],
            positions: vec![[2.0, 2.0, 0.0], [3.0, 2.0, 0.0], [10.0, 10.0, 0.0]],
            unwrapped_positions: vec![[2.0, 2.0, 0.0], [3.0, 2.0, 0.0], [10.0, 10.0, 0.0]],
            velocities: vec![[1.0, 0.0, 0.0], [0.0, 2.0, 0.0], [-1.0, 1.0, 0.0]],
            forces: vec![[0.0; 3]; 3],
            potential_energies: vec![0.0; 3],
            local_counts: vec![1.0; 3],
            types: vec![0, 0, 0],
            orig_ids: vec![0, 1, 2],
            cluster_ids: None,
            species_names: vec!["A".into()],
            species_masses: vec![1.0],
            species_radii: vec![0.5],
        });
        let cfg = SimulationConfig::default();

        let worker = AnalyticsWorker::spawn(None);
        let stale_gen = worker.current_generation();
        let active_gen = worker.bump_generation();

        // Submit a stale job first, followed by a current-generation job.
        worker.submit(AnalyticsJob {
            sim_generation: stale_gen,
            snapshot: Arc::clone(&snap),
            config: cfg.clone(),
            compute_distributions: true,
            compute_rdf: true,
            velocity_bins: 16,
            rdf_r_max: 8.0,
            rdf_bins: 24,
            density_axis: 0,
            density_bins: 10,
            compute_order: false,
            compute_clusters: false,
            cluster_options: ClusterOptions {
                species_filter: None,
                radius: 2.0,
                min_points: 2,
            },
        });
        worker.submit(AnalyticsJob {
            sim_generation: active_gen,
            snapshot: Arc::clone(&snap),
            config: cfg,
            compute_distributions: true,
            compute_rdf: true,
            velocity_bins: 16,
            rdf_r_max: 8.0,
            rdf_bins: 24,
            density_axis: 0,
            density_bins: 10,
            compute_order: true,
            compute_clusters: true,
            cluster_options: ClusterOptions {
                species_filter: None,
                radius: 2.0,
                min_points: 2,
            },
        });

        let res = worker
            .result_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("worker must return active-generation result");
        assert_eq!(res.sim_generation, active_gen);
        assert!(res.velocity_hist.is_some());
        assert!(res.rdf.is_some());
        assert!(res.density.is_some());
        assert!(res.order.is_some());
        assert!(res.clusters.is_some());
        // No stale result should have been produced.
        assert!(worker.try_recv().is_err());
    }
}
