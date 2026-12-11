use std::time::Instant;

use hive_core::{find_preset, parse_yaml_config, SimulationConfig, ThermostatMode};
use hive_gpu::GpuSimulation;

const WARMUP_STEPS: u32 = 10;
const BENCH_STEPS: u32 = 200;

fn run_case(label: &str, cfg: &SimulationConfig, seed: u64) {
    let mut sim = GpuSimulation::new_headless(cfg, seed).expect("failed to initialize GPU sim");
    let adapter = sim.adapter_name().to_string();

    // Warmup and ensure initial pipelines are compiled.
    sim.step(WARMUP_STEPS);
    let start_stats = sim.readback_stats().expect("readback initial stats");
    let e0 = f64::from(start_stats.sum_ke) + f64::from(start_stats.sum_pe);

    let t0 = Instant::now();
    sim.step(BENCH_STEPS);
    let end_stats = sim.readback_stats().expect("readback final stats");
    let elapsed = t0.elapsed();

    let e1 = f64::from(end_stats.sum_ke) + f64::from(end_stats.sum_pe);
    let abs_drift = (e1 - e0).abs();
    let rel_drift = abs_drift / e0.abs().max(1e-6);

    let ms_total = elapsed.as_secs_f64() * 1000.0;
    let ms_per_step = ms_total / f64::from(BENCH_STEPS);
    let steps_per_sec = f64::from(BENCH_STEPS) / elapsed.as_secs_f64();

    println!(
        "[{label}] adapter=\"{adapter}\" N={} steps={BENCH_STEPS} total={ms_total:.2}ms \
         latency={ms_per_step:.3}ms/step throughput={steps_per_sec:.2}steps/s \
         E0={e0:.4} E1={e1:.4} abs_drift={abs_drift:.4e} rel_drift={rel_drift:.4e}",
        cfg.simulation.count
    );
}

fn main() {
    let preset =
        find_preset("06_stillinger_weber_3d").expect("06_stillinger_weber_3d preset must exist");

    // Case 1: Built-in 512-particle 3D Stillinger-Weber preset (NVE for clean energy-drift measurement).
    let mut cfg_512 = parse_yaml_config(preset.yaml).expect("parse 06_stillinger_weber_3d");
    cfg_512.simulation.thermostat = ThermostatMode::None;
    run_case("sw_3d_512_nve", &cfg_512, 42);

    // Case 2: Larger 4096-particle 3D Stillinger-Weber grid at matched number density (box 48^3 = 8 * 24^3).
    let mut cfg_4096 = cfg_512.clone();
    cfg_4096.simulation.count = 4096;
    cfg_4096.simulation.size.width = 48.0;
    cfg_4096.simulation.size.height = 48.0;
    cfg_4096.simulation.size.depth = 48.0;
    run_case("sw_3d_4096_nve", &cfg_4096, 42);
}
