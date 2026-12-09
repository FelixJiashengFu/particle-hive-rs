use std::path::Path;

use anyhow::Result;
use hive_analytics::{
    write_clusters_csv, write_extended_xyz, write_thermo_csv, AnalyticsExportBundle,
    AnalyticsExportConfig, AnalyticsExportInput, AnalyticsExportPipeline, AnalyticsParams,
    CachedObservables, ClusterResult, RunProvenance, ThermoHistory, DEFAULT_MAX_HEAVY_PARTICLES,
};
use hive_core::{ParticleSnapshot, SimulationConfig};

use crate::app_state::{AnalyticsUiState, StudioState};
use crate::ui::analytics_tab::AnalyticsCache;

/// Application version string recorded in `RunProvenance`.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Share of the history treated as equilibration in exported statistics.
pub const EXPORT_DISCARD: f64 = 0.2;
/// Share of the MSD time span skipped before fitting the diffusive slope.
pub const EXPORT_MSD_FIT_SKIP: f64 = 0.3;

/// Builds an [`AnalyticsExportConfig`] matching the current GUI Analytics tab controls.
pub fn export_config_from_ui(ui: &AnalyticsUiState, include_curves: bool) -> AnalyticsExportConfig {
    let round4 = |v: f32| ((v as f64) * 10_000.0).round() / 10_000.0;
    AnalyticsExportConfig {
        params: AnalyticsParams {
            stats_discard: round4(ui.stats_discard),
            msd_fit_skip: round4(ui.msd_fit_skip),
            rdf_r_max: ui.rdf_r_max,
            rdf_bins: ui.rdf_bins,
            sq_q_points: 140,
            density_axis: ui.density_axis,
            density_bins: ui.density_bins,
            velocity_bins: ui.velocity_bins.max(8),
            dbscan_radius: ui.dbscan_radius,
            dbscan_min_points: ui.dbscan_min_points,
            dbscan_species_filter: ui.dbscan_species.map(|idx| vec![idx as u32]),
            max_heavy_particles: DEFAULT_MAX_HEAVY_PARTICLES,
        }
        .sanitized(),
        include_curves,
        csv_comment_headers: false,
    }
}

/// Builds [`RunProvenance`] from the current interactive [`StudioState`].
pub fn provenance_from_studio(
    state: &StudioState,
    export_config: &AnalyticsExportConfig,
    backend: &str,
) -> RunProvenance {
    RunProvenance::new(
        APP_VERSION,
        state.seed,
        state.active_preset_id.clone(),
        state
            .active_file_path
            .as_ref()
            .map(|p| p.display().to_string()),
        state.effective_config.simulation.dt,
        backend,
        state.annealing_enabled,
        state.overrides.clone(),
        export_config.params.clone(),
    )
}

/// Builds a complete [`AnalyticsExportBundle`] from GUI state and cache, refreshing any
/// missing or stale observables on demand (even when the Analytics tab is closed).
pub fn build_studio_export_bundle(
    state: &StudioState,
    cache: &AnalyticsCache,
    snapshot: &ParticleSnapshot,
    virial: f32,
    backend: &str,
    include_curves: bool,
) -> AnalyticsExportBundle {
    let export_config = export_config_from_ui(&state.analytics, include_curves);
    let provenance = provenance_from_studio(state, &export_config, backend);
    let cached = CachedObservables {
        step: cache.last_heavy_step,
        velocity_hist: cache.velocity_hist.as_ref(),
        rdf: cache.rdf.as_ref(),
        structure_factor: cache.structure.as_ref(),
        density_profile: cache.density.as_ref(),
        order: cache.order.as_ref(),
        clusters: cache.clusters.as_ref(),
    };
    AnalyticsExportPipeline::build(&AnalyticsExportInput {
        config: &state.effective_config,
        snapshot,
        thermo_history: &cache.thermo_history,
        virial,
        msd_history: Some(cache.msd_tracker.history()),
        order_history: Some(&cache.order_history),
        wall_secs: None,
        export_config,
        provenance,
        cached,
        force_recompute: false,
    })
}

pub fn save_xyz(
    path: &Path,
    snapshot: &ParticleSnapshot,
    config: &SimulationConfig,
    append: bool,
) -> Result<()> {
    write_extended_xyz(path, snapshot, config, append)
}

pub fn save_thermo_csv(path: &Path, history: &ThermoHistory) -> Result<()> {
    write_thermo_csv(path, history)
}

pub fn save_clusters_csv(path: &Path, result: &ClusterResult) -> Result<()> {
    write_clusters_csv(path, result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::i18n::UiLang;
    use hive_analytics::{
        compute_thermo, MsdPoint, MsdTracker, OrderMetrics, RdfResult, ThermoPoint,
    };
    use hive_core::{builtin_presets, parse_yaml_config, CpuSimulation, RuntimeOverrides};

    struct SummaryContext<'a> {
        config: &'a SimulationConfig,
        snapshot: &'a ParticleSnapshot,
        history: &'a ThermoHistory,
        virial: f32,
        order: Option<&'a OrderMetrics>,
        clusters: Option<&'a ClusterResult>,
        backend: &'a str,
        wall_secs: Option<f64>,
        msd: Option<&'a [MsdPoint]>,
        rdf: Option<&'a RdfResult>,
        annealing: bool,
        equilibration_discard: f64,
        msd_fit_skip: f64,
    }

    fn build_summary_json(ctx: &SummaryContext<'_>) -> serde_json::Value {
        let mut export_config = AnalyticsExportConfig::for_config(ctx.config);
        export_config.params.stats_discard = ctx.equilibration_discard;
        export_config.params.msd_fit_skip = ctx.msd_fit_skip;
        export_config.params = export_config.params.sanitized();
        let provenance = RunProvenance::new(
            APP_VERSION,
            0,
            None,
            None,
            ctx.config.simulation.dt,
            ctx.backend,
            ctx.annealing,
            RuntimeOverrides::default(),
            export_config.params.clone(),
        );
        let cached = CachedObservables {
            step: Some(ctx.snapshot.step),
            rdf: ctx.rdf,
            order: ctx.order,
            clusters: ctx.clusters,
            ..Default::default()
        };
        AnalyticsExportPipeline::build(&AnalyticsExportInput {
            config: ctx.config,
            snapshot: ctx.snapshot,
            thermo_history: ctx.history,
            virial: ctx.virial,
            msd_history: ctx.msd,
            order_history: None,
            wall_secs: ctx.wall_secs,
            export_config,
            provenance,
            cached,
            force_recompute: false,
        })
        .summary_json
    }

    #[test]
    fn summary_json_contains_expected_sections() {
        let cfg = parse_yaml_config(builtin_presets()[0].yaml).expect("parse preset");
        let sim = CpuSimulation::new(&cfg, 42);
        let snap = sim.snapshot();
        let history = ThermoHistory::new(64);
        let export_config = AnalyticsExportConfig::for_config(&cfg);
        let provenance = RunProvenance::new(
            APP_VERSION,
            42,
            Some(builtin_presets()[0].id.to_string()),
            None,
            cfg.simulation.dt,
            "cpu",
            false,
            RuntimeOverrides::default(),
            export_config.params.clone(),
        );
        let val = AnalyticsExportPipeline::build(&AnalyticsExportInput {
            config: &cfg,
            snapshot: &snap,
            thermo_history: &history,
            virial: 0.0,
            msd_history: None,
            order_history: None,
            wall_secs: Some(0.12),
            export_config,
            provenance,
            cached: CachedObservables::default(),
            force_recompute: false,
        })
        .summary_json;
        assert_eq!(val["backend"], "cpu");
        assert_eq!(val["particle_count"], cfg.simulation.count);
        assert_eq!(
            val["schema_version"],
            hive_analytics::ANALYTICS_SCHEMA_VERSION
        );
        assert!(val["provenance"]["analytics_params"].is_object());
        assert!(val["caveats"]["canonical_fluctuations"].is_boolean());
        assert!(val["thermodynamics"]["temperature"].is_number());
        assert!(val["velocity_histogram"]["mean_speed"].is_number());
        assert!(val["rdf"]["bins"].is_number());
        assert!(val["structure_factor"]["q_points"].is_number());
        assert!(val["density_profile"]["bins"].is_number());
        assert!(val["order_parameters"]["psi6_global"].is_number());
        assert!(val["clusters"]["num_clusters"].is_number());
        assert_eq!(val["statistics"]["equilibration_discard"], EXPORT_DISCARD);
        assert_eq!(val["statistics"]["msd_fit_skip"], EXPORT_MSD_FIT_SKIP);
    }

    #[test]
    fn gui_and_headless_export_builders_produce_identical_stats_and_curves() {
        let preset = &builtin_presets()[0];
        let mut state = StudioState::from_yaml(
            preset.yaml,
            Some(preset.id.to_string()),
            None,
            42,
            UiLang::En,
        )
        .expect("init state");
        // Customize sliders in GUI
        state.analytics.stats_discard = 0.25;
        state.analytics.msd_fit_skip = 0.35;

        let cfg = state.effective_config.clone();
        let mut sim = CpuSimulation::new(&cfg, 42);
        let mut cache = AnalyticsCache::new();
        let mut history = ThermoHistory::new(2048);
        let mut msd = MsdTracker::new();
        let mut order_history = Vec::new();

        for i in 0..10 {
            if i > 0 {
                sim.step(5);
            }
            let snap = sim.snapshot();
            let virial = sim.stats().sum_virial;
            let pt = compute_thermo(&snap, &cfg, virial);
            cache.thermo_history.push(pt.clone());
            history.push(pt);
            cache.msd_tracker.sample(&snap);
            msd.sample(&snap);
            let ord = hive_analytics::compute_order_metrics(&snap, None);
            let val = if snap.is_3d {
                ord.q6_global as f64
            } else {
                ord.psi6_global as f64
            };
            cache.set_order(ord, &snap);
            order_history.push([snap.sim_time, val]);
        }

        let final_snap = sim.snapshot();
        let final_virial = sim.stats().sum_virial;

        // Simulate closed Analytics tab: cache has NO velocity_hist, rdf, structure, density, clusters
        assert!(cache.velocity_hist.is_none());
        assert!(cache.rdf.is_none());
        assert!(cache.structure.is_none());
        assert!(cache.density.is_none());
        assert!(cache.clusters.is_none());

        let gui_bundle =
            build_studio_export_bundle(&state, &cache, &final_snap, final_virial, "cpu", true);

        let mut headless_cfg = AnalyticsExportConfig::for_config(&cfg);
        headless_cfg.params.stats_discard = 0.25;
        headless_cfg.params.msd_fit_skip = 0.35;
        headless_cfg.include_curves = true;
        let headless_prov = RunProvenance::new(
            APP_VERSION,
            42,
            Some(preset.id.to_string()),
            None,
            cfg.simulation.dt,
            "cpu",
            false,
            RuntimeOverrides::default(),
            headless_cfg.params.clone(),
        );
        let headless_bundle = AnalyticsExportPipeline::build(&AnalyticsExportInput {
            config: &cfg,
            snapshot: &final_snap,
            thermo_history: &history,
            virial: final_virial,
            msd_history: Some(msd.history()),
            order_history: Some(&order_history),
            wall_secs: None,
            export_config: headless_cfg,
            provenance: headless_prov,
            cached: CachedObservables::default(),
            force_recompute: false,
        });

        // Closed Analytics tab must still compute all observables on export
        assert!(gui_bundle.rdf.is_some());
        assert!(gui_bundle.structure_factor.is_some());
        assert!(gui_bundle.density_profile.is_some());
        assert!(gui_bundle.clusters.is_some());
        assert!(gui_bundle.diffusion.is_some());

        // Exact schema and value parity between GUI and headless
        assert_eq!(gui_bundle.summary_json, headless_bundle.summary_json);
    }

    #[test]
    fn changing_gui_sliders_updates_exported_statistics() {
        let preset = &builtin_presets()[0];
        let mut state = StudioState::from_yaml(
            preset.yaml,
            Some(preset.id.to_string()),
            None,
            7,
            UiLang::En,
        )
        .expect("init state");
        let cfg = state.effective_config.clone();
        let mut sim = CpuSimulation::new(&cfg, 7);
        let mut cache = AnalyticsCache::new();
        for i in 0..16 {
            if i > 0 {
                sim.step(4);
            }
            let snap = sim.snapshot();
            cache
                .thermo_history
                .push(compute_thermo(&snap, &cfg, sim.stats().sum_virial));
            cache.msd_tracker.sample(&snap);
        }
        let final_snap = sim.snapshot();
        let virial = sim.stats().sum_virial;

        state.analytics.stats_discard = 0.1;
        state.analytics.msd_fit_skip = 0.1;
        let b1 = build_studio_export_bundle(&state, &cache, &final_snap, virial, "cpu", false);

        state.analytics.stats_discard = 0.5;
        state.analytics.msd_fit_skip = 0.5;
        let b2 = build_studio_export_bundle(&state, &cache, &final_snap, virial, "cpu", false);

        assert!(
            (b1.summary_json["statistics"]["equilibration_discard"]
                .as_f64()
                .unwrap()
                - 0.1)
                .abs()
                < 1e-6
        );
        assert!(
            (b2.summary_json["statistics"]["equilibration_discard"]
                .as_f64()
                .unwrap()
                - 0.5)
                .abs()
                < 1e-6
        );
        assert_ne!(
            b1.summary_json["statistics"]["thermo"]["temperature"]["n"],
            b2.summary_json["statistics"]["thermo"]["temperature"]["n"]
        );
        assert_ne!(
            b1.summary_json["statistics"]["diffusion"]["n"],
            b2.summary_json["statistics"]["diffusion"]["n"]
        );
    }

    #[test]
    fn summary_json_applies_custom_window_fractions() {
        let cfg = parse_yaml_config(builtin_presets()[0].yaml).expect("parse preset");
        let sim = CpuSimulation::new(&cfg, 42);
        let snap = sim.snapshot();

        let mut history = ThermoHistory::new(64);
        for i in 0..20 {
            history.push(ThermoPoint {
                step: i as u64,
                time: i as f64,
                kinetic_energy: 10.0,
                potential_energy: -5.0,
                total_energy: 5.0,
                temperature: if i < 10 { 100.0 } else { 1.0 },
                msqv: 1.0,
                pressure: 0.5,
                per_species_msqv: vec![],
            });
        }

        // First half has slope 1.0, second half has slope 4.0 so changing skip alters the fit.
        let msd: Vec<MsdPoint> = (0..21)
            .map(|i| {
                let t = i as f64;
                let m = if i <= 10 { t } else { 10.0 + 4.0 * (t - 10.0) };
                MsdPoint {
                    time: t,
                    msd: m as f32,
                    diffusion_coeff: 0.0,
                }
            })
            .collect();

        let val = build_summary_json(&SummaryContext {
            config: &cfg,
            snapshot: &snap,
            history: &history,
            virial: 0.0,
            order: None,
            clusters: None,
            backend: "cpu",
            wall_secs: Some(0.1),
            msd: Some(&msd),
            rdf: None,
            annealing: false,
            equilibration_discard: 0.5,
            msd_fit_skip: 0.5,
        });

        assert_eq!(val["statistics"]["equilibration_discard"], 0.5);
        assert_eq!(val["statistics"]["msd_fit_skip"], 0.5);
        assert_eq!(val["statistics"]["thermo"]["temperature"]["n"], 10);
        let mean_t = val["statistics"]["thermo"]["temperature"]["mean"]
            .as_f64()
            .expect("mean temperature");
        assert!((mean_t - 1.0).abs() < 1e-9);

        let diff = &val["statistics"]["diffusion"];
        assert!(diff.is_object(), "diffusion should be populated");
        let slope = diff["slope"].as_f64().expect("diffusion slope");
        assert!((slope - 4.0).abs() < 1e-6);
        assert_eq!(diff["n"], 11);
    }

    #[test]
    fn summary_json_sanitizes_non_finite_and_out_of_range_window_fractions() {
        let cfg = parse_yaml_config(builtin_presets()[0].yaml).expect("parse preset");
        let sim = CpuSimulation::new(&cfg, 42);
        let snap = sim.snapshot();
        let history = ThermoHistory::new(64);

        let non_finite = build_summary_json(&SummaryContext {
            config: &cfg,
            snapshot: &snap,
            history: &history,
            virial: 0.0,
            order: None,
            clusters: None,
            backend: "cpu",
            wall_secs: None,
            msd: None,
            rdf: None,
            annealing: false,
            equilibration_discard: f64::NAN,
            msd_fit_skip: f64::INFINITY,
        });
        assert_eq!(
            non_finite["statistics"]["equilibration_discard"],
            EXPORT_DISCARD
        );
        assert_eq!(
            non_finite["statistics"]["msd_fit_skip"],
            EXPORT_MSD_FIT_SKIP
        );

        let clamped = build_summary_json(&SummaryContext {
            config: &cfg,
            snapshot: &snap,
            history: &history,
            virial: 0.0,
            order: None,
            clusters: None,
            backend: "cpu",
            wall_secs: None,
            msd: None,
            rdf: None,
            annealing: false,
            equilibration_discard: -0.25,
            msd_fit_skip: 1.5,
        });
        assert_eq!(clamped["statistics"]["equilibration_discard"], 0.0);
        assert_eq!(clamped["statistics"]["msd_fit_skip"], 0.9);
    }
}
