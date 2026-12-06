use std::path::Path;

use anyhow::Result;
use hive_analytics::{
    compute_order_metrics, compute_thermo, write_clusters_csv, write_extended_xyz,
    write_summary_json, write_thermo_csv, ClusterResult, OrderMetrics, ThermoHistory,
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
}

/// Builds a rich structured JSON summary combining config metadata, thermodynamics, order metrics, and clustering.
pub fn build_summary_json(ctx: &SummaryContext<'_>) -> serde_json::Value {
    let latest_thermo = ctx
        .history
        .latest()
        .cloned()
        .unwrap_or_else(|| compute_thermo(ctx.snapshot, ctx.config, ctx.virial));

    let computed_order = ctx
        .order
        .cloned()
        .unwrap_or_else(|| compute_order_metrics(ctx.snapshot, None));

    json!({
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
        });
        assert_eq!(val["backend"], "cpu");
        assert_eq!(val["particle_count"], cfg.simulation.count);
        assert!(val["thermodynamics"]["temperature"].is_number());
        assert!(val["order_parameters"]["psi6_global"].is_number());
    }
}
