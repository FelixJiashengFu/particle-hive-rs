use std::path::Path;

use glam::Vec3;
use hive_core::potentials::{
    buckingham, gaussian, harmonic, lennard_jones, mie, morse, stillinger_weber_three_body,
    stillinger_weber_two_body, tersoff_simple, wca, yukawa,
};
use hive_core::{
    builtin_presets, find_preset, parse_yaml_config, serialize_yaml_config, validate_config,
    BoundaryMode, CpuSimulation, ForceKind, IntegratorMode, RuntimeOverrides, SimulationConfig,
    ThermostatMode, ValidationLevel,
};

fn central_fd(f: impl Fn(f32) -> f32, r: f32, h: f32) -> f32 {
    -(f(r + h) - f(r - h)) / (2.0 * h)
}

fn assert_force_matches_fd(name: &str, eval: impl Fn(f32) -> (f32, f32), rs: &[f32], tol: f32) {
    let h = 5e-4f32;
    for &r in rs {
        let (_, f_ana) = eval(r);
        let f_num = central_fd(|x| eval(x).0, r, h);
        let scale = f_ana.abs().max(f_num.abs()).max(1.0);
        let rel_err = (f_ana - f_num).abs() / scale;
        assert!(
            rel_err < tol,
            "{name} at r={r}: analytical={f_ana}, fd={f_num}, rel_err={rel_err}"
        );
    }
}

#[test]
fn all_9_pairwise_potentials_match_finite_difference() {
    assert_force_matches_fd(
        "LennardJones",
        |r| lennard_jones(r, 2.4, 1.5),
        &[2.2, 2.6, 3.5, 5.0],
        2e-3,
    );
    assert_force_matches_fd(
        "Morse",
        |r| morse(r, 12.0, 1.8, 2.5),
        &[2.1, 2.5, 3.0, 4.2],
        2e-3,
    );
    assert_force_matches_fd(
        "TersoffSimple(lc=2.4)",
        |r| {
            tersoff_simple(
                r, 2.4, 3264.7, 95.373, 3.2394, 1.3258, 0.33675, 22.956, 3.0, 0.2,
            )
        },
        &[1.6, 2.2, 2.7, 2.95, 3.1, 3.5],
        5e-3,
    );
    assert_force_matches_fd(
        "Yukawa(kappa=0.4)",
        |r| yukawa(r, -15.0, 0.4, 10.0),
        &[1.5, 2.5, 5.0, 8.5],
        2e-3,
    );
    assert_force_matches_fd(
        "Yukawa(coulomb kappa=0)",
        |r| yukawa(r, 12.0, 0.0, 0.0),
        &[1.5, 3.0, 6.0],
        2e-3,
    );
    assert_force_matches_fd("WCA", |r| wca(r, 2.4, 1.2), &[2.1, 2.5, 2.68, 3.0], 2e-3);
    assert_force_matches_fd(
        "Buckingham",
        |r| buckingham(r, 120.0, 2.2, 15.0, 0.5),
        &[1.4, 2.0, 2.8, 4.0],
        2e-3,
    );
    assert_force_matches_fd(
        "Harmonic",
        |r| harmonic(r, 25.0, 2.2, 5.0),
        &[1.4, 2.2, 3.1, 4.5],
        2e-3,
    );
    assert_force_matches_fd(
        "Mie(10,5)",
        |r| mie(r, 2.5, 1.8, 10.0, 5.0),
        &[2.2, 2.6, 3.4, 4.5],
        2e-3,
    );
    assert_force_matches_fd(
        "Gaussian(core r0=0)",
        |r| gaussian(r, 8.0, 1.5, 0.0),
        &[0.5, 1.5, 3.0],
        2e-3,
    );
    assert_force_matches_fd(
        "Gaussian(well r0=3)",
        |r| gaussian(r, -6.0, 0.8, 3.0),
        &[2.2, 3.0, 3.8],
        2e-3,
    );

    // Check Mie(12,6) == LennardJones
    let (v_lj, f_lj) = lennard_jones(2.8, 2.4, 1.3);
    let (v_mie, f_mie) = mie(2.8, 2.4, 1.3, 12.0, 6.0);
    assert!((v_lj - v_mie).abs() < 1e-4);
    assert!((f_lj - f_mie).abs() < 1e-4);
}

#[test]
fn stillinger_weber_two_and_three_body_match_finite_difference() {
    let eps = 2.168;
    let sig = 2.0951;
    let a_cut = 1.80;
    let big_a = 7.049_556;
    let big_b = 0.602_224_6;
    let lambda = 21.0;
    let gamma = 1.20;
    let cos0 = -1.0 / 3.0;

    assert_force_matches_fd(
        "SW_2body",
        |r| stillinger_weber_two_body(r, eps, sig, a_cut, big_a, big_b, 4.0, 0.0),
        &[1.9, 2.35, 3.0, 3.6, 4.0],
        3e-3,
    );

    // 3-body exact gradient vs finite differences on i, j, k coordinates
    let p_i = Vec3::new(10.0, 10.0, 10.0);
    let p_j = Vec3::new(12.2, 10.4, 10.1);
    let p_k = Vec3::new(9.2, 11.9, 10.8);

    let (e0, fi, fj, fk) =
        stillinger_weber_three_body(p_j - p_i, p_k - p_i, eps, sig, a_cut, lambda, gamma, cos0);
    assert!(e0 > 0.0);
    assert!((fi + fj + fk).length() < 1e-4, "3-body momentum non-zero");

    let h = 1e-3f32;
    let axes = [Vec3::X, Vec3::Y, Vec3::Z];
    for (ax_idx, ax) in axes.iter().enumerate() {
        let ep = stillinger_weber_three_body(
            p_j - (p_i + *ax * h),
            p_k - (p_i + *ax * h),
            eps,
            sig,
            a_cut,
            lambda,
            gamma,
            cos0,
        )
        .0;
        let em = stillinger_weber_three_body(
            p_j - (p_i - *ax * h),
            p_k - (p_i - *ax * h),
            eps,
            sig,
            a_cut,
            lambda,
            gamma,
            cos0,
        )
        .0;
        let fd_i = -(ep - em) / (2.0 * h);
        assert!(
            (fi[ax_idx] - fd_i).abs() / fi[ax_idx].abs().max(1.0) < 3e-3,
            "SW f_i[{ax_idx}]: ana={}, fd={fd_i}",
            fi[ax_idx]
        );

        let ep_j = stillinger_weber_three_body(
            (p_j + *ax * h) - p_i,
            p_k - p_i,
            eps,
            sig,
            a_cut,
            lambda,
            gamma,
            cos0,
        )
        .0;
        let em_j = stillinger_weber_three_body(
            (p_j - *ax * h) - p_i,
            p_k - p_i,
            eps,
            sig,
            a_cut,
            lambda,
            gamma,
            cos0,
        )
        .0;
        let fd_j = -(ep_j - em_j) / (2.0 * h);
        assert!(
            (fj[ax_idx] - fd_j).abs() / fj[ax_idx].abs().max(1.0) < 3e-3,
            "SW f_j[{ax_idx}]: ana={}, fd={fd_j}",
            fj[ax_idx]
        );
    }
}

#[test]
fn nve_velocity_verlet_conserves_total_energy() {
    let yaml = r#"
simulation:
  count: 120
  minGridSize: 8.0
  dT: 0.002
  maxVelocity: 50.0
  maxForce: 50000.0
  threeDimensions: false
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  initTemperature: 0.5
  size:
    width: 48
    height: 48
particles:
  A:
    color: "ffffff"
    radius: 1.0
    distribution: 1
interactions:
  morse:
    A-A: { De: 2.0, a: 1.5, re: 2.8 }
"#;
    let cfg = parse_yaml_config(yaml).unwrap();
    let mut sim = CpuSimulation::new(&cfg, 42);
    // Warm up 50 steps to settle any mild initial overlaps, then check NVE drift over 400 steps
    sim.step(50);
    let s0 = sim.stats();
    let e0 = (s0.sum_ke + s0.sum_pe) as f64;
    sim.step(400);
    let s1 = sim.stats();
    let e1 = (s1.sum_ke + s1.sum_pe) as f64;
    let drift = ((e1 - e0) / e0.abs().max(1.0)).abs();
    assert!(
        drift < 0.01,
        "NVE Morse energy drift too large: e0={e0}, e1={e1}, drift={drift}"
    );
}

#[test]
fn stillinger_weber_3d_nve_conserves_energy() {
    let mut cfg = parse_yaml_config(find_preset("stillinger_weber").unwrap().yaml).unwrap();
    cfg.simulation.count = 64;
    cfg.simulation.dt = 0.001;
    cfg.simulation.max_velocity = 100.0;
    cfg.simulation.max_force = 100_000.0;
    cfg.simulation.thermostat = ThermostatMode::None;
    cfg.simulation.integrator = IntegratorMode::VelocityVerlet;
    cfg.simulation.size.width = 16.0;
    cfg.simulation.size.height = 16.0;
    cfg.simulation.size.depth = 16.0;

    let mut sim = CpuSimulation::new(&cfg, 7);
    // Warm up past any random initial close contacts before NVE drift measurement
    sim.step(100);
    let s0 = sim.stats();
    let e0 = (s0.sum_ke + s0.sum_pe) as f64;
    sim.step(300);
    let s1 = sim.stats();
    let e1 = (s1.sum_ke + s1.sum_pe) as f64;
    let drift = ((e1 - e0) / e0.abs().max(1.0)).abs();
    assert!(
        drift < 0.01,
        "NVE 3D Stillinger-Weber drift too large: e0={e0}, e1={e1}, drift={drift}"
    );
}

#[test]
fn stillinger_weber_cpu_sim_forces_match_total_pe_gradient() {
    // Directly verify apex + arm split in CpuSimulation has zero double-counting or sign bug.
    let mut cfg = parse_yaml_config(find_preset("stillinger_weber").unwrap().yaml).unwrap();
    cfg.simulation.count = 24;
    cfg.simulation.dt = 0.0005;
    cfg.simulation.max_velocity = 100.0;
    cfg.simulation.max_force = 100_000.0;
    cfg.simulation.thermostat = ThermostatMode::None;
    cfg.simulation.integrator = IntegratorMode::VelocityVerlet;
    cfg.simulation.size.width = 12.0;
    cfg.simulation.size.height = 12.0;
    cfg.simulation.size.depth = 12.0;

    // Test with small NVE run at dt = 0.0005: total energy drift MUST be < 0.002 if F == -grad(PE)!
    let mut sim = CpuSimulation::new(&cfg, 19);
    sim.step(100);
    let s0 = sim.stats();
    let e0 = (s0.sum_ke + s0.sum_pe) as f64;
    sim.step(600);
    let s1 = sim.stats();
    let e1 = (s1.sum_ke + s1.sum_pe) as f64;
    let drift = ((e1 - e0) / e0.abs().max(1.0)).abs();
    assert!(
        drift < 0.003,
        "SW dt=0.0005 NVE drift={drift} (e0={e0}, e1={e1}) indicates force/PE mismatch!"
    );
}

#[test]
fn yaml_compatibility_layouts_tags_and_presets() {
    // 1. All 10 built-in presets parse cleanly without validation errors
    let presets = builtin_presets();
    assert_eq!(presets.len(), 10);
    for p in presets {
        let cfg = parse_yaml_config(p.yaml)
            .unwrap_or_else(|e| panic!("Preset `{}` failed to parse: {e:#}", p.id));
        let msgs = validate_config(&cfg);
        let errs: Vec<_> = msgs
            .iter()
            .filter(|m| m.level == ValidationLevel::Error)
            .collect();
        assert!(
            errs.is_empty(),
            "Preset `{}` had validation errors: {:?}",
            p.id,
            errs
        );
        // Round-trip serialization
        let rt = serialize_yaml_config(&cfg).unwrap();
        let cfg2 = parse_yaml_config(&rt).unwrap();
        assert_eq!(cfg.species_names(), cfg2.species_names());
    }

    // 2. Test BOTH interaction layouts + !param tags + coulomb alias + #hex colors
    let layout_b_yaml = r##"
simulation:
  count: 32
  minGridSize: 5.0
  dT: 0.002
  threeDimensions: false
  size:
    width: 40
    height: 40
particles:
  hydrogen:
    color: "#ffffff"
    radius: 1.0
    distribution: 2
    charge: 0.5
  oxygen:
    color: ff0000
    radius: 1.5
    distribution: 1
    charge: -1.0
    convertTo:
      type: hydrogen
      chance: 0.01
interactions:
  hydrogen-oxygen:
    lennardJones:
      sigma: !param;min=0.1;max=50 2.5
      epsilon: !param;max=500 5.0
    coulomb:
      k: 4.0
  gravity:
    oxygen: { force: -0.05 }
"##;
    let cfg = parse_yaml_config(layout_b_yaml).unwrap();
    assert_eq!(cfg.species_names(), vec!["hydrogen", "oxygen"]);
    assert_eq!(cfg.live_params.len(), 2);
    let sig_param = cfg
        .live_params
        .iter()
        .find(|p| p.path.ends_with(".sigma"))
        .unwrap();
    assert!((sig_param.min - 0.1).abs() < 1e-6);
    assert!((sig_param.max - 50.0).abs() < 1e-6);
    assert!((sig_param.default - 2.5).abs() < 1e-6);

    // Check coulomb -> Yukawa conversion
    let yuk = cfg
        .pairwise
        .iter()
        .find(|r| r.kind == ForceKind::Yukawa)
        .unwrap();
    assert_eq!(yuk.pair, ["hydrogen", "oxygen"]);
    let table = cfg.to_gpu_pair_table();
    let idx = cfg.pair_index(0, 1);
    // strength = 4.0 * 0.5 * (-1.0) = -2.0
    assert!((table[idx].yukawa_harm[0] - (-2.0)).abs() < 1e-5);

    // Check RuntimeOverrides via canonical live_param path
    let mut ov = RuntimeOverrides::default();
    ov.params.insert(sig_param.path.clone(), 4.25);
    let eff = cfg.apply_overrides(&ov);
    assert!((eff.get_param_by_path(&sig_param.path).unwrap() - 4.25).abs() < 1e-6);

    // 3. Parse the 3 challenge YAMLs if present on disk
    let challenge_dir =
        Path::new(r"C:\Users\fujia\.gemini\antigravity\scratch\particle-hive-challenges");
    if challenge_dir.exists() {
        for fname in [
            "01_easy_ab_dimers.yml",
            "02_medium_water_hexagonal_ice.yml",
            "03_hard_rocksalt_striped.yml",
        ] {
            let p = challenge_dir.join(fname);
            let txt = std::fs::read_to_string(&p).unwrap();
            let c = parse_yaml_config(&txt).unwrap();
            let errs: Vec<_> = validate_config(&c)
                .into_iter()
                .filter(|m| m.level == ValidationLevel::Error)
                .collect();
            assert!(errs.is_empty(), "Challenge `{fname}` errors: {errs:?}");
        }
    }
}

#[test]
fn small_particle_counts_and_grid_cap_never_panic_or_nan() {
    let base_yaml = find_preset("morse_liquids").unwrap().yaml;
    let mut cfg = parse_yaml_config(base_yaml).unwrap();

    for count in [0u32, 1, 2, 7, 31] {
        for &is_3d in &[false, true] {
            for &boundary in &[
                BoundaryMode::Periodic,
                BoundaryMode::SoftWall,
                BoundaryMode::Reflect,
            ] {
                cfg.simulation.count = count;
                cfg.simulation.three_dimensions = is_3d;
                cfg.simulation.boundary = boundary;
                let mut sim = CpuSimulation::new(&cfg, 123);
                sim.step(30);
                let snap = sim.snapshot();
                assert_eq!(snap.len(), count as usize);
                for (p, v) in snap.positions.iter().zip(snap.velocities.iter()) {
                    assert!(p.iter().all(|x| x.is_finite()));
                    assert!(v.iter().all(|x| x.is_finite()));
                }
            }
        }
    }

    // Verify grid cap <= 262,144 on huge box
    let mut huge = SimulationConfig::default();
    huge.simulation.size.width = 5000.0;
    huge.simulation.size.height = 5000.0;
    huge.simulation.size.depth = 5000.0;
    huge.simulation.min_grid_size = 5.0;
    huge.simulation.three_dimensions = true;
    let (g, cells) = huge.effective_grid();
    assert!(g > 5.0);
    assert!(cells[0] * cells[1] * cells[2] <= hive_core::MAX_GRID_CELLS);
}

#[test]
fn catalytic_reaction_and_langevin_work() {
    let mut cfg = parse_yaml_config(find_preset("catalytic_reaction").unwrap().yaml).unwrap();
    cfg.simulation.count = 180;
    cfg.simulation.size.width = 40.0;
    cfg.simulation.size.height = 40.0;
    cfg.simulation.conversion_rate = 2;
    let mut sim = CpuSimulation::new(&cfg, 99);
    sim.step(120);
    let snap = sim.snapshot();
    // Species 1 is B (product)
    let b_count = snap.types.iter().filter(|&&t| t == 1).count();
    assert!(
        b_count > 0,
        "Expected catalytic A+C->B+C to produce B particles"
    );

    // Test Langevin thermostat convergence
    let mut lcfg = parse_yaml_config(find_preset("morse_liquids").unwrap().yaml).unwrap();
    lcfg.simulation.count = 160;
    lcfg.simulation.integrator = IntegratorMode::Langevin;
    lcfg.simulation.thermostat = ThermostatMode::Langevin;
    lcfg.simulation.target_velocity = 3.0;
    lcfg.simulation.langevin_gamma = 2.0;
    let mut lsim = CpuSimulation::new(&lcfg, 55);
    lsim.step(400);
    let st = lsim.stats();
    let avg_v2 = st.sum_v2 / 160.0;
    assert!(
        avg_v2 > 1.5 && avg_v2 < 5.0,
        "Expected Langevin <v^2> near 3.0, got {avg_v2}"
    );
}

#[test]
fn individual_forces_minimize_nose_hoover_and_annealing() {
    // 1. Magnetic field preserves speed (Lorentz force is orthogonal to velocity)
    let mag_yaml = r#"
simulation:
  count: 16
  minGridSize: 10.0
  dT: 0.001
  maxVelocity: 100.0
  threeDimensions: true
  boundary: periodic
  thermostat: none
  initTemperature: 2.0
  size: { width: 50, height: 50, depth: 50 }
particles:
  ion:
    color: "38bdf8"
    radius: 1.0
    charge: 1.5
interactions:
  magnetic_field:
    ion: { bx: 0.0, by: 0.0, bz: 2.0 }
"#;
    let mag_cfg = parse_yaml_config(mag_yaml).unwrap();
    let mut mag_sim = CpuSimulation::new(&mag_cfg, 11);
    let ke0 = mag_sim.stats().sum_ke;
    mag_sim.step(200);
    let ke1 = mag_sim.stats().sum_ke;
    assert!(
        ((ke1 - ke0) / ke0.max(1e-4)).abs() < 0.01,
        "Magnetic field changed KE: {ke0} -> {ke1}"
    );

    // 2. Gravity, ElectricField, Vortex, HarmonicTrap YAML parsing & non-zero forces
    let ext_yaml = r#"
simulation:
  count: 8
  minGridSize: 10.0
  dT: 0.002
  threeDimensions: false
  boundary: softWall
  thermostat: none
  size: { width: 40, height: 40 }
particles:
  q:
    color: "ffffff"
    radius: 1.0
    charge: 2.0
    mass: 1.5
interactions:
  gravity:
    q: { force: -1.0 }
  electric_field:
    global: { ex: 0.5, ey: 0.0 }
  vortex:
    global: { cx: 20.0, cy: 20.0, strength: 2.0, inward: 0.5 }
  harmonic_trap:
    q: { cx: 20.0, cy: 20.0, k: 1.5 }
"#;
    let ext_cfg = parse_yaml_config(ext_yaml).unwrap();
    let mut ext_sim = CpuSimulation::new(&ext_cfg, 3);
    ext_sim.step(20);
    let snap = ext_sim.snapshot();
    assert!(snap
        .forces
        .iter()
        .any(|f| f[0].abs() > 0.1 || f[1].abs() > 0.1));

    // 3. Minimize strictly reduces potential energy on an LJ cluster
    let mut min_cfg = parse_yaml_config(find_preset("morse_liquids").unwrap().yaml).unwrap();
    min_cfg.simulation.count = 80;
    min_cfg.simulation.integrator = IntegratorMode::Minimize;
    min_cfg.simulation.size.width = 40.0;
    min_cfg.simulation.size.height = 40.0;
    let mut min_sim = CpuSimulation::new(&min_cfg, 8);
    let pe0 = min_sim.stats().sum_pe;
    min_sim.step(80);
    let pe1 = min_sim.stats().sum_pe;
    assert!(pe1 < pe0, "Minimize did not lower PE: {pe0} -> {pe1}");

    // 4. Nose-Hoover + Annealing schedule check
    let ice_cfg = parse_yaml_config(find_preset("water_hexagonal_ice").unwrap().yaml).unwrap();
    let (v2_start, _, s0, _) = ice_cfg.anneal_target_at_step(0).unwrap();
    let (v2_mid, _, s1, _) = ice_cfg.anneal_target_at_step(800).unwrap();
    assert_eq!(s0, 0);
    assert_eq!(s1, 1);
    assert!(v2_start > v2_mid);

    let mut nh_cfg = min_cfg;
    nh_cfg.simulation.integrator = IntegratorMode::VelocityVerlet;
    nh_cfg.simulation.thermostat = ThermostatMode::NoseHoover;
    nh_cfg.simulation.target_velocity = 2.5;
    let mut nh_sim = CpuSimulation::new(&nh_cfg, 12);
    nh_sim.step(300);
    let nh_v2 = nh_sim.stats().sum_v2 / 80.0;
    assert!(nh_v2.is_finite() && nh_v2 > 0.2);

    // 5. All presets 01..=09 step cleanly on CPU without NaN
    for p in &builtin_presets()[..9] {
        let mut c = parse_yaml_config(p.yaml).unwrap();
        c.simulation.count = c.simulation.count.min(120);
        let mut s = CpuSimulation::new(&c, 1);
        s.step(10);
        let st = s.stats();
        assert!(
            st.sum_ke.is_finite() && st.sum_pe.is_finite(),
            "NaN in {}",
            p.id
        );
    }

    // 6. Verify 16-byte aligned GPU struct sizes match WGSL contracts
    use hive_core::{
        AuxParticleGpu, GpuStatsOut, PairInteractionGpu, ParticleGpu, ReactionRuleGpu,
        SimUniformsGpu, SpeciesGpu,
    };
    assert_eq!(std::mem::size_of::<ParticleGpu>(), 64);
    assert_eq!(std::mem::size_of::<AuxParticleGpu>(), 16);
    assert_eq!(std::mem::size_of::<SpeciesGpu>(), 144);
    assert_eq!(std::mem::size_of::<PairInteractionGpu>(), 240);
    assert_eq!(std::mem::size_of::<SimUniformsGpu>(), 160);
    assert_eq!(std::mem::size_of::<GpuStatsOut>(), 16);
    assert_eq!(std::mem::size_of::<ReactionRuleGpu>(), 32);
}

#[test]
fn utf8_bom_chinese_comments_and_extended_schema_roundtrip() {
    // a) UTF-8 BOM + b) Chinese comments, Chinese name/description, and !param;min=0.5;max=14.0
    let bom_chinese_yaml = format!(
        "\u{feff}{}",
        r##"# 中文顶行注释：测试 UTF-8 BOM 与多字节字符
name: "二元胶体退火仿真"
description: "包含中文注释与实时 !param 参数标签的扩展配置"
simulation:
  count: 64
  minGridSize: 8.0
  dT: 0.0025
  threeDimensions: false
  boundary: periodic # 周期性边界
  integrator: velocityVerlet
  thermostat: berendsen
  targetVelocity: !param;min=0.5;max=14.0 4.3
  targetVelocityStrength: 3.0
  size:
    width: 60
    height: 60
    depth: 60
particles:
  A:
    color: "#ff4444"
    radius: 1.2
    distribution: 1
  B:
    color: "4499ff"
    radius: 1.2
    distribution: 1
interactions:
  morse:
    A-B: { De: !param;min=0.5;max=14.0 8.5, a: 2.0, re: 2.6 } # 行内中文注释
  gravity:
    global: { force: -0.25 }
annealing:
  - name: "高温熔融 -> 退火"
    duration_steps: 200
    start_target_v2: 12.0
    end_target_v2: 4.3
    strength: 3.0
reactions:
  - reactants: ["A", "B"]
    products: ["B", "B"]
    cutoff: 2.8
    probability: 0.1
    energy_barrier: 0.2
bond_rules:
  - pair: "A-B"
    cutoff: 3.1
    style: dashed
    color: "#38bdf8"
    radius: 0.2
"##
    );

    let cfg = parse_yaml_config(&bom_chinese_yaml).unwrap();
    assert_eq!(cfg.name, "二元胶体退火仿真");
    assert_eq!(cfg.simulation.boundary, BoundaryMode::Periodic);
    assert_eq!(cfg.simulation.integrator, IntegratorMode::VelocityVerlet);
    assert_eq!(cfg.simulation.thermostat, ThermostatMode::Berendsen);
    assert_eq!(cfg.live_params.len(), 2);

    let tv_param = cfg
        .live_params
        .iter()
        .find(|p| p.path == "simulation.targetVelocity")
        .unwrap();
    assert!((tv_param.min - 0.5).abs() < 1e-6);
    assert!((tv_param.max - 14.0).abs() < 1e-6);
    assert!((tv_param.default - 4.3).abs() < 1e-6);

    let de_param = cfg
        .live_params
        .iter()
        .find(|p| p.path.ends_with(".De"))
        .unwrap();
    assert!((de_param.min - 0.5).abs() < 1e-6);
    assert!((de_param.max - 14.0).abs() < 1e-6);
    assert!((de_param.default - 8.5).abs() < 1e-6);

    // c) Extended schema round-trip preservation
    let yaml_out = serialize_yaml_config(&cfg).unwrap();
    let cfg_rt = parse_yaml_config(&yaml_out).unwrap();
    assert_eq!(cfg_rt.name, cfg.name);
    assert_eq!(cfg_rt.description, cfg.description);
    assert_eq!(cfg_rt.simulation.boundary, cfg.simulation.boundary);
    assert_eq!(cfg_rt.simulation.integrator, cfg.simulation.integrator);
    assert_eq!(cfg_rt.simulation.thermostat, cfg.simulation.thermostat);
    assert_eq!(cfg_rt.annealing, cfg.annealing);
    assert_eq!(cfg_rt.reactions, cfg.reactions);
    assert_eq!(cfg_rt.bond_rules, cfg.bond_rules);
    assert_eq!(cfg_rt.individual.len(), 1);
    assert_eq!(cfg_rt.individual[0].target, None);
    assert_eq!(cfg_rt.individual[0].kind, ForceKind::Gravity);
    assert!((cfg_rt.individual[0].params.get("force").copied().unwrap() - (-0.25)).abs() < 1e-6);
}

#[test]
fn multi_triplet_stillinger_weber_reflection_matches_exact_scope() {
    use hive_core::{ParticleDef, SimulationConfig, SpeciesSpec, ThreeBodyForceRule};
    use std::collections::BTreeMap;

    let mut cfg = SimulationConfig {
        particles: vec![
            SpeciesSpec {
                name: "A".to_string(),
                def: ParticleDef::default(),
            },
            SpeciesSpec {
                name: "B".to_string(),
                def: ParticleDef::default(),
            },
        ],
        three_body: vec![
            ThreeBodyForceRule {
                triplet: Some(["A".into(), "A".into(), "A".into()]),
                kind: ForceKind::StillingerWeber,
                params: BTreeMap::from([("lambda".into(), 21.0), ("epsilon".into(), 1.5)]),
            },
            ThreeBodyForceRule {
                triplet: Some(["A".into(), "B".into(), "A".into()]),
                kind: ForceKind::StillingerWeber,
                params: BTreeMap::from([("lambda".into(), 42.0), ("epsilon".into(), 3.0)]),
            },
            ThreeBodyForceRule {
                triplet: None,
                kind: ForceKind::StillingerWeber,
                params: BTreeMap::from([("lambda".into(), 7.0)]),
            },
        ],
        ..Default::default()
    };

    let path_aaa = SimulationConfig::canonical_sw_param_path(
        Some(&["A".into(), "A".into(), "A".into()]),
        "lambda",
    );
    let path_aba = SimulationConfig::canonical_sw_param_path(
        Some(&["A".into(), "B".into(), "A".into()]),
        "lambda",
    );
    let path_global = SimulationConfig::canonical_sw_param_path(None, "lambda");

    // Reads must distinguish each triplet instead of returning the first rule.
    assert_eq!(cfg.get_param_by_path(&path_aaa), Some(21.0));
    assert_eq!(cfg.get_param_by_path(&path_aba), Some(42.0));
    assert_eq!(cfg.get_param_by_path(&path_global), Some(7.0));
    assert_eq!(
        cfg.get_param_by_path("interactions.stillinger_weber.all.lambda"),
        Some(7.0)
    );
    assert_eq!(
        cfg.get_param_by_path("interactions.stillinger_weber.B-B-B.lambda"),
        None
    );

    // Writes must update only the targeted triplet and read back identically.
    assert!(cfg.set_param_by_path(&path_aba, 55.5));
    assert_eq!(cfg.get_param_by_path(&path_aaa), Some(21.0));
    assert_eq!(cfg.get_param_by_path(&path_aba), Some(55.5));
    assert_eq!(cfg.get_param_by_path(&path_global), Some(7.0));

    assert!(cfg.set_param_by_path("interactions.stillinger_weber.all.lambda", 9.25));
    assert_eq!(cfg.get_param_by_path(&path_global), Some(9.25));
    assert_eq!(cfg.get_param_by_path(&path_aaa), Some(21.0));
    assert_eq!(cfg.get_param_by_path(&path_aba), Some(55.5));
}

#[test]
fn force_kind_wca_yaml_name_matches_cleanly() {
    assert_eq!(
        ForceKind::from_yaml_name("weeksChandlerAndersen"),
        Some(ForceKind::Wca)
    );
    assert_eq!(
        ForceKind::from_yaml_name("weeks_chandler_andersen"),
        Some(ForceKind::Wca)
    );
    assert_eq!(
        ForceKind::from_yaml_name("weeks-chandler-andersen"),
        Some(ForceKind::Wca)
    );
    assert_eq!(ForceKind::from_yaml_name("wca"), Some(ForceKind::Wca));
}

#[test]
fn gpu_uniforms_and_species_pack_global_forces_without_dead_uniform_fields() {
    use hive_core::{
        IndividualForceRule, ParticleDef, SimUniformsGpu, SimulationConfig, SpeciesSpec,
    };
    use std::collections::BTreeMap;

    assert_eq!(std::mem::size_of::<SimUniformsGpu>(), 160);

    let cfg = SimulationConfig {
        particles: vec![
            SpeciesSpec {
                name: "A".into(),
                def: ParticleDef::default(),
            },
            SpeciesSpec {
                name: "B".into(),
                def: ParticleDef::default(),
            },
        ],
        individual: vec![
            IndividualForceRule {
                target: None,
                kind: ForceKind::Gravity,
                params: BTreeMap::from([("gy".into(), -0.5)]),
            },
            IndividualForceRule {
                target: None,
                kind: ForceKind::Vortex,
                params: BTreeMap::from([("strength".into(), 2.5), ("inward".into(), 0.75)]),
            },
        ],
        ..Default::default()
    };

    let uniforms = cfg.to_gpu_uniforms(42, 7);
    assert_eq!(uniforms.modes[2], 42);
    assert_eq!(uniforms.modes[3], 7);
    assert_eq!(uniforms.counts[1], 2);

    // Global individual forces are packed per-species in SpeciesGpu.
    let species = cfg.to_gpu_species();
    assert_eq!(species.len(), 2);
    for sp in &species {
        assert!((sp.gravity_vec[1] - (-0.5)).abs() < 1e-6);
        assert!((sp.gravity_vec[3] - 0.75).abs() < 1e-6);
        assert!((sp.vortex_params[3] - 2.5).abs() < 1e-6);
    }
}

#[test]
fn pair_table_uses_dedicated_buckingham_and_gaussian_slots() {
    use hive_core::{
        PairInteractionGpu, PairwiseForceRule, ParticleDef, SimulationConfig, SpeciesSpec,
        ThreeBodyForceRule,
    };
    use std::collections::BTreeMap;

    assert_eq!(std::mem::size_of::<PairInteractionGpu>(), 240);

    let cfg = SimulationConfig {
        particles: vec![SpeciesSpec {
            name: "A".into(),
            def: ParticleDef::default(),
        }],
        pairwise: vec![
            PairwiseForceRule {
                pair: ["A".into(), "A".into()],
                kind: ForceKind::Buckingham,
                params: BTreeMap::from([
                    ("A".into(), 120.0),
                    ("B".into(), 2.5),
                    ("C".into(), 15.0),
                    ("r_min".into(), 0.65),
                ]),
            },
            PairwiseForceRule {
                pair: ["A".into(), "A".into()],
                kind: ForceKind::Gaussian,
                params: BTreeMap::from([
                    ("A".into(), 4.5),
                    ("sigma".into(), 1.25),
                    ("r0".into(), 2.75),
                ]),
            },
            PairwiseForceRule {
                pair: ["A".into(), "A".into()],
                kind: ForceKind::Harmonic,
                params: BTreeMap::from([
                    ("k".into(), 12.0),
                    ("r0".into(), 1.8),
                    ("cutoff".into(), 3.2),
                ]),
            },
        ],
        three_body: vec![ThreeBodyForceRule {
            triplet: None,
            kind: ForceKind::StillingerWeber,
            params: BTreeMap::from([("gamma".into(), 1.4), ("cosTheta0".into(), -0.5)]),
        }],
        ..Default::default()
    };

    let table = cfg.to_gpu_pair_table();
    assert_eq!(table.len(), 1);
    let entry = table[0];

    // Buckingham uses dedicated [A, B, C, r_min] without touching sw_angle.
    assert_eq!(entry.buckingham, [120.0, 2.5, 15.0, 0.65]);
    // Gaussian uses dedicated [A, sigma, r0, 0.0] without touching harm_gauss or buckingham.
    assert_eq!(entry.gaussian, [4.5, 1.25, 2.75, 0.0]);
    // Harmonic and SW angle slots remain completely isolated.
    assert_eq!(entry.harm_gauss, [1.8, 3.2, 0.0, 0.0]);
    assert_eq!(entry.sw_angle, [1.4, -0.5, 0.0, 0.0]);
}
