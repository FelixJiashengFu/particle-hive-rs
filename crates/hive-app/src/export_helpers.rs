#[cfg(test)]
use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{bail, Result};
#[cfg(test)]
use hive_analytics::{
    compute_order_metrics, compute_thermo, diffusion_fit_with_origin, number_density, rdf_shells,
    structure_factor, thermo_summary, SeriesStats,
};
use hive_analytics::{
    write_clusters_csv, write_density_profile_csv, write_extended_xyz,
    write_extended_xyz_trajectory, write_materials_csv, write_msd_csv, write_order_history_csv,
    write_rdf_csv, write_structure_factor_csv, write_summary_json, write_thermo_csv,
    write_velocity_csv, ClusterResult, DensityProfile, MaterialMorphology, MaterialsOptions,
    MsdPoint, OrderMetrics, RdfResult, StructureFactor, ThermoHistory, VelocityHistogram,
};
use hive_analytics::{
    AnalyticsExportBundle, AnalyticsExportConfig, AnalyticsExportInput, AnalyticsExportPipeline,
    AnalyticsParams, CachedObservables, RunProvenance, DEFAULT_MAX_HEAVY_PARTICLES,
};
use hive_core::{ParticleSnapshot, SimulationConfig};

use crate::app_state::{AnalyticsUiState, StudioState};
use crate::ui::analytics_tab::AnalyticsCache;

/// Application version string recorded in `RunProvenance`.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
#[cfg(test)]
use serde_json::json;

#[cfg(test)]
fn ensure_finite_f32(val: f32, field: &str) -> Result<()> {
    if !val.is_finite() {
        bail!("cannot build summary JSON: non-finite {field} ({val})");
    }
    Ok(())
}

#[cfg(test)]
fn ensure_finite_f64(val: f64, field: &str) -> Result<()> {
    if !val.is_finite() {
        bail!("cannot build summary JSON: non-finite {field} ({val})");
    }
    Ok(())
}

#[cfg(test)]
fn validate_series_stats(stats: &SeriesStats, prefix: &str) -> Result<()> {
    ensure_finite_f64(stats.mean, &format!("{prefix}.mean"))?;
    ensure_finite_f64(stats.std, &format!("{prefix}.std"))?;
    ensure_finite_f64(stats.sem, &format!("{prefix}.sem"))?;
    ensure_finite_f64(stats.inefficiency, &format!("{prefix}.inefficiency"))?;
    ensure_finite_f64(stats.drift, &format!("{prefix}.drift"))?;
    if let Some(err) = stats.drift_err {
        ensure_finite_f64(err, &format!("{prefix}.drift_err"))?;
    }
    ensure_finite_f64(stats.span, &format!("{prefix}.span"))?;
    ensure_finite_f64(stats.min, &format!("{prefix}.min"))?;
    ensure_finite_f64(stats.max, &format!("{prefix}.max"))?;
    Ok(())
}

/// Structured inputs for summary JSON generation.
#[cfg(test)]
pub struct SummaryContext<'a> {
    pub config: &'a SimulationConfig,
    pub snapshot: &'a ParticleSnapshot,
    pub history: &'a ThermoHistory,
    pub virial: f32,
    pub order: Option<&'a OrderMetrics>,
    pub clusters: Option<&'a ClusterResult>,
    pub backend: &'a str,
    pub wall_secs: Option<f64>,
    /// MSD history for the diffusion fit, when one was tracked.
    pub msd: Option<&'a [MsdPoint]>,
    /// Reference origin time `t₀` of the MSD history, when known.
    pub msd_origin_time: Option<f64>,
    /// `g(r)` for the shell analysis and `S(q)`.
    pub rdf: Option<&'a RdfResult>,
    /// An annealing schedule ran (fluctuations are then not canonical).
    pub annealing: bool,
    /// Deterministic PRNG seed used for this run, if known.
    pub seed: Option<u64>,
    /// Built-in preset ID used as the source, if any.
    pub preset: Option<&'a str>,
    /// Config YAML file path used as the source, if any.
    pub config_path: Option<&'a str>,
    /// Applied parameter overrides (`PATH -> VALUE`), if any.
    pub overrides: Option<&'a BTreeMap<String, f32>>,
    /// Fraction of thermodynamic history discarded as equilibration (`0.0..=0.9`).
    pub equilibration_discard: f64,
    /// Fraction of MSD time span skipped before linear diffusion fit (`0.0..=0.9`).
    pub msd_fit_skip: f64,
}

/// Share of the history treated as equilibration in exported statistics.
pub const EXPORT_DISCARD: f64 = 0.2;
/// Share of the MSD time span skipped before fitting the diffusive slope.
pub const EXPORT_MSD_FIT_SKIP: f64 = 0.3;

#[cfg(test)]
fn sanitize_window_fraction(value: f64, default: f64) -> f64 {
    let clamped = if value.is_finite() {
        value.clamp(0.0, 0.9)
    } else {
        default
    };
    if clamped == 0.0 {
        0.0
    } else {
        clamped
    }
}

/// Builds a rich structured JSON summary combining config metadata, thermodynamics, order metrics, and clustering.
#[cfg(test)]
pub fn build_summary_json(ctx: &SummaryContext<'_>) -> Result<serde_json::Value> {
    let latest_thermo = ctx
        .history
        .latest()
        .cloned()
        .unwrap_or_else(|| compute_thermo(ctx.snapshot, ctx.config, ctx.virial));

    let is_3d = ctx.snapshot.is_3d;
    let equilibration_discard = sanitize_window_fraction(ctx.equilibration_discard, EXPORT_DISCARD);
    let msd_fit_skip = sanitize_window_fraction(ctx.msd_fit_skip, EXPORT_MSD_FIT_SKIP);
    let (ensemble, canonical) = crate::ui::analytics_tab::ensemble_of(ctx.config, ctx.annealing);
    let thermo_stats = thermo_summary(
        ctx.history.points(),
        ctx.snapshot.len(),
        is_3d,
        ensemble,
        equilibration_discard,
    );
    let diffusion = ctx
        .msd
        .and_then(|m| diffusion_fit_with_origin(m, is_3d, msd_fit_skip, ctx.msd_origin_time));
    let rho = number_density(ctx.snapshot);
    let shells = ctx
        .rdf
        .and_then(|r| rdf_shells(&r.r_bins, &r.total_gr, rho, is_3d));
    let sq_peak = ctx
        .rdf
        .and_then(|r| structure_factor(&r.r_bins, &r.total_gr, rho, is_3d, 140))
        .and_then(|sq| sq.peak);

    let empty_overrides = BTreeMap::new();
    let overrides_map = ctx.overrides.unwrap_or(&empty_overrides);

    let computed_order = ctx.order.cloned().unwrap_or_else(|| {
        let rdf_cutoff = shells
            .and_then(|sh| sh.first_min_r)
            .map(|r| r as f32)
            .filter(|r| r.is_finite() && *r > 0.0);
        compute_order_metrics(ctx.snapshot, rdf_cutoff)
    });

    ensure_finite_f64(ctx.snapshot.sim_time, "sim_time")?;
    for (axis, &v) in ctx.snapshot.box_size.iter().enumerate() {
        ensure_finite_f32(v, &format!("box_size[{axis}]"))?;
    }
    if let Some(wall) = ctx.wall_secs {
        ensure_finite_f64(wall, "wall_seconds")?;
    }
    ensure_finite_f32(
        latest_thermo.kinetic_energy,
        "thermodynamics.kinetic_energy",
    )?;
    ensure_finite_f32(
        latest_thermo.potential_energy,
        "thermodynamics.potential_energy",
    )?;
    ensure_finite_f32(latest_thermo.total_energy, "thermodynamics.total_energy")?;
    ensure_finite_f32(latest_thermo.temperature, "thermodynamics.temperature")?;
    ensure_finite_f32(latest_thermo.msqv, "thermodynamics.msqv")?;
    ensure_finite_f32(latest_thermo.pressure, "thermodynamics.pressure")?;
    for (s, &v) in latest_thermo.per_species_msqv.iter().enumerate() {
        ensure_finite_f32(v, &format!("thermodynamics.per_species_msqv[{s}]"))?;
    }
    ensure_finite_f32(computed_order.psi4_global, "order_parameters.psi4_global")?;
    ensure_finite_f32(computed_order.psi6_global, "order_parameters.psi6_global")?;
    ensure_finite_f32(computed_order.q4_global, "order_parameters.q4_global")?;
    ensure_finite_f32(computed_order.q6_global, "order_parameters.q6_global")?;
    ensure_finite_f64(rho, "statistics.number_density")?;

    if let Some(ts) = &thermo_stats {
        validate_series_stats(&ts.temperature, "statistics.thermo.temperature")?;
        validate_series_stats(&ts.kinetic, "statistics.thermo.kinetic")?;
        validate_series_stats(&ts.potential, "statistics.thermo.potential")?;
        validate_series_stats(&ts.total, "statistics.thermo.total")?;
        validate_series_stats(&ts.pressure, "statistics.thermo.pressure")?;
        if let Some(cv) = ts.cv_per_particle {
            ensure_finite_f64(cv, "statistics.thermo.cv_per_particle")?;
        }
    }
    if let Some(d) = &diffusion {
        ensure_finite_f64(d.d, "statistics.diffusion.d")?;
        ensure_finite_f64(d.slope, "statistics.diffusion.slope")?;
        ensure_finite_f64(d.intercept, "statistics.diffusion.intercept")?;
        ensure_finite_f64(d.r2, "statistics.diffusion.r2")?;
        if let Some(a) = d.alpha {
            ensure_finite_f64(a, "statistics.diffusion.alpha")?;
        }
        ensure_finite_f64(d.t_from, "statistics.diffusion.t_from")?;
        ensure_finite_f64(d.t_to, "statistics.diffusion.t_to")?;
    }
    if let Some(sh) = &shells {
        ensure_finite_f64(sh.first_peak_r, "statistics.rdf_shells.first_peak_r")?;
        ensure_finite_f64(sh.first_peak_g, "statistics.rdf_shells.first_peak_g")?;
        if let Some(mr) = sh.first_min_r {
            ensure_finite_f64(mr, "statistics.rdf_shells.first_min_r")?;
        }
        if let Some(c) = sh.coordination {
            ensure_finite_f64(c, "statistics.rdf_shells.coordination")?;
        }
    }
    if let Some((q, s)) = sq_peak {
        ensure_finite_f64(q, "statistics.structure_factor_peak.q")?;
        ensure_finite_f64(s, "statistics.structure_factor_peak.s")?;
    }
    if let Some(cl) = ctx.clusters {
        ensure_finite_f32(cl.mean_size, "clusters.mean_size")?;
    }

    Ok(json!({
        "name": ctx.config.name,
        "backend": ctx.backend,
        "seed": ctx.seed,
        "preset": ctx.preset,
        "config": ctx.config_path,
        "overrides": overrides_map,
        "step": ctx.snapshot.step,
        "sim_time": ctx.snapshot.sim_time,
        "particle_count": ctx.snapshot.len(),
        "is_3d": ctx.snapshot.is_3d,
        "box_size": ctx.snapshot.box_size,
        "boundary": format!("{:?}", ctx.snapshot.boundary),
        "integrator": format!("{:?}", ctx.config.simulation.integrator),
        "thermostat": format!("{:?}", ctx.config.simulation.thermostat),
        "wall_seconds": ctx.wall_secs,
        "thermodynamics": {
            "kinetic_energy": latest_thermo.kinetic_energy,
            "potential_energy": latest_thermo.potential_energy,
            "total_energy": latest_thermo.total_energy,
            "temperature": latest_thermo.temperature,
            "msqv": latest_thermo.msqv,
            "pressure": latest_thermo.pressure,
            "per_species_msqv": latest_thermo.per_species_msqv,
            "samples_recorded": ctx.history.len(),
        },
        "order_parameters": {
            "psi4_global": computed_order.psi4_global,
            "psi6_global": computed_order.psi6_global,
            "q4_global": computed_order.q4_global,
            "q6_global": computed_order.q6_global,
            "psi4_local_mean": computed_order.psi4_local_mean,
            "psi6_local_mean": computed_order.psi6_local_mean,
            "q4_local_mean": computed_order.q4_local_mean,
            "q6_local_mean": computed_order.q6_local_mean,
            "cutoff_used": computed_order.cutoff_used,
            "qualified_fraction": computed_order.qualified_fraction,
            "mean_neighbors": computed_order.mean_neighbors,
        },
        "statistics": {
            "equilibration_discard": equilibration_discard,
            "msd_fit_skip": msd_fit_skip,
            "number_density": rho,
            "ensemble": ensemble,
            "canonical_fluctuations": canonical,
            "thermo": thermo_stats,
            "diffusion": diffusion,
            "rdf_shells": shells,
            "structure_factor_peak": sq_peak.map(|(q, s)| json!({"q": q, "s": s})),
        },
        "clusters": ctx.clusters.map(|c| json!({
            "num_clusters": c.num_clusters,
            "noise_count": c.noise_count,
            "mean_size": c.mean_size,
            "largest_cluster": c.largest_cluster,
            "size_histogram": c.size_histogram,
        })),
    }))
}

/// Resolves CLI material morphology overrides against `cfg`, returning `None` only when the
/// configuration defines no particle species.
pub fn resolve_materials_options(
    cfg: &SimulationConfig,
    cli: &crate::cli::MaterialsCliArgs,
) -> Result<Option<MaterialsOptions>> {
    let Some(mut opts) = AnalyticsParams::for_config(cfg).materials else {
        if cli.materials_species_a.is_some()
            || cli.materials_species_b.is_some()
            || cli.materials_cutoff.is_some()
            || cli.materials_axis.is_some()
            || cli.materials_slabs.is_some()
        {
            bail!("Cannot configure material morphology: simulation has no species.");
        }
        return Ok(None);
    };

    let parse_species = |raw: &str, flag: &str| -> Result<usize> {
        let trimmed = raw.trim();
        if let Some(idx) = cfg.particles.iter().position(|sp| sp.name == trimmed) {
            return Ok(idx);
        }
        if let Some(idx) = cfg
            .particles
            .iter()
            .position(|sp| sp.name.eq_ignore_ascii_case(trimmed))
        {
            return Ok(idx);
        }
        if let Ok(idx) = trimmed.parse::<usize>() {
            if idx < cfg.particles.len() {
                return Ok(idx);
            }
            bail!(
                "{flag} index {idx} is out of range (simulation has {} species)",
                cfg.particles.len()
            );
        }
        let known: Vec<&str> = cfg.particles.iter().map(|s| s.name.as_str()).collect();
        bail!(
            "Unknown {flag} `{trimmed}` (available species: {})",
            known.join(", ")
        );
    };

    if let Some(ref a) = cli.materials_species_a {
        opts.species_a = parse_species(a, "--materials-species-a")?;
    }
    if let Some(ref b) = cli.materials_species_b {
        opts.species_b = parse_species(b, "--materials-species-b")?;
    }
    if let Some(cutoff) = cli.materials_cutoff {
        if !cutoff.is_finite() || cutoff <= 0.0 {
            bail!("--materials-cutoff must be positive and finite (got {cutoff})");
        }
        opts.cutoff = cutoff;
    }
    if let Some(ref axis_str) = cli.materials_axis {
        let axis = match axis_str.trim().to_ascii_lowercase().as_str() {
            "x" | "0" => 0,
            "y" | "1" => 1,
            "z" | "2" => 2,
            other => bail!("Invalid --materials-axis `{other}` (expected x, y, z, 0, 1, or 2)"),
        };
        let dim = if cfg.simulation.three_dimensions {
            3
        } else {
            2
        };
        if axis >= dim {
            bail!(
                "Invalid --materials-axis `{axis_str}` for {}D simulation",
                dim
            );
        }
        opts.axis = axis;
    }
    if let Some(slabs) = cli.materials_slabs {
        if !(2..=400).contains(&slabs) {
            bail!("--materials-slabs must be in 2..=400 (got {slabs})");
        }
        opts.bins = slabs;
    }
    Ok(Some(opts))
}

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
            materials: Some(ui.materials),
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
        state.sim.seed,
        state.sim.active_preset_id.clone(),
        state
            .sim
            .active_file_path
            .as_ref()
            .map(|p| p.display().to_string()),
        state.sim.effective_config.simulation.dt,
        backend,
        state.sim.annealing_enabled,
        state.sim.overrides.clone(),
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
        materials: cache.materials.as_ref(),
    };
    AnalyticsExportPipeline::build(&AnalyticsExportInput {
        config: &state.sim.effective_config,
        snapshot,
        thermo_history: &cache.thermo_history,
        virial,
        msd_history: Some(cache.msd_tracker.history()),
        msd_origin_time: Some(cache.msd_tracker.origin_time()),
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
    order: Option<&OrderMetrics>,
    clusters: Option<&ClusterResult>,
    append: bool,
) -> Result<()> {
    write_extended_xyz(path, snapshot, config, order, clusters, append)
}

/// Writes every buffered history frame as one multi-frame Extended XYZ trajectory.
pub fn save_trajectory_xyz(
    path: &Path,
    snapshots: &[ParticleSnapshot],
    config: &SimulationConfig,
) -> Result<()> {
    write_extended_xyz_trajectory(path, snapshots, config)
}

pub fn save_thermo_csv(
    path: &Path,
    history: &ThermoHistory,
    species_names: &[String],
) -> Result<()> {
    write_thermo_csv(path, history, species_names)
}

pub fn save_velocity_csv(path: &Path, hist: &VelocityHistogram) -> Result<()> {
    write_velocity_csv(path, hist)
}

pub fn save_rdf_csv(path: &Path, rdf: &RdfResult) -> Result<()> {
    write_rdf_csv(path, rdf)
}

pub fn save_msd_csv(path: &Path, history: &[MsdPoint]) -> Result<()> {
    write_msd_csv(path, history)
}

pub fn save_order_history_csv(path: &Path, history: &[[f64; 2]], is_3d: bool) -> Result<()> {
    write_order_history_csv(path, history, is_3d)
}

pub fn save_clusters_csv(path: &Path, result: &ClusterResult) -> Result<()> {
    write_clusters_csv(path, result)
}

pub fn save_structure_factor_csv(path: &Path, sq: &StructureFactor) -> Result<()> {
    write_structure_factor_csv(path, sq)
}

pub fn save_density_profile_csv(path: &Path, profile: &DensityProfile) -> Result<()> {
    write_density_profile_csv(path, profile)
}

pub fn save_materials_csv(path: &Path, morphology: &MaterialMorphology) -> Result<()> {
    write_materials_csv(path, morphology)
}

pub fn save_summary_json(path: &Path, summary: &serde_json::Value) -> Result<()> {
    write_summary_json(path, summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::i18n::UiLang;
    use hive_analytics::{MsdTracker, ThermoPoint};
    use hive_core::{
        builtin_presets, parse_yaml_config, CpuSimulation, RuntimeOverrides, ValidatedConfig,
    };

    #[test]
    fn summary_json_contains_expected_sections() {
        let cfg = ValidatedConfig::try_from(
            parse_yaml_config(builtin_presets()[0].yaml).expect("parse preset"),
        )
        .expect("valid preset");
        let sim = CpuSimulation::new(&cfg, 42);
        let snap = sim.snapshot();
        let history = ThermoHistory::new(64);
        let val = build_summary_json(&SummaryContext {
            config: &cfg,
            snapshot: &snap,
            history: &history,
            virial: 0.0,
            order: None,
            clusters: None,
            backend: "cpu",
            wall_secs: Some(0.12),
            msd: None,
            msd_origin_time: None,
            rdf: None,
            annealing: false,
            seed: Some(42),
            preset: Some("01_morse_liquids"),
            config_path: None,
            overrides: None,
            equilibration_discard: EXPORT_DISCARD,
            msd_fit_skip: EXPORT_MSD_FIT_SKIP,
        })
        .expect("valid summary json");
        assert_eq!(val["backend"], "cpu");
        assert_eq!(val["seed"], 42);
        assert_eq!(val["preset"], "01_morse_liquids");
        assert!(val["overrides"].is_object());
        assert_eq!(val["particle_count"], cfg.simulation.count);
        assert!(val["thermodynamics"]["temperature"].is_number());
        assert!(val["order_parameters"]["psi6_global"].is_number());
        assert!(val["order_parameters"]["psi4_local_mean"].is_number());
        assert!(val["order_parameters"]["psi6_local_mean"].is_number());
        assert!(val["order_parameters"]["q4_local_mean"].is_number());
        assert!(val["order_parameters"]["q6_local_mean"].is_number());
        assert!(val["order_parameters"]["cutoff_used"].is_number());
        assert!(val["order_parameters"]["qualified_fraction"].is_number());
        assert!(val["order_parameters"]["mean_neighbors"].is_number());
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

        let cfg = state.sim.effective_config.clone();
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
            msd_origin_time: Some(msd.origin_time()),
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
        let cfg = state.sim.effective_config.clone();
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
        let cfg = ValidatedConfig::try_from(
            parse_yaml_config(builtin_presets()[0].yaml).expect("parse preset"),
        )
        .expect("valid preset");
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
            msd_origin_time: None,
            rdf: None,
            annealing: false,
            seed: Some(42),
            preset: None,
            config_path: None,
            overrides: None,
            equilibration_discard: 0.5,
            msd_fit_skip: 0.5,
        })
        .expect("valid summary json");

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
        let cfg = ValidatedConfig::try_from(
            parse_yaml_config(builtin_presets()[0].yaml).expect("parse preset"),
        )
        .expect("valid preset");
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
            msd_origin_time: None,
            rdf: None,
            annealing: false,
            seed: None,
            preset: None,
            config_path: None,
            overrides: None,
            equilibration_discard: f64::NAN,
            msd_fit_skip: f64::INFINITY,
        })
        .expect("valid summary json");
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
            msd_origin_time: None,
            rdf: None,
            annealing: false,
            seed: None,
            preset: None,
            config_path: None,
            overrides: None,
            equilibration_discard: -0.25,
            msd_fit_skip: 1.5,
        })
        .expect("valid summary json");
        assert_eq!(clamped["statistics"]["equilibration_discard"], 0.0);
        assert_eq!(clamped["statistics"]["msd_fit_skip"], 0.9);
    }

    #[test]
    fn summary_json_rejects_non_finite_inputs() {
        let cfg = parse_yaml_config(builtin_presets()[0].yaml).expect("parse preset");
        let sim = CpuSimulation::new(&cfg, 42);
        let mut snap = sim.snapshot();
        snap.sim_time = f64::NAN;
        let history = ThermoHistory::new(64);
        let res = build_summary_json(&SummaryContext {
            config: &cfg,
            snapshot: &snap,
            history: &history,
            virial: 0.0,
            order: None,
            clusters: None,
            backend: "cpu",
            wall_secs: Some(0.12),
            msd: None,
            msd_origin_time: None,
            rdf: None,
            annealing: false,
            seed: None,
            preset: None,
            config_path: None,
            overrides: None,
            equilibration_discard: EXPORT_DISCARD,
            msd_fit_skip: EXPORT_MSD_FIT_SKIP,
        });
        assert!(res.is_err());

        let snap_ok = sim.snapshot();
        let res_wall = build_summary_json(&SummaryContext {
            config: &cfg,
            snapshot: &snap_ok,
            history: &history,
            virial: 0.0,
            order: None,
            clusters: None,
            backend: "cpu",
            wall_secs: Some(f64::INFINITY),
            msd: None,
            msd_origin_time: None,
            rdf: None,
            annealing: false,
            seed: None,
            preset: None,
            config_path: None,
            overrides: None,
            equilibration_discard: EXPORT_DISCARD,
            msd_fit_skip: EXPORT_MSD_FIT_SKIP,
        });
        assert!(res_wall.is_err());
    }

    #[test]
    fn studio_export_bundle_includes_materials_csv_and_summary() {
        let preset = hive_core::find_preset("18_oled_host_guest").expect("oled preset");
        let state = StudioState::from_yaml(
            preset.yaml,
            Some(preset.id.to_string()),
            None,
            42,
            crate::ui::i18n::UiLang::En,
        )
        .expect("studio state");
        let mut cfg = state.sim.effective_config.clone();
        cfg.simulation.count = 48;
        let sim = hive_core::CpuSimulation::new(&cfg, 42);
        let snap = sim.snapshot();
        let cache = AnalyticsCache::new();

        let bundle = build_studio_export_bundle(&state, &cache, &snap, 0.0, "cpu", false);
        assert!(bundle.materials.is_some());
        assert!(bundle.summary_json["materials"].is_object());

        let dir = std::env::temp_dir().join(format!(
            "hive_studio_bundle_materials_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let manifest = bundle.write_bundle_dir(&dir).expect("write bundle dir");
        assert!(dir.join("materials.csv").is_file());
        assert!(manifest
            .files
            .iter()
            .any(|f| f.dataset == "materials" && f.path == "materials.csv"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
