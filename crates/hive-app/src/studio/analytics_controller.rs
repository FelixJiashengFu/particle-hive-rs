use std::time::{Duration, Instant};

use hive_analytics::{
    compute_order_metrics, compute_rdf, compute_thermo, compute_velocity_histogram,
    dbscan_clusters, ClusterOptions,
};
use hive_core::{IntegratorMode, ParticleSnapshot, ThermostatMode};
use hive_gpu::GpuStatsOut;

use crate::app_state::{RightTab, StudioState};
use crate::cli::ColorModeChoice;
use crate::studio::sim_backend::SimulationBackend;
use crate::ui::analytics_tab::{AnalyticsAction, AnalyticsCache};
use crate::ui::dock::Telemetry;

/// The NVE energy-drift readout measures from the first sample at or after this step.
const ENERGY_REFERENCE_STEP: u64 = 200;

/// Owns cached simulation snapshots, thermo/MSD/RDF/order/DBSCAN analytics, and polling timers.
pub struct AnalyticsController {
    pub cache: AnalyticsCache,
    pub cached_snapshot: Option<ParticleSnapshot>,
    pub last_stats: GpuStatsOut,
    last_analytics_poll: Instant,
    last_inspect_poll: Instant,
}

impl AnalyticsController {
    pub fn new(state: &StudioState, snap: ParticleSnapshot, stats: GpuStatsOut) -> Self {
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
            cached_snapshot: Some(snap),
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

    pub fn refresh_analytics_from_snapshot(
        &mut self,
        state: &mut StudioState,
        sim: &dyn SimulationBackend,
        snap: &ParticleSnapshot,
        force_heavy: bool,
    ) {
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

        let analytics_visible =
            state.chrome.panels.inspector.open && state.chrome.right_tab == RightTab::Analytics;
        if analytics_visible || force_heavy {
            self.cache.velocity_hist = Some(compute_velocity_histogram(
                snap,
                state.analytics.velocity_bins.max(8),
            ));
            if snap.len() <= 12_000 || force_heavy {
                let rdf = compute_rdf(
                    snap,
                    &state.sim.effective_config,
                    state.analytics.rdf_r_max,
                    state.analytics.rdf_bins,
                );
                self.cache.set_rdf(rdf, snap);
            }
            self.cache.set_density(
                snap,
                state.analytics.density_axis,
                state.analytics.density_bins,
            );
        }

        let need_order = (state.analytics.auto_order && analytics_visible)
            || state.visuals.color_mode == ColorModeChoice::Order
            || state.tool.selected_orig_id.is_some();
        if need_order && (snap.len() <= 12_000 || force_heavy) {
            let ord = compute_order_metrics(snap, None);
            if let Err(err) = sim.upload_order_params(&ord.primary_by_orig_id(snap)) {
                sim.report_lock_error(state, &err);
            }
            self.cache.set_order(ord, snap);
        }

        if state.analytics.dbscan_auto && (analytics_visible || force_heavy) {
            self.run_dbscan_on_snapshot(state, sim, snap);
        }
    }

    pub fn run_dbscan_on_snapshot(
        &mut self,
        state: &mut StudioState,
        sim: &dyn SimulationBackend,
        snap: &ParticleSnapshot,
    ) {
        let filter = state.analytics.dbscan_species.map(|idx| vec![idx as u32]);
        let res = dbscan_clusters(
            snap,
            &ClusterOptions {
                species_filter: filter,
                radius: state.analytics.dbscan_radius,
                min_points: state.analytics.dbscan_min_points,
            },
        );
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
            AnalyticsAction::RefreshDistributions => match sim.readback_snapshot() {
                Ok(snap) => {
                    self.refresh_analytics_from_snapshot(state, sim, &snap, true);
                    self.cached_snapshot = Some(snap);
                }
                Err(err) => sim.report_lock_error(state, &err),
            },
            AnalyticsAction::ResetMsd => match sim.readback_snapshot() {
                Ok(snap) => {
                    self.cache.msd_tracker.reset(&snap);
                    self.cached_snapshot = Some(snap);
                }
                Err(err) => sim.report_lock_error(state, &err),
            },
            AnalyticsAction::ComputeOrder => match sim.readback_snapshot() {
                Ok(snap) => {
                    let ord = compute_order_metrics(&snap, None);
                    if let Err(err) = sim.upload_order_params(&ord.primary_by_orig_id(&snap)) {
                        sim.report_lock_error(state, &err);
                    }
                    self.cache.set_order(ord, &snap);
                    self.cached_snapshot = Some(snap);
                }
                Err(err) => sim.report_lock_error(state, &err),
            },
            AnalyticsAction::ComputeClusters => match sim.readback_snapshot() {
                Ok(snap) => {
                    self.run_dbscan_on_snapshot(state, sim, &snap);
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
        state: &mut StudioState,
        sim: &dyn SimulationBackend,
        cur_count: usize,
    ) {
        let analytics_interval = if cur_count > 20_000 {
            Duration::from_millis(450)
        } else {
            Duration::from_millis(160)
        };
        let need_inspect_live = state.tool.selected_orig_id.is_some()
            && !state.sim.paused
            && self.last_inspect_poll.elapsed() >= Duration::from_millis(50);
        let need_periodic_analytics = (!state.sim.paused || state.timing.frame_count == 2)
            && self.last_analytics_poll.elapsed() >= analytics_interval;
        if need_inspect_live || need_periodic_analytics {
            match sim.readback_snapshot() {
                Ok(snap) => {
                    if need_periodic_analytics {
                        self.refresh_analytics_from_snapshot(state, sim, &snap, false);
                        self.last_analytics_poll = Instant::now();
                    }
                    self.last_inspect_poll = Instant::now();
                    self.cached_snapshot = Some(snap);
                }
                Err(err) => sim.report_lock_error(state, &err),
            }
        }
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
    use hive_core::builtin_presets;

    #[test]
    fn refresh_analytics_updates_history_uploads_order_and_dbscan() {
        let preset = &builtin_presets()[0];
        let mut state =
            StudioState::from_yaml(preset.yaml, None, None, 1, UiLang::En).expect("state");
        state.chrome.panels.inspector.open = true;
        state.chrome.right_tab = RightTab::Analytics;
        state.analytics.auto_order = true;
        state.analytics.dbscan_auto = true;

        let init_snap = MockSimBackend::snapshot_for_config(&state.sim.effective_config, 16, 0);
        let backend = MockSimBackend::new(init_snap.clone());
        let mut ctrl = AnalyticsController::new(&state, init_snap, GpuStatsOut::default());

        let step_snap = MockSimBackend::snapshot_for_config(&state.sim.effective_config, 16, 250);
        ctrl.refresh_analytics_from_snapshot(&mut state, &backend, &step_snap, true);

        assert_eq!(ctrl.cache.last_sample_step, 250);
        assert!(ctrl.cache.energy_reference.is_some());
        assert!(ctrl.cache.thermo_history.len() >= 2);
        assert!(ctrl.cache.order.is_some());
        assert!(ctrl.cache.clusters.is_some());

        let (_, _, order_uploads, cluster_uploads, _) = backend.log_snapshot();
        assert_eq!(order_uploads, 1);
        assert_eq!(cluster_uploads, 1);
    }
}
