use std::path::PathBuf;

use hive_core::{
    find_preset, parse_yaml_config, BoundaryMode, CpuSimulation, IntegratorMode, RuntimeOverrides,
    ThermostatMode,
};
use hive_gpu::{
    BrushMode, BrushPreview, BrushState, Camera3D, CameraPreset, ColorMode, Colormap,
    GpuSimulation, SceneRenderer, VisualOptions,
};

fn compare_gpu_vs_cpu_parity(yaml: &str, steps: u32, seed: u64, pos_tol: f32, energy_tol: f32) {
    let cfg = parse_yaml_config(yaml).expect("valid yaml");
    let mut cpu = CpuSimulation::new(&cfg, seed);
    let mut gpu = GpuSimulation::new_headless(&cfg, seed).expect("GPU headless init");

    // Step 0 initial force & energy parity (match by orig_id since CpuSimulation keeps spatial-cell order)
    let cpu_s0 = cpu.snapshot();
    let gpu_s0 = gpu.readback_snapshot();
    assert_eq!(cpu_s0.len(), gpu_s0.len());
    let mut cpu0_by_orig = vec![0usize; cpu_s0.len()];
    for (idx, &oid) in cpu_s0.orig_ids.iter().enumerate() {
        cpu0_by_orig[oid as usize] = idx;
    }
    for g_idx in 0..gpu_s0.len() {
        let oid = gpu_s0.orig_ids[g_idx] as usize;
        let c_idx = cpu0_by_orig[oid];
        for d in 0..3 {
            let df = (cpu_s0.forces[c_idx][d] - gpu_s0.forces[g_idx][d]).abs();
            assert!(
                df < 1e-2 + 1e-3 * cpu_s0.forces[c_idx][d].abs(),
                "t=0 force mismatch at orig_id {oid} axis {d}: cpu={} gpu={}",
                cpu_s0.forces[c_idx][d],
                gpu_s0.forces[g_idx][d]
            );
        }
        let dpe = (cpu_s0.potential_energies[c_idx] - gpu_s0.potential_energies[g_idx]).abs();
        assert!(
            dpe < 1e-2 + 1e-3 * cpu_s0.potential_energies[c_idx].abs(),
            "t=0 PE mismatch at orig_id {oid}: cpu={} gpu={}",
            cpu_s0.potential_energies[c_idx],
            gpu_s0.potential_energies[g_idx]
        );
    }

    cpu.step(steps);
    gpu.step(steps);

    let cpu_snap = cpu.snapshot();
    let gpu_snap = gpu.readback_snapshot();
    let cpu_stats = cpu.stats();
    let gpu_stats = gpu.readback_stats();

    let n = cpu_snap.len();
    // Map CPU snapshot by orig_id (CpuSimulation keeps cell-sorted order)
    let mut cpu_by_orig = vec![0usize; n];
    for (idx, &oid) in cpu_snap.orig_ids.iter().enumerate() {
        cpu_by_orig[oid as usize] = idx;
    }

    let mut max_pos_err = 0.0f32;
    for g_idx in 0..n {
        let oid = gpu_snap.orig_ids[g_idx] as usize;
        let c_idx = cpu_by_orig[oid];
        let delta = cpu_snap.min_image_delta(cpu_snap.positions[c_idx], gpu_snap.positions[g_idx]);
        let err = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
        assert!(
            err.is_finite(),
            "Non-finite position delta at orig_id {oid}"
        );
        max_pos_err = max_pos_err.max(err);
    }
    assert!(
        max_pos_err < pos_tol,
        "Max position error {max_pos_err} exceeded tol {pos_tol} after {steps} steps"
    );

    let ke_err = (cpu_stats.sum_ke - gpu_stats.sum_ke).abs();
    let pe_err = (cpu_stats.sum_pe - gpu_stats.sum_pe).abs();
    assert!(
        ke_err <= energy_tol * cpu_stats.sum_ke.abs().max(1.0),
        "KE mismatch: cpu={} gpu={}",
        cpu_stats.sum_ke,
        gpu_stats.sum_ke
    );
    assert!(
        pe_err <= energy_tol * cpu_stats.sum_pe.abs().max(1.0),
        "PE mismatch: cpu={} gpu={}",
        cpu_stats.sum_pe,
        gpu_stats.sum_pe
    );
}

#[test]
fn small_particle_counts_no_panic_or_nan() {
    let base_yaml = r#"
simulation:
  count: 1
  minGridSize: 10.0
  dT: 0.002
  threeDimensions: false
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  size: { width: 40, height: 40, depth: 40 }
particles:
  A: { color: "ff5533", radius: 1.0, distribution: 1 }
interactions:
  lennardJones:
    A-A: { sigma: 2.0, epsilon: 1.0 }
"#;
    for &count in &[0u32, 1, 2, 7, 31] {
        let mut cfg = parse_yaml_config(base_yaml).unwrap();
        cfg.simulation.count = count;
        let mut gpu = GpuSimulation::new_headless(&cfg, 42).unwrap();
        gpu.step(25);
        let snap = gpu.readback_snapshot();
        let stats = gpu.readback_stats();
        assert_eq!(snap.len(), count as usize);
        assert!(
            stats.sum_ke.is_finite() && stats.sum_pe.is_finite() && stats.sum_virial.is_finite()
        );
        for i in 0..snap.len() {
            for d in 0..3 {
                assert!(snap.positions[i][d].is_finite());
                assert!(snap.velocities[i][d].is_finite());
                assert!(snap.forces[i][d].is_finite());
            }
            assert!(snap.potential_energies[i].is_finite());
        }
    }
}

#[test]
fn gpu_vs_cpu_parity_lennard_jones_pbc_and_nve_conservation() {
    let yaml = r#"
simulation:
  count: 64
  minGridSize: 8.0
  dT: 0.002
  maxVelocity: 20.0
  maxForce: 5000.0
  threeDimensions: false
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  initTemperature: 0.8
  size: { width: 40, height: 40, depth: 40 }
particles:
  A: { color: "38bdf8", radius: 1.0, distribution: 1 }
interactions:
  lennardJones:
    A-A: { sigma: 2.0, epsilon: 1.0 }
"#;
    compare_gpu_vs_cpu_parity(yaml, 40, 777, 5e-3, 5e-3);

    // NVE total energy conservation over 300 steps (unclamped symplectic regime)
    let nve_yaml = r#"
simulation:
  count: 64
  minGridSize: 8.0
  dT: 0.001
  maxVelocity: 50.0
  maxForce: 100000.0
  threeDimensions: false
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  initTemperature: 0.6
  size: { width: 48, height: 48, depth: 48 }
particles:
  A: { color: "38bdf8", radius: 1.8, distribution: 1 }
interactions:
  lennardJones:
    A-A: { sigma: 1.8, epsilon: 1.0 }
"#;
    let cfg = parse_yaml_config(nve_yaml).unwrap();
    let mut gpu = GpuSimulation::new_headless(&cfg, 777).unwrap();
    let s0 = gpu.readback_stats();
    let e0 = s0.sum_ke + s0.sum_pe;
    gpu.step(300);
    let s1 = gpu.readback_stats();
    let e1 = s1.sum_ke + s1.sum_pe;
    let drift = (e1 - e0).abs() / e0.abs().max(1.0);
    assert!(
        drift < 0.01,
        "NVE energy drift too high: e0={e0}, e1={e1}, drift={drift}"
    );
}

#[test]
fn gpu_vs_cpu_parity_remaining_potentials_external_forces_and_boundaries() {
    let all_pair_yaml = r#"
simulation:
  count: 36
  minGridSize: 10.0
  dT: 0.0015
  maxVelocity: 25.0
  maxForce: 10000.0
  threeDimensions: true
  boundary: softWall
  wallSigma: 3.0
  wallEpsilon: 0.01
  integrator: velocityVerlet
  thermostat: noseHoover
  targetVelocity: 2.0
  initTemperature: 0.8
  size: { width: 32, height: 32, depth: 32 }
particles:
  P:
    color: "38bdf8"
    radius: 1.1
    distribution: 1
    charge: 1.2
    mass: 1.4
interactions:
  buckingham:
    P-P: { A: 80.0, B: 2.0, C: 10.0, r_min: 0.6 }
  harmonic:
    P-P: { k: 6.0, r0: 3.0, cutoff: 4.5 }
  mie:
    P-P: { sigma: 2.0, epsilon: 0.8, n: 10.0, m: 5.0 }
  gaussian:
    P-P: { A: 4.0, sigma: 1.5, r0: 0.0 }
  gravity:
    P: { fx: 0.0, fy: -0.4, fz: 0.1 }
  electric_field:
    global: { ex: 0.2, ey: -0.1, ez: 0.05 }
  magnetic_field:
    global: { bx: 0.0, by: 0.0, bz: 0.6 }
  vortex:
    global: { cx: 16.0, cy: 16.0, cz: 16.0, strength: 1.0, inward: 0.2 }
  harmonic_trap:
    global: { cx: 16.0, cy: 16.0, cz: 16.0, k: 0.15 }
"#;
    compare_gpu_vs_cpu_parity(all_pair_yaml, 25, 314, 5e-3, 5e-3);

    // Reflect boundary + Minimize integrator parity
    let mut reflect_cfg = parse_yaml_config(all_pair_yaml).unwrap();
    reflect_cfg.simulation.boundary = BoundaryMode::Reflect;
    reflect_cfg.simulation.integrator = IntegratorMode::Minimize;
    reflect_cfg.simulation.thermostat = ThermostatMode::None;
    let mut cpu = CpuSimulation::new(&reflect_cfg, 271);
    let mut gpu = GpuSimulation::new_headless(&reflect_cfg, 271).unwrap();
    let pe0 = gpu.readback_stats().sum_pe;
    cpu.step(20);
    gpu.step(20);
    let pe1 = gpu.readback_stats().sum_pe;
    assert!(
        pe1 <= pe0 + 1e-2,
        "Minimize should reduce PE: {pe0} -> {pe1}"
    );
    let cs = cpu.snapshot();
    let gs = gpu.readback_snapshot();
    assert_eq!(cs.len(), gs.len());
}

#[test]
fn gpu_vs_cpu_parity_morse() {
    let yaml = r#"
simulation:
  count: 80
  minGridSize: 10.0
  dT: 0.002
  maxVelocity: 20.0
  maxForce: 5000.0
  threeDimensions: false
  boundary: periodic
  integrator: velocityVerlet
  thermostat: berendsen
  targetVelocity: 2.0
  targetVelocityStrength: 2.0
  size: { width: 50, height: 50, depth: 50 }
particles:
  A: { color: "ff4444", radius: 1.2, distribution: 1 }
  B: { color: "4499ff", radius: 1.2, distribution: 1 }
interactions:
  morse:
    A-B: { De: 8.0, a: 1.5, re: 2.8 }
    A-A: { De: 1.0, a: 1.2, re: 3.5 }
    B-B: { De: 1.0, a: 1.2, re: 3.5 }
"#;
    compare_gpu_vs_cpu_parity(yaml, 40, 123, 5e-3, 5e-3);
}

#[test]
fn gpu_vs_cpu_parity_yukawa_3d() {
    let yaml = r#"
simulation:
  count: 64
  minGridSize: 11.5
  dT: 0.002
  maxVelocity: 15.0
  maxForce: 5000.0
  threeDimensions: true
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  initTemperature: 0.5
  size: { width: 28, height: 28, depth: 28 }
particles:
  Na: { color: "a855f7", radius: 1.0, distribution: 1, charge: 1.0, mass: 1.0 }
  Cl: { color: "22c55e", radius: 1.3, distribution: 1, charge: -1.0, mass: 1.5 }
interactions:
  wca:
    Na-Na: { sigma: 2.1, epsilon: 1.2 }
    Cl-Cl: { sigma: 2.7, epsilon: 1.2 }
    Na-Cl: { sigma: 2.4, epsilon: 1.2 }
  yukawa:
    Na-Cl: { strength: -12.0, kappa: 0.3, cutoff: 10.0 }
    Na-Na: { strength: 12.0, kappa: 0.3, cutoff: 10.0 }
    Cl-Cl: { strength: 12.0, kappa: 0.3, cutoff: 10.0 }
"#;
    compare_gpu_vs_cpu_parity(yaml, 30, 99, 5e-3, 5e-3);
}

#[test]
fn gpu_vs_cpu_parity_tersoff_and_stillinger_weber() {
    let tersoff_yaml = r#"
simulation:
  count: 60
  minGridSize: 5.0
  dT: 0.001
  maxVelocity: 10.0
  maxForce: 20000.0
  threeDimensions: false
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  cutoffR: 3.0
  cutoffD: 0.2
  initTemperature: 0.3
  size: { width: 32, height: 32, depth: 32 }
particles:
  Si: { color: "38bdf8", radius: 1.1, distribution: 1 }
interactions:
  tersoff_simple:
    Si-Si: { beta: 0.33675, n: 22.956, A: 3264.7, B: 95.373, lambda1: 3.2394, lambda2: 1.3258 }
"#;
    compare_gpu_vs_cpu_parity(tersoff_yaml, 25, 55, 5e-3, 5e-3);

    let sw_yaml = r#"
simulation:
  count: 48
  minGridSize: 4.5
  dT: 0.002
  maxVelocity: 8.0
  maxForce: 5000.0
  threeDimensions: true
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  initTemperature: 0.3
  size: { width: 16, height: 16, depth: 16 }
particles:
  Si: { color: "f59e0b", radius: 0.95, distribution: 1 }
interactions:
  stillinger_weber:
    Si-Si-Si:
      epsilon: 2.168
      sigma: 2.0951
      a: 1.80
      A: 7.049556
      B: 0.6022246
      p: 4.0
      q: 0.0
      lambda: 21.0
      gamma: 1.20
      cosTheta0: -0.3333333
"#;
    compare_gpu_vs_cpu_parity(sw_yaml, 20, 88, 5e-3, 5e-3);
}

#[test]
fn periodic_wrapping_and_unwrapped_msd_continuity() {
    let yaml = r#"
simulation:
  count: 0
  minGridSize: 10.0
  dT: 0.05
  maxVelocity: 20.0
  threeDimensions: false
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  size: { width: 20, height: 20, depth: 20 }
particles:
  A: { color: "ffffff", radius: 1.0, distribution: 1 }
"#;
    let cfg = parse_yaml_config(yaml).unwrap();
    let mut gpu = GpuSimulation::new_headless(&cfg, 1).unwrap();
    let oid = gpu.spawn_particle(0, [19.0, 10.0, 0.0], [5.0, 0.0, 0.0]);
    assert_eq!(oid, 0);
    gpu.step(20); // Moves +5.0 total in X -> crosses x=20 boundary!
    let snap = gpu.readback_snapshot();
    assert_eq!(snap.len(), 1);
    assert!(
        snap.positions[0][0] >= 0.0 && snap.positions[0][0] < 20.0,
        "wrapped x={}",
        snap.positions[0][0]
    );
    assert!(
        (snap.positions[0][0] - 4.0).abs() < 1e-3,
        "expected wrapped x~4.0, got {}",
        snap.positions[0][0]
    );
    assert!(
        (snap.unwrapped_positions[0][0] - 24.0).abs() < 1e-3,
        "expected unwrapped x~24.0, got {}",
        snap.unwrapped_positions[0][0]
    );
}

#[test]
fn reflect_boundary_unwrapped_positions_match_positions_and_cpu() {
    let single_yaml = r#"
simulation:
  count: 0
  minGridSize: 10.0
  dT: 0.05
  maxVelocity: 20.0
  threeDimensions: false
  boundary: reflect
  integrator: velocityVerlet
  thermostat: none
  size: { width: 20, height: 20, depth: 20 }
particles:
  A: { color: "ffffff", radius: 1.0, distribution: 1 }
"#;
    let cfg = parse_yaml_config(single_yaml).unwrap();
    let mut gpu = GpuSimulation::new_headless(&cfg, 1).unwrap();
    let oid = gpu.spawn_particle(0, [19.1, 10.0, 0.0], [5.0, 0.0, 0.0]);
    assert_eq!(oid, 0);
    gpu.step(20); // Travels +5.0 -> overshoots and reflects off x=20 wall to x=15.9
    let snap = gpu.readback_snapshot();
    assert_eq!(snap.len(), 1);
    assert!(
        (snap.positions[0][0] - 15.9).abs() < 1e-3,
        "expected reflected x~15.9, got {}",
        snap.positions[0][0]
    );
    assert!(
        snap.velocities[0][0] < 0.0,
        "expected reflected vx < 0, got {}",
        snap.velocities[0][0]
    );
    for d in 0..3 {
        assert!(
            (snap.unwrapped_positions[0][d] - snap.positions[0][d]).abs() < 1e-5,
            "Reflect unwrapped[{d}]={} != pos[{d}]={}",
            snap.unwrapped_positions[0][d],
            snap.positions[0][d]
        );
    }
    assert_eq!(snap.unwrapped_positions[0][2], 0.0);

    // Multi-particle Reflect CPU-GPU parity with wall collisions
    let parity_yaml = r#"
simulation:
  count: 16
  minGridSize: 10.0
  dT: 0.02
  maxVelocity: 25.0
  maxForce: 5000.0
  threeDimensions: false
  boundary: reflect
  integrator: velocityVerlet
  thermostat: none
  initTemperature: 6.0
  size: { width: 20, height: 20, depth: 20 }
particles:
  A: { color: "38bdf8", radius: 0.8, distribution: 1 }
interactions:
  gravity:
    A: { fx: 15.0, fy: -10.0, fz: 0.0 }
"#;
    let pcfg = parse_yaml_config(parity_yaml).unwrap();
    let mut cpu = CpuSimulation::new(&pcfg, 42);
    let mut gpu = GpuSimulation::new_headless(&pcfg, 42).unwrap();
    cpu.step(60);
    gpu.step(60);

    let cpu_snap = cpu.snapshot();
    let gpu_snap = gpu.readback_snapshot();
    assert_eq!(cpu_snap.len(), gpu_snap.len());

    let mut cpu_by_orig = vec![0usize; cpu_snap.len()];
    for (idx, &oid) in cpu_snap.orig_ids.iter().enumerate() {
        cpu_by_orig[oid as usize] = idx;
    }

    for g_idx in 0..gpu_snap.len() {
        let oid = gpu_snap.orig_ids[g_idx] as usize;
        let c_idx = cpu_by_orig[oid];
        for d in 0..3 {
            assert!(
                (gpu_snap.unwrapped_positions[g_idx][d] - gpu_snap.positions[g_idx][d]).abs()
                    < 1e-5,
                "GPU Reflect unwrapped != pos at orig_id {oid} axis {d}: unwrapped={} pos={}",
                gpu_snap.unwrapped_positions[g_idx][d],
                gpu_snap.positions[g_idx][d]
            );
            assert!(
                (gpu_snap.unwrapped_positions[g_idx][d] - cpu_snap.unwrapped_positions[c_idx][d])
                    .abs()
                    < 5e-3,
                "Reflect unwrapped CPU-GPU mismatch at orig_id {oid} axis {d}: cpu={} gpu={}",
                cpu_snap.unwrapped_positions[c_idx][d],
                gpu_snap.unwrapped_positions[g_idx][d]
            );
        }
        assert_eq!(gpu_snap.unwrapped_positions[g_idx][2], 0.0);
    }
}

#[test]
fn soft_wall_boundary_unwrapped_positions_match_positions_and_cpu() {
    let single_yaml = r#"
simulation:
  count: 0
  minGridSize: 10.0
  dT: 0.05
  maxVelocity: 25.0
  threeDimensions: false
  boundary: softWall
  wallSigma: 0.5
  wallEpsilon: 0.0
  integrator: velocityVerlet
  thermostat: none
  size: { width: 20, height: 20, depth: 20 }
particles:
  A: { color: "ffffff", radius: 1.0, distribution: 1 }
"#;
    let cfg = parse_yaml_config(single_yaml).unwrap();
    let mut gpu = GpuSimulation::new_headless(&cfg, 1).unwrap();
    let oid = gpu.spawn_particle(0, [19.0, 10.0, 0.0], [10.0, 0.0, 0.0]);
    assert_eq!(oid, 0);
    gpu.step(20); // High velocity drives particle past x=20 -> clamped at box bound
    let snap = gpu.readback_snapshot();
    assert_eq!(snap.len(), 1);
    assert!(
        snap.positions[0][0] >= 19.99 && snap.positions[0][0] < 20.0,
        "expected clamped x near 20.0, got {}",
        snap.positions[0][0]
    );
    for d in 0..3 {
        assert!(
            (snap.unwrapped_positions[0][d] - snap.positions[0][d]).abs() < 1e-5,
            "SoftWall unwrapped[{d}]={} != pos[{d}]={}",
            snap.unwrapped_positions[0][d],
            snap.positions[0][d]
        );
    }
    assert_eq!(snap.unwrapped_positions[0][2], 0.0);

    // Multi-particle SoftWall CPU-GPU parity with high velocity pushing into clamping bounds
    let parity_yaml = r#"
simulation:
  count: 16
  minGridSize: 10.0
  dT: 0.02
  maxVelocity: 25.0
  maxForce: 5000.0
  threeDimensions: false
  boundary: softWall
  wallSigma: 0.5
  wallEpsilon: 0.0
  integrator: velocityVerlet
  thermostat: none
  initTemperature: 4.0
  size: { width: 20, height: 20, depth: 20 }
particles:
  A: { color: "38bdf8", radius: 0.8, distribution: 1 }
interactions:
  gravity:
    A: { fx: 30.0, fy: 0.0, fz: 0.0 }
"#;
    let pcfg = parse_yaml_config(parity_yaml).unwrap();
    let mut cpu = CpuSimulation::new(&pcfg, 99);
    let mut gpu = GpuSimulation::new_headless(&pcfg, 99).unwrap();
    cpu.step(50);
    gpu.step(50);

    let cpu_snap = cpu.snapshot();
    let gpu_snap = gpu.readback_snapshot();
    assert_eq!(cpu_snap.len(), gpu_snap.len());

    let mut cpu_by_orig = vec![0usize; cpu_snap.len()];
    for (idx, &oid) in cpu_snap.orig_ids.iter().enumerate() {
        cpu_by_orig[oid as usize] = idx;
    }

    for g_idx in 0..gpu_snap.len() {
        let oid = gpu_snap.orig_ids[g_idx] as usize;
        let c_idx = cpu_by_orig[oid];
        for d in 0..3 {
            assert!(
                (gpu_snap.unwrapped_positions[g_idx][d] - gpu_snap.positions[g_idx][d]).abs()
                    < 1e-5,
                "GPU SoftWall unwrapped != pos at orig_id {oid} axis {d}: unwrapped={} pos={}",
                gpu_snap.unwrapped_positions[g_idx][d],
                gpu_snap.positions[g_idx][d]
            );
            assert!(
                (gpu_snap.unwrapped_positions[g_idx][d] - cpu_snap.unwrapped_positions[c_idx][d])
                    .abs()
                    < 5e-3,
                "SoftWall unwrapped CPU-GPU mismatch at orig_id {oid} axis {d}: cpu={} gpu={}",
                cpu_snap.unwrapped_positions[c_idx][d],
                gpu_snap.unwrapped_positions[g_idx][d]
            );
        }
        assert_eq!(gpu_snap.unwrapped_positions[g_idx][2], 0.0);
    }
}

#[test]
fn reactions_and_metadata_uploads_work() {
    let yaml = find_preset("09_catalytic_reaction").unwrap().yaml;
    let cfg = parse_yaml_config(yaml).unwrap();
    let mut gpu = GpuSimulation::new_headless(&cfg, 17).unwrap();
    let initial_a = gpu
        .readback_snapshot()
        .types
        .iter()
        .filter(|&&t| t == 0)
        .count();
    gpu.step(100);
    let snap = gpu.readback_snapshot();
    let final_b = snap.types.iter().filter(|&&t| t == 1).count();
    assert!(
        initial_a > 0 && final_b > 0,
        "Expected catalytic reactions A+C->B+C to produce species B (initial_a={initial_a}, final_b={final_b})"
    );

    // Upload cluster IDs & order parameters indexed by orig_id
    let n = snap.len();
    let clusters: Vec<i32> = (0..n).map(|i| if i % 2 == 0 { 3 } else { -1 }).collect();
    let orders: Vec<f32> = (0..n).map(|i| i as f32 / n as f32).collect();
    gpu.upload_clusters(&clusters);
    gpu.upload_order_params(&orders);
    let snap2 = gpu.readback_snapshot();
    let cids = snap2.cluster_ids.expect("cluster_ids populated");
    assert_eq!(cids[0], 3);
    assert_eq!(cids[1], u32::MAX);

    // Live overrides + brush
    let mut ov = RuntimeOverrides::default();
    ov.sim.boundary = Some(BoundaryMode::SoftWall);
    ov.sim.integrator = Some(IntegratorMode::Langevin);
    ov.sim.thermostat = Some(ThermostatMode::Langevin);
    gpu.update_overrides(&ov);
    gpu.set_brush(BrushState {
        mode: BrushMode::Attract,
        position: [70.0, 70.0, 0.0],
        direction: [0.0, 0.0, 1.0],
        radius: 25.0,
        strength: 4.0,
    });
    gpu.step(10);
}

#[test]
fn headless_render_to_png_produces_valid_non_black_image() {
    let yaml = find_preset("03_water_hexagonal_ice").unwrap().yaml;
    let cfg = parse_yaml_config(yaml).unwrap();
    let mut gpu = GpuSimulation::new_headless(&cfg, 42).unwrap();
    gpu.step(150);

    let mut renderer = SceneRenderer::new(gpu.device(), wgpu::TextureFormat::Rgba8Unorm);
    let box_arr = cfg
        .simulation
        .size
        .as_array(cfg.simulation.three_dimensions);
    let mut cam = Camera3D::for_box(box_arr, cfg.simulation.three_dimensions);
    cam.apply_preset(CameraPreset::Iso, box_arr, true);

    let out_path: PathBuf = std::env::temp_dir().join("hive_gpu_test_water.png");
    let _ = std::fs::remove_file(&out_path);

    let visual = VisualOptions {
        color_mode: ColorMode::Type,
        colormap: Colormap::Inferno,
        show_bonds: true,
        show_box: true,
        show_grid: true,
        show_hidden_sites: true,
        show_trails: true,
        trail_length: 8,
        selected_orig_id: Some(0),
        brush_preview: Some(BrushPreview {
            active: true,
            mode: BrushMode::Attract,
            position: [24.0, 24.0, 24.0],
            radius: 10.0,
            strength: 2.0,
        }),
        ..Default::default()
    };

    renderer
        .render_to_png(&mut gpu, &cam, &visual, 640, 480, &out_path)
        .expect("render_to_png");

    let img = image::open(&out_path).expect("valid PNG").to_rgba8();
    assert_eq!(img.width(), 640);
    assert_eq!(img.height(), 480);

    // Verify rendered pixels differ meaningfully from background
    let bg = visual.background_color;
    let bg_r = (bg[0] * 255.0) as i32;
    let bg_g = (bg[1] * 255.0) as i32;
    let bg_b = (bg[2] * 255.0) as i32;
    let mut non_bg_pixels = 0usize;
    let mut bright_pixels = 0usize;
    for p in img.pixels() {
        let diff =
            (p[0] as i32 - bg_r).abs() + (p[1] as i32 - bg_g).abs() + (p[2] as i32 - bg_b).abs();
        if diff > 30 {
            non_bg_pixels += 1;
        }
        if p[0] > 120 || p[1] > 120 || p[2] > 120 {
            bright_pixels += 1;
        }
    }
    assert!(
        non_bg_pixels > 5_000 && bright_pixels > 500,
        "Rendered PNG appears blank/dark (non_bg={non_bg_pixels}, bright={bright_pixels})"
    );

    // Exercise all 7 color modes and all 6 colormaps in ortho + perspective
    let snap = gpu.readback_snapshot();
    let order: Vec<f32> = vec![0.75; snap.len()];
    let clusters: Vec<i32> = (0..snap.len()).map(|i| (i % 5) as i32).collect();
    gpu.upload_order_params(&order);
    gpu.upload_clusters(&clusters);

    let dev = gpu.device().clone();
    let q = gpu.queue().clone();
    for (idx, &cmode) in ColorMode::ALL.iter().enumerate() {
        let cmap = Colormap::ALL[idx % Colormap::ALL.len()];
        let v = VisualOptions {
            color_mode: cmode,
            colormap: cmap,
            show_bonds: idx % 2 == 0,
            ..Default::default()
        };
        cam.orthographic = idx % 2 == 1;
        let mut enc = dev.create_command_encoder(&Default::default());
        renderer.render_to_offscreen(&dev, &q, &mut enc, &mut gpu, &cam, &v, 320, 240);
        q.submit(Some(enc.finish()));
    }
    let _ = gpu.device().poll(wgpu::PollType::wait_indefinitely());

    let _ = std::fs::remove_file(&out_path);
}

#[test]
fn cpu_gpu_cell_binning_parity_non_cubic_periodic_boxes() {
    use hive_core::{AuxParticleGpu, ParticleGpu, SimUniformsGpu, SimulationConfig};
    use wgpu::util::DeviceExt;

    // Borrow headless device/queue from a minimal GpuSimulation
    let base_cfg = SimulationConfig::default();
    let gpu = GpuSimulation::new_headless(&base_cfg, 1).expect("GPU headless init");
    let device = gpu.device().clone();
    let queue = gpu.queue().clone();

    let shader_src = include_str!("../src/shaders/spatial_hash.wgsl");
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("spatial_hash_parity_test"),
        source: wgpu::ShaderSource::Wgsl(shader_src.into()),
    });
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("spatial_hash_parity_bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 6,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 7,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("spatial_hash_parity_pl"),
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });
    let make_pipe = |entry: &str| {
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry),
            layout: Some(&pl),
            module: &module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            cache: None,
        })
    };
    let pipe_zero = make_pipe("zero_cells");
    let pipe_count = make_pipe("count_cells");
    let pipe_scatter = make_pipe("scatter_particles");

    let cases: &[([f32; 3], f32, bool)] = &[
        ([160.0, 113.0, 1.0], 12.0, false),
        ([24.0, 29.0, 33.0], 4.5, true),
        ([37.3, 19.7, 51.1], 6.4, true),
    ];

    for &(dims, min_grid, is_3d) in cases {
        let mut cfg = SimulationConfig::default();
        cfg.simulation.three_dimensions = is_3d;
        cfg.simulation.boundary = BoundaryMode::Periodic;
        cfg.simulation.size.width = dims[0];
        cfg.simulation.size.height = dims[1];
        cfg.simulation.size.depth = dims[2];
        cfg.simulation.min_grid_size = min_grid;

        let (cell_size, cells) = cfg.effective_grid();
        let total_cells = (cells[0] * cells[1] * cells[2]) as usize;

        let axis_samples = |len: f32, cw: f32, n: u32| -> Vec<f32> {
            let mut v = vec![
                -1e-3,
                -1e-7,
                0.0,
                1e-4,
                cw - 1e-3,
                cw + 1e-3,
                len - cw - 1e-3,
                len - cw + 1e-3,
                len - 1e-3,
                len - 1e-5,
                len,
                len + 1e-3,
            ];
            if n >= 2 {
                v.push((n - 1) as f32 * cw - 5e-4);
                v.push((n - 1) as f32 * cw + 5e-4);
            }
            v
        };
        let xs = axis_samples(dims[0], cell_size[0], cells[0]);
        let ys = axis_samples(dims[1], cell_size[1], cells[1]);
        let zs = if is_3d {
            axis_samples(dims[2], cell_size[2], cells[2])
        } else {
            vec![0.0]
        };

        let mut test_coords = Vec::new();
        for (ix, &x) in xs.iter().enumerate() {
            for (iy, &y) in ys.iter().enumerate() {
                let z = zs[(ix + iy) % zs.len()];
                test_coords.push([x, y, z]);
            }
        }
        if is_3d {
            for &z in &zs {
                test_coords.push([xs[0], ys[0], z]);
                test_coords.push([dims[0] - 1e-3, dims[1] - 1e-3, z]);
            }
        }

        cfg.simulation.count = test_coords.len() as u32;
        let uniforms: SimUniformsGpu = cfg.to_gpu_uniforms(0, 0);
        let n_particles = test_coords.len();
        let particles_src: Vec<ParticleGpu> = test_coords
            .iter()
            .enumerate()
            .map(|(i, &p)| ParticleGpu {
                pos_radius: [p[0], p[1], p[2], 1.0],
                vel_inv_mass: [0.0, 0.0, 0.0, 1.0],
                force_pot: [0.0; 4],
                meta: [0, i as u32, u32::MAX, 0],
            })
            .collect();
        let aux_src = vec![AuxParticleGpu::default(); n_particles];

        let u_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let p_src_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&particles_src),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let a_src_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&aux_src),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let cell_counts_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (total_cells * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let cell_offsets_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (total_cells * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cell_cursor_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (total_cells * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let p_dst_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (n_particles * std::mem::size_of::<ParticleGpu>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let a_dst_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (n_particles * std::mem::size_of::<AuxParticleGpu>()) as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });

        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: u_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: p_src_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: a_src_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: cell_counts_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: cell_offsets_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: cell_cursor_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: p_dst_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: a_dst_buf.as_entire_binding(),
                },
            ],
        });

        let counts_read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (total_cells * 4) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // 1) zero_cells + count_cells
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &bg, &[]);
            pass.set_pipeline(&pipe_zero);
            pass.dispatch_workgroups((total_cells as u32).div_ceil(64), 1, 1);
            pass.set_pipeline(&pipe_count);
            pass.dispatch_workgroups((n_particles as u32).div_ceil(64), 1, 1);
        }
        enc.copy_buffer_to_buffer(
            &cell_counts_buf,
            0,
            &counts_read,
            0,
            (total_cells * 4) as u64,
        );
        queue.submit(Some(enc.finish()));
        let slice = counts_read.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().unwrap().unwrap();
        let counts: Vec<u32> = bytemuck::cast_slice(&slice.get_mapped_range().unwrap()).to_vec();
        counts_read.unmap();

        let mut offsets = vec![0u32; total_cells];
        let mut running = 0u32;
        for c in 0..total_cells {
            offsets[c] = running;
            running += counts[c];
        }
        assert_eq!(running as usize, n_particles);
        queue.write_buffer(&cell_offsets_buf, 0, bytemuck::cast_slice(&offsets));

        // 2) scatter_particles
        let p_dst_read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (n_particles * std::mem::size_of::<ParticleGpu>()) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc2 = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc2.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &bg, &[]);
            pass.set_pipeline(&pipe_scatter);
            pass.dispatch_workgroups((n_particles as u32).div_ceil(64), 1, 1);
        }
        enc2.copy_buffer_to_buffer(
            &p_dst_buf,
            0,
            &p_dst_read,
            0,
            (n_particles * std::mem::size_of::<ParticleGpu>()) as u64,
        );
        queue.submit(Some(enc2.finish()));
        let p_slice = p_dst_read.slice(..);
        let (tx2, rx2) = std::sync::mpsc::channel();
        p_slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx2.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx2.recv().unwrap().unwrap();
        let scattered: Vec<ParticleGpu> =
            bytemuck::cast_slice(&p_slice.get_mapped_range().unwrap()).to_vec();
        p_dst_read.unmap();

        let mut gpu_cell_of = vec![usize::MAX; n_particles];
        for c in 0..total_cells {
            let start = offsets[c] as usize;
            let end = start + counts[c] as usize;
            for p in &scattered[start..end] {
                gpu_cell_of[p.meta[1] as usize] = c;
            }
        }

        for (i, &pos) in test_coords.iter().enumerate() {
            let cpu_cid = cfg.cell_index_for_pos(pos);
            let gpu_cid = gpu_cell_of[i];
            assert_eq!(
                cpu_cid, gpu_cid,
                "CPU/GPU cell binning mismatch for box={dims:?} is_3d={is_3d} pos={pos:?}: cpu={cpu_cid} gpu={gpu_cid}"
            );
        }
    }
}

#[test]
fn gpu_vs_cpu_parity_non_divisible_periodic_2d_and_3d() {
    // Non-divisible 2D Morse periodic box (matches 01_morse_liquids geometry 160x160 / minGridSize=12.0)
    let morse_2d_yaml = r#"
simulation:
  count: 96
  minGridSize: 12.0
  dT: 0.002
  maxVelocity: 20.0
  maxForce: 5000.0
  threeDimensions: false
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  initTemperature: 0.8
  size: { width: 160, height: 160, depth: 160 }
particles:
  A: { color: "38bdf8", radius: 1.35, distribution: 1 }
interactions:
  morse:
    A-A: { De: 1.5, a: 0.5, re: 3.5 }
"#;
    compare_gpu_vs_cpu_parity(morse_2d_yaml, 25, 101, 5e-3, 5e-3);

    // Non-divisible 3D Stillinger-Weber periodic box (matches 06_stillinger_weber_3d geometry 24^3 / minGridSize=4.5)
    let sw_3d_yaml = r#"
simulation:
  count: 48
  minGridSize: 4.5
  dT: 0.001
  maxVelocity: 20.0
  maxForce: 15000.0
  threeDimensions: true
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  initTemperature: 0.5
  size: { width: 24, height: 29, depth: 33 }
particles:
  Si: { color: "f59e0b", radius: 0.9, distribution: 1 }
interactions:
  stillinger_weber:
    Si-Si-Si:
      epsilon: 2.168
      sigma: 2.0951
      a: 1.80
      A: 7.049556
      B: 0.6022246
      p: 4.0
      q: 0.0
      lambda: 21.0
      gamma: 1.20
      cosTheta0: -0.3333333
"#;
    compare_gpu_vs_cpu_parity(sw_3d_yaml, 20, 202, 5e-3, 5e-3);
}

#[test]
fn periodic_boundary_cell_forces_and_tersoff_local_counts() {
    // 1) Pairwise LJ across cell (0,0,0) and cell (n-1,n-1,n-1) in 3D
    let lj_yaml = r#"
simulation:
  count: 0
  minGridSize: 8.0
  dT: 0.0001
  maxVelocity: 50.0
  maxForce: 50000.0
  threeDimensions: true
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  size: { width: 40, height: 40, depth: 40 }
particles:
  A: { color: "38bdf8", radius: 1.0, distribution: 1 }
interactions:
  lennardJones:
    A-A: { sigma: 2.0, epsilon: 1.0 }
"#;
    let lj_cfg = parse_yaml_config(lj_yaml).unwrap();
    let mut lj_gpu = GpuSimulation::new_headless(&lj_cfg, 1).unwrap();
    lj_gpu.spawn_particle(0, [0.5, 0.5, 0.5], [0.0, 0.0, 0.0]);
    lj_gpu.spawn_particle(0, [39.5, 39.5, 39.5], [0.0, 0.0, 0.0]);
    lj_gpu.step(1);
    let lj_snap = lj_gpu.readback_snapshot();
    assert_eq!(lj_snap.len(), 2);
    for d in 0..3 {
        let f0 = lj_snap.forces[0][d];
        let f1 = lj_snap.forces[1][d];
        assert!(
            f0 > 1.0,
            "Expected repulsive force across cell 0 / cell n-1 on axis {d}, got f0={f0}"
        );
        assert!(
            (f0 + f1).abs() < 1e-3 * f0.abs().max(1.0),
            "Expected Newton's 3rd law symmetry on axis {d}: f0={f0}, f1={f1}"
        );
    }

    // 2) Small periodic grid edge case: nx = 2, ny = 1, nz = 1
    let small_grid_yaml = r#"
simulation:
  count: 0
  minGridSize: 8.0
  dT: 0.0001
  maxVelocity: 50.0
  maxForce: 50000.0
  threeDimensions: true
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  size: { width: 16, height: 8, depth: 8 }
particles:
  A: { color: "38bdf8", radius: 1.0, distribution: 1 }
interactions:
  lennardJones:
    A-A: { sigma: 2.0, epsilon: 1.0 }
"#;
    let sg_cfg = parse_yaml_config(small_grid_yaml).unwrap();
    let mut sg_gpu = GpuSimulation::new_headless(&sg_cfg, 2).unwrap();
    sg_gpu.spawn_particle(0, [0.5, 4.0, 4.0], [0.0, 0.0, 0.0]);
    sg_gpu.spawn_particle(0, [15.5, 4.0, 4.0], [0.0, 0.0, 0.0]);
    sg_gpu.step(1);
    let sg_snap = sg_gpu.readback_snapshot();
    assert!(
        sg_snap.forces[0][0] > 1.0,
        "Expected repulsive x-force on small periodic grid (nx=2, ny=1, nz=1), got {}",
        sg_snap.forces[0][0]
    );
    assert!(
        (sg_snap.forces[0][0] + sg_snap.forces[1][0]).abs() < 1e-2,
        "Expected equal and opposite x-forces: f0={}, f1={}",
        sg_snap.forces[0][0],
        sg_snap.forces[1][0]
    );

    // 3) Stillinger-Weber 3-body apex/arm loops across cell 0 and cell n-1
    let sw_yaml = r#"
simulation:
  count: 0
  minGridSize: 5.0
  dT: 0.0001
  maxVelocity: 20.0
  maxForce: 50000.0
  threeDimensions: true
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  size: { width: 20, height: 20, depth: 20 }
particles:
  Si: { color: "f59e0b", radius: 0.95, distribution: 1 }
interactions:
  stillinger_weber:
    Si-Si-Si:
      epsilon: 2.168
      sigma: 2.0951
      a: 1.80
      A: 7.049556
      B: 0.6022246
      p: 4.0
      q: 0.0
      lambda: 21.0
      gamma: 1.20
      cosTheta0: -0.3333333
"#;
    let sw_cfg = parse_yaml_config(sw_yaml).unwrap();
    let mut sw_gpu = GpuSimulation::new_headless(&sw_cfg, 3).unwrap();
    sw_gpu.spawn_particle(0, [0.5, 0.5, 0.5], [0.0, 0.0, 0.0]);
    sw_gpu.spawn_particle(0, [18.8, 0.5, 0.5], [0.0, 0.0, 0.0]);
    sw_gpu.spawn_particle(0, [0.5, 18.8, 0.5], [0.0, 0.0, 0.0]);
    sw_gpu.step(1);
    let sw_snap = sw_gpu.readback_snapshot();
    assert_eq!(sw_snap.len(), 3);
    for d in 0..3 {
        let sum_f = sw_snap.forces[0][d] + sw_snap.forces[1][d] + sw_snap.forces[2][d];
        let scale = sw_snap.forces[0][d]
            .abs()
            .max(sw_snap.forces[1][d].abs())
            .max(sw_snap.forces[2][d].abs())
            .max(1.0);
        assert!(
            sum_f.abs() < 1e-3 * scale,
            "SW net force on axis {d} should cancel across periodic boundary: {:?}, sum={sum_f}",
            sw_snap.forces
        );
    }
    assert!(
        sw_snap.forces[0][0].abs() > 0.1 && sw_snap.forces[0][1].abs() > 0.1,
        "SW apex in cell 0 should feel non-zero forces from arms in cell n-1: {:?}",
        sw_snap.forces[0]
    );

    // 4) Tersoff local_count across cell 0 and cell n-1
    let tersoff_yaml = r#"
simulation:
  count: 0
  minGridSize: 6.0
  dT: 0.0001
  maxVelocity: 20.0
  maxForce: 50000.0
  threeDimensions: false
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  cutoffR: 3.0
  cutoffD: 0.2
  size: { width: 30, height: 30, depth: 30 }
particles:
  Si: { color: "38bdf8", radius: 1.1, distribution: 1 }
interactions:
  tersoff_simple:
    Si-Si: { beta: 0.33675, n: 22.956, A: 3264.7, B: 95.373, lambda1: 3.2394, lambda2: 1.3258 }
"#;
    let tersoff_cfg = parse_yaml_config(tersoff_yaml).unwrap();
    let mut tersoff_gpu = GpuSimulation::new_headless(&tersoff_cfg, 4).unwrap();
    tersoff_gpu.spawn_particle(0, [0.5, 0.5, 0.0], [0.0, 0.0, 0.0]);
    tersoff_gpu.spawn_particle(0, [29.5, 29.5, 0.0], [0.0, 0.0, 0.0]);
    tersoff_gpu.step(1);
    let t_snap = tersoff_gpu.readback_snapshot();
    assert!(
        (t_snap.local_counts[0] - 1.0).abs() < 1e-4 && (t_snap.local_counts[1] - 1.0).abs() < 1e-4,
        "Expected symmetric Tersoff local_counts ~1.0 across cell 0 and cell n-1, got {:?}",
        t_snap.local_counts
    );
    for d in 0..2 {
        assert!(
            (t_snap.forces[0][d] + t_snap.forces[1][d]).abs()
                < 1e-3 * t_snap.forces[0][d].abs().max(1.0),
            "Expected symmetric Tersoff forces on axis {d}: f0={}, f1={}",
            t_snap.forces[0][d],
            t_snap.forces[1][d]
        );
    }
}

#[test]
fn periodic_boundary_cell_reactions_and_bond_extraction() {
    // 1) Pair reaction across cell (0,0) and cell (n-1,n-1):
    // Particle 0 (A) is sorted into cell 0 (index 0) and particle 1 (C) into cell n-1 (index 1).
    // Because reactions.wgsl enforces j > id, only cell 0 wrapping to cell n-1 can trigger A+C->B+C.
    let rxn_yaml = r#"
simulation:
  count: 0
  minGridSize: 6.0
  dT: 0.0001
  maxVelocity: 20.0
  maxForce: 5000.0
  threeDimensions: false
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  conversionRate: 1
  size: { width: 30, height: 30, depth: 30 }
particles:
  A: { color: "ff4444", radius: 1.0, distribution: 1 }
  B: { color: "44ff44", radius: 1.0, distribution: 1 }
  C: { color: "4444ff", radius: 1.0, distribution: 1 }
reactions:
  - reactants: ["A", "C"]
    products: ["B", "C"]
    cutoff: 3.0
    probability: 1.0
    energy_barrier: 0.0
"#;
    let rxn_cfg = parse_yaml_config(rxn_yaml).unwrap();
    let mut rxn_gpu = GpuSimulation::new_headless(&rxn_cfg, 10).unwrap();
    rxn_gpu.spawn_particle(0, [0.5, 0.5, 0.0], [0.0, 0.0, 0.0]);
    rxn_gpu.spawn_particle(2, [29.5, 29.5, 0.0], [0.0, 0.0, 0.0]);
    rxn_gpu.step(1);
    let rxn_snap = rxn_gpu.readback_snapshot();
    assert_eq!(
        rxn_snap.types,
        vec![1, 2],
        "Expected A in cell 0 to react with C in cell n-1 to produce B"
    );

    // 2) Bond extraction + Neighbors local_count with particles in cell 0 and cell n-1
    let bond_yaml = r#"
simulation:
  count: 0
  minGridSize: 6.0
  dT: 0.0001
  maxVelocity: 20.0
  maxForce: 5000.0
  threeDimensions: false
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  cutoffR: 3.0
  cutoffD: 0.2
  size: { width: 30, height: 30, depth: 30 }
particles:
  A: { color: "38bdf8", radius: 1.0, distribution: 1 }
bond_rules:
  - pair: "A-A"
    cutoff: 3.0
    style: solid
"#;
    let bond_cfg = parse_yaml_config(bond_yaml).unwrap();
    let mut bond_gpu = GpuSimulation::new_headless(&bond_cfg, 11).unwrap();
    bond_gpu.spawn_particle(0, [1.0, 1.0, 0.0], [0.0, 0.0, 0.0]);
    bond_gpu.spawn_particle(0, [2.5, 1.0, 0.0], [0.0, 0.0, 0.0]);
    bond_gpu.spawn_particle(0, [29.5, 1.0, 0.0], [0.0, 0.0, 0.0]);

    let mut renderer = SceneRenderer::new(bond_gpu.device(), wgpu::TextureFormat::Rgba8Unorm);
    let box_arr = bond_cfg.simulation.size.as_array(false);
    let cam = Camera3D::for_box(box_arr, false);
    let visual = VisualOptions {
        color_mode: ColorMode::Neighbors,
        show_bonds: true,
        ..Default::default()
    };
    let dev = bond_gpu.device().clone();
    let q = bond_gpu.queue().clone();
    let mut enc = dev.create_command_encoder(&Default::default());
    renderer.render_to_offscreen(&dev, &q, &mut enc, &mut bond_gpu, &cam, &visual, 160, 120);
    q.submit(Some(enc.finish()));
    let _ = bond_gpu.device().poll(wgpu::PollType::wait_indefinitely());

    let bond_snap = bond_gpu.readback_snapshot();
    assert!(
        (bond_snap.local_counts[0] - 2.0).abs() < 1e-4,
        "Particle 0 in cell 0 should count both cell 0 neighbor and cell n-1 neighbor, got {}",
        bond_snap.local_counts[0]
    );
}
