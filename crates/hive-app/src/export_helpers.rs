use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use hive_analytics::{
    compute_order_metrics, compute_thermo, diffusion_fit_with_origin, number_density, rdf_shells,
    structure_factor, thermo_summary, write_clusters_csv, write_density_profile_csv,
    write_extended_xyz, write_msd_csv, write_order_history_csv, write_rdf_csv,
    write_structure_factor_csv, write_summary_json, write_thermo_csv, write_velocity_csv,
    ClusterResult, DensityProfile, MsdPoint, OrderMetrics, RdfResult, StructureFactor,
    ThermoHistory, VelocityHistogram,
};
use hive_core::{ParticleSnapshot, SimulationConfig};
use serde_json::json;

/// Structured inputs for summary JSON generation.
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
pub fn build_summary_json(ctx: &SummaryContext<'_>) -> serde_json::Value {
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

    json!({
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

pub fn save_summary_json(path: &Path, summary: &serde_json::Value) -> Result<()> {
    write_summary_json(path, summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hive_analytics::ThermoPoint;
    use hive_core::{builtin_presets, parse_yaml_config, CpuSimulation, ValidatedConfig};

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
        });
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
            msd_origin_time: None,
            rdf: None,
            annealing: false,
            seed: None,
            preset: None,
            config_path: None,
            overrides: None,
            equilibration_discard: -0.25,
            msd_fit_skip: 1.5,
        });
        assert_eq!(clamped["statistics"]["equilibration_discard"], 0.0);
        assert_eq!(clamped["statistics"]["msd_fit_skip"], 0.9);
    }
}
