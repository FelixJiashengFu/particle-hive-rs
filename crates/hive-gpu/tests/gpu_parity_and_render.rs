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
fn ensure_local_count_populates_neighbors_for_pure_lennard_jones() {
    let yaml = r#"
simulation:
  count: 48
  minGridSize: 8.0
  dT: 0.002
  threeDimensions: false
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  size: { width: 16, height: 16, depth: 16 }
particles:
  A: { color: "38bdf8", radius: 1.0, distribution: 1 }
interactions:
  lennardJones:
    A-A: { sigma: 2.0, epsilon: 1.0 }
"#;
    let cfg = parse_yaml_config(yaml).expect("valid LJ yaml");
    assert!(
        !cfg.requires_local_count(),
        "pure Lennard-Jones should not require local_count during physics steps"
    );

    let mut gpu = GpuSimulation::new_headless(&cfg, 7).expect("GPU headless init");
    let before = gpu.readback_snapshot();
    assert!(
        before.local_counts.iter().all(|&c| c == 0.0),
        "before ensure_local_count, pure LJ local_counts should remain 0.0"
    );

    gpu.ensure_local_count();
    let after = gpu.readback_snapshot();
    assert!(
        after
            .local_counts
            .iter()
            .all(|&c| c.is_finite() && c >= 0.0),
        "all local_counts must be finite and non-negative"
    );
    assert!(
        after.local_counts.iter().any(|&c| c > 0.0),
        "ensure_local_count should populate non-zero neighbour counts for packed LJ particles"
    );

    // Calling again while fresh should be a no-op and preserve counts.
    gpu.ensure_local_count();
    let again = gpu.readback_snapshot();
    assert_eq!(after.local_counts, again.local_counts);

    // Spawning a particle while paused sets grid_dirty = true and local_count_fresh = false.
    let anchor = after.positions[0];
    gpu.spawn_particle(0, [anchor[0] + 0.8, anchor[1], 0.0], [0.0, 0.0, 0.0]);
    gpu.ensure_local_count();
    let spawned = gpu.readback_snapshot();
    assert_eq!(spawned.len(), 49);
    assert!(
        spawned
            .local_counts
            .iter()
            .all(|&c| c.is_finite() && c >= 0.0),
        "spawned snapshot local_counts must be finite"
    );
    assert!(
        spawned.local_counts.last().copied().unwrap_or(0.0) > 0.0,
        "newly spawned particle near an existing particle should have non-zero neighbour count"
    );

    // Empty simulation must safely skip ensure_local_count without invalid workgroups.
    let mut empty_cfg = cfg;
    empty_cfg.simulation.count = 0;
    let mut empty_gpu = GpuSimulation::new_headless(&empty_cfg, 7).expect("empty GPU init");
    empty_gpu.ensure_local_count();
    assert_eq!(empty_gpu.readback_snapshot().len(), 0);
}
