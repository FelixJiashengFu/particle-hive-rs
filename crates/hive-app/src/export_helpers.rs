use std::path::Path;

use anyhow::{bail, Result};
use hive_analytics::{
    compute_order_metrics, compute_thermo, diffusion_fit, number_density, rdf_shells,
    structure_factor, thermo_summary, write_clusters_csv, write_extended_xyz, write_summary_json,
    write_thermo_csv, ClusterResult, MsdPoint, OrderMetrics, RdfResult, SeriesStats, ThermoHistory,
};
use hive_core::{ParticleSnapshot, SimulationConfig};
use serde_json::json;

fn ensure_finite_f32(val: f32, field: &str) -> Result<()> {
    if !val.is_finite() {
        bail!("cannot build summary JSON: non-finite {field} ({val})");
    }
    Ok(())
}

fn ensure_finite_f64(val: f64, field: &str) -> Result<()> {
    if !val.is_finite() {
        bail!("cannot build summary JSON: non-finite {field} ({val})");
    }
    Ok(())
}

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
    /// `g(r)` for the shell analysis and `S(q)`.
    pub rdf: Option<&'a RdfResult>,
    /// An annealing schedule ran (fluctuations are then not canonical).
    pub annealing: bool,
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
pub fn build_summary_json(ctx: &SummaryContext<'_>) -> Result<serde_json::Value> {
    let latest_thermo = ctx
        .history
        .latest()
        .cloned()
        .unwrap_or_else(|| compute_thermo(ctx.snapshot, ctx.config, ctx.virial));

    let computed_order = ctx
        .order
        .cloned()
        .unwrap_or_else(|| compute_order_metrics(ctx.snapshot, None));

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
    let diffusion = ctx.msd.and_then(|m| diffusion_fit(m, is_3d, msd_fit_skip));
    let rho = number_density(ctx.snapshot);
    let shells = ctx
        .rdf
        .and_then(|r| rdf_shells(&r.r_bins, &r.total_gr, rho, is_3d));
    let sq_peak = ctx
        .rdf
        .and_then(|r| structure_factor(&r.r_bins, &r.total_gr, rho, is_3d, 140))
        .and_then(|sq| sq.peak);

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

pub fn save_summary_json(path: &Path, summary: &serde_json::Value) -> Result<()> {
    write_summary_json(path, summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hive_analytics::ThermoPoint;
    use hive_core::{builtin_presets, parse_yaml_config, CpuSimulation};

    #[test]
    fn summary_json_contains_expected_sections() {
        let cfg = parse_yaml_config(builtin_presets()[0].yaml).expect("parse preset");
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
            rdf: None,
            annealing: false,
            equilibration_discard: EXPORT_DISCARD,
            msd_fit_skip: EXPORT_MSD_FIT_SKIP,
        })
        .expect("valid summary json");
        assert_eq!(val["backend"], "cpu");
        assert_eq!(val["particle_count"], cfg.simulation.count);
        assert!(val["thermodynamics"]["temperature"].is_number());
        assert!(val["order_parameters"]["psi6_global"].is_number());
        assert_eq!(val["statistics"]["equilibration_discard"], EXPORT_DISCARD);
        assert_eq!(val["statistics"]["msd_fit_skip"], EXPORT_MSD_FIT_SKIP);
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
            rdf: None,
            annealing: false,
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
            rdf: None,
            annealing: false,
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
            rdf: None,
            annealing: false,
            equilibration_discard: EXPORT_DISCARD,
            msd_fit_skip: EXPORT_MSD_FIT_SKIP,
        });
        assert!(res_wall.is_err());
    }
}
