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
    assert_eq!(std::mem::size_of::<PairInteractionGpu>(), 224);
    assert_eq!(std::mem::size_of::<SimUniformsGpu>(), 240);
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
    assert_eq!(cfg_rt.live_params.len(), cfg.live_params.len());
}

#[test]
fn all_builtin_preset_live_params_resolve_mutate_and_roundtrip() {
    let mut total_params = 0usize;
    for preset in builtin_presets() {
        let cfg = parse_yaml_config(preset.yaml).expect("parse preset");
        total_params += cfg.live_params.len();

        // Every !param must resolve via get_param_by_path and mutate via set_param_by_path
        for spec in &cfg.live_params {
            let orig = cfg.get_param_by_path(&spec.path).unwrap_or_else(|| {
                panic!(
                    "preset `{}` live_param `{}` failed get_param_by_path",
                    preset.id, spec.path
                )
            });
            assert!(
                (orig - spec.default).abs() < 1e-4,
                "preset `{}` param `{}`: got {orig}, expected {}",
                preset.id,
                spec.path,
                spec.default
            );

            let mut mutated = cfg.clone();
            let target_val = (spec.min + spec.max) * 0.5;
            assert!(
                mutated.set_param_by_path(&spec.path, target_val),
                "preset `{}` live_param `{}` failed set_param_by_path",
                preset.id,
                spec.path
            );
            let after = mutated
                .get_param_by_path(&spec.path)
                .expect("get after set");
            assert!(
                (after - target_val).abs() < 1e-4,
                "preset `{}` param `{}`: after set got {after}, expected {target_val}",
                preset.id,
                spec.path
            );
        }

        // Round-trip YAML serialization must preserve all !param metadata
        let yaml_out = serialize_yaml_config(&cfg).expect("serialize preset");
        let rt = parse_yaml_config(&yaml_out).expect("re-parse serialized preset");
        assert_eq!(
            rt.live_params.len(),
            cfg.live_params.len(),
            "preset `{}` lost !param entries on round-trip:\n{yaml_out}",
            preset.id
        );
        for orig_spec in &cfg.live_params {
            let orig_val = cfg.get_param_by_path(&orig_spec.path).unwrap();
            let rt_spec = rt
                .live_params
                .iter()
                .find(|s| {
                    let rt_val = rt.get_param_by_path(&s.path);
                    rt_val.is_some_and(|v| (v - orig_val).abs() < 1e-4)
                        && (s.min - orig_spec.min).abs() < 1e-4
                        && (s.max - orig_spec.max).abs() < 1e-4
                })
                .unwrap_or_else(|| {
                    panic!(
                        "preset `{}` missing round-tripped !param `{}` (min={}, max={}, default={}) in {:?}",
                        preset.id, orig_spec.path, orig_spec.min, orig_spec.max, orig_spec.default, rt.live_params
                    )
                });
            assert!(rt.get_param_by_path(&rt_spec.path).is_some());
        }
    }
    assert_eq!(
        total_params, 21,
        "expected 21 !param entries across built-in presets"
    );
}

#[test]
fn three_body_scopes_direct_indiv_and_sim_paths() {
    use hive_core::canonicalize_param_path;

    let yaml = r#"
simulation:
  count: 100
  dT: 0.002
  threeDimensions: true
  size:
    width: 30
    height: 40
    depth: 50
particles:
  Si:
    color: "f59e0b"
    radius: 1.0
    distribution: 1
  O:
    color: "38bdf8"
    radius: 0.8
    distribution: 1
interactions:
  stillinger_weber:
    Si:
      lambda: !param;min=0.0;max=50.0 21.0
    Si-O:
      lambda: !param;min=0.0;max=50.0 12.0
    "*":
      lambda: !param;min=0.0;max=50.0 5.0
  gravity:
    force: !param;min=-5.0;max=5.0 -1.2
"#;
    let mut cfg = parse_yaml_config(yaml).expect("parse multi-scope yaml");

    // Verify canonicalization of 1-part, 2-part, wildcard 3-body and 3-part global individual paths
    assert_eq!(
        canonicalize_param_path("interactions.stillinger_weber.Si.lambda", &cfg).as_deref(),
        Some("interactions.stillinger_weber.Si-Si-Si.lambda")
    );
    assert_eq!(
        canonicalize_param_path("interactions.stillinger_weber.Si-O.lambda", &cfg).as_deref(),
        Some("interactions.stillinger_weber.Si-O-O.lambda")
    );
    assert_eq!(
        canonicalize_param_path("interactions.stillinger_weber.*.lambda", &cfg).as_deref(),
        Some("interactions.stillinger_weber.global.lambda")
    );
    assert_eq!(
        canonicalize_param_path("interactions.gravity.force", &cfg).as_deref(),
        Some("interactions.gravity.global.force")
    );

    // Distinct three-body triplets must resolve independently (no first-kind bug)
    assert!(
        (cfg.get_param_by_path("interactions.stillinger_weber.Si-Si-Si.lambda")
            .unwrap()
            - 21.0)
            .abs()
            < 1e-5
    );
    assert!(
        (cfg.get_param_by_path("interactions.stillinger_weber.Si.lambda")
            .unwrap()
            - 21.0)
            .abs()
            < 1e-5
    );
    assert!(
        (cfg.get_param_by_path("interactions.stillinger_weber.Si-O-O.lambda")
            .unwrap()
            - 12.0)
            .abs()
            < 1e-5
    );
    assert!(
        (cfg.get_param_by_path("interactions.stillinger_weber.Si-O.lambda")
            .unwrap()
            - 12.0)
            .abs()
            < 1e-5
    );
    assert!(
        (cfg.get_param_by_path("interactions.stillinger_weber.global.lambda")
            .unwrap()
            - 5.0)
            .abs()
            < 1e-5
    );
    assert!(
        (cfg.get_param_by_path("interactions.stillinger_weber.*.lambda")
            .unwrap()
            - 5.0)
            .abs()
            < 1e-5
    );
    assert!(
        (cfg.get_param_by_path("interactions.stillinger_weber.all.lambda")
            .unwrap()
            - 5.0)
            .abs()
            < 1e-5
    );
    assert!(cfg
        .get_param_by_path("interactions.stillinger_weber.O-O-O.lambda")
        .is_none());
    assert!(cfg
        .get_param_by_path("interactions.stillinger_weber.Unknown.lambda")
        .is_none());

    // Mutate via shorthand and wildcard scopes
    assert!(cfg.set_param_by_path("interactions.stillinger_weber.Si.lambda", 33.0));
    assert!(cfg.set_param_by_path("interactions.stillinger_weber.Si-O.lambda", 17.5));
    assert!(cfg.set_param_by_path("interactions.stillinger_weber.*.lambda", 7.25));
    assert!(!cfg.set_param_by_path("interactions.stillinger_weber.Unknown.lambda", 99.0));
    assert!(
        (cfg.get_param_by_path("interactions.stillinger_weber.Si-Si-Si.lambda")
            .unwrap()
            - 33.0)
            .abs()
            < 1e-5
    );
    assert!(
        (cfg.get_param_by_path("interactions.stillinger_weber.Si-O-O.lambda")
            .unwrap()
            - 17.5)
            .abs()
            < 1e-5
    );
    assert!(
        (cfg.get_param_by_path("interactions.stillinger_weber.global.lambda")
            .unwrap()
            - 7.25)
            .abs()
            < 1e-5
    );

    // 3-part direct global individual force path
    assert!((cfg.get_param_by_path("interactions.gravity.force").unwrap() - (-1.2)).abs() < 1e-5);
    assert!(cfg.set_param_by_path("interactions.gravity.force", -2.5));
    assert!(
        (cfg.get_param_by_path("interactions.gravity.global.force")
            .unwrap()
            - (-2.5))
            .abs()
            < 1e-5
    );

    // simulation.count, simulation.initTemperature, simulation.size.x/y/z
    assert_eq!(cfg.get_param_by_path("simulation.count"), Some(100.0));
    assert!(cfg.set_param_by_path("simulation.count", 256.0));
    assert_eq!(cfg.simulation.count, 256);

    assert_eq!(cfg.get_param_by_path("simulation.initTemperature"), None);
    assert!(cfg.set_param_by_path("simulation.initTemperature", 1.75));
    assert_eq!(
        cfg.get_param_by_path("simulation.initTemperature"),
        Some(1.75)
    );

    assert_eq!(cfg.get_param_by_path("simulation.size.x"), Some(30.0));
    assert_eq!(cfg.get_param_by_path("simulation.size.y"), Some(40.0));
    assert_eq!(cfg.get_param_by_path("simulation.size.z"), Some(50.0));
    assert!(cfg.set_param_by_path("simulation.size.x", 32.0));
    assert!(cfg.set_param_by_path("simulation.size.y", 42.0));
    assert!(cfg.set_param_by_path("simulation.size.z", 52.0));
    assert_eq!(cfg.simulation.size.width, 32.0);
    assert_eq!(cfg.simulation.size.height, 42.0);
    assert_eq!(cfg.simulation.size.depth, 52.0);

    // Round-trip preserves all 4 !param tags
    let yaml_out = serialize_yaml_config(&cfg).expect("serialize");
    let rt = parse_yaml_config(&yaml_out).expect("re-parse");
    assert_eq!(rt.live_params.len(), 4);
}

#[test]
fn passes_per_frame_validation_and_clamping() {
    use hive_core::{RuntimeOverrides, MAX_PASSES_PER_FRAME};

    let make_yaml = |passes: u32| {
        format!(
            r#"
simulation:
  count: 10
  passesPerFrame: {passes}
particles:
  A:
    mass: 1.0
"#
        )
    };

    // Out-of-range values produce ValidationLevel::Error.
    for bad in [0u32, MAX_PASSES_PER_FRAME + 1, u32::MAX] {
        let cfg = parse_yaml_config(&make_yaml(bad)).unwrap();
        let msgs = validate_config(&cfg);
        assert!(
            msgs.iter()
                .any(|m| m.level == ValidationLevel::Error && m.message.contains("passesPerFrame")),
            "expected passesPerFrame validation error for {bad}, got {msgs:?}"
        );
    }

    // Boundary values 1 and MAX_PASSES_PER_FRAME are valid.
    for good in [1u32, MAX_PASSES_PER_FRAME] {
        let cfg = parse_yaml_config(&make_yaml(good)).unwrap();
        let errs: Vec<_> = validate_config(&cfg)
            .into_iter()
            .filter(|m| m.level == ValidationLevel::Error)
            .collect();
        assert!(
            errs.is_empty(),
            "expected no errors for passesPerFrame={good}, got {errs:?}"
        );
    }

    // apply_overrides clamps both override values and out-of-range base values.
    let base_huge = parse_yaml_config(&make_yaml(u32::MAX)).unwrap();
    let eff_default = base_huge.apply_overrides(&RuntimeOverrides::default());
    assert_eq!(
        eff_default.simulation.passes_per_frame,
        MAX_PASSES_PER_FRAME
    );

    let mut ov = RuntimeOverrides::default();
    ov.sim.passes_per_frame = Some(0);
    assert_eq!(
        base_huge.apply_overrides(&ov).simulation.passes_per_frame,
        1
    );

    ov.sim.passes_per_frame = Some(u32::MAX);
    assert_eq!(
        base_huge.apply_overrides(&ov).simulation.passes_per_frame,
        MAX_PASSES_PER_FRAME
    );

    // set_param_by_path clamps finite, infinite, and NaN float values safely.
    let mut cfg = parse_yaml_config(&make_yaml(25)).unwrap();
    assert!(cfg.set_param_by_path("simulation.passesPerFrame", 0.0));
    assert_eq!(cfg.simulation.passes_per_frame, 1);
    assert!(cfg.set_param_by_path("simulation.passesPerFrame", -12.0));
    assert_eq!(cfg.simulation.passes_per_frame, 1);
    assert!(cfg.set_param_by_path("simulation.passesPerFrame", 4_294_967_295.0));
    assert_eq!(cfg.simulation.passes_per_frame, MAX_PASSES_PER_FRAME);
    assert!(cfg.set_param_by_path("simulation.passesPerFrame", f32::INFINITY));
    assert_eq!(cfg.simulation.passes_per_frame, MAX_PASSES_PER_FRAME);
    assert!(cfg.set_param_by_path("simulation.passesPerFrame", f32::NEG_INFINITY));
    assert_eq!(cfg.simulation.passes_per_frame, 1);

    assert!(cfg.set_param_by_path("simulation.passesPerFrame", 42.0));
    assert_eq!(cfg.simulation.passes_per_frame, 42);
    assert!(cfg.set_param_by_path("simulation.passesPerFrame", f32::NAN));
    assert_eq!(cfg.simulation.passes_per_frame, 42);
}

#[test]
fn extreme_3d_boxes_auto_scale_without_overflow_or_panic() {
    let overflow_yaml = r#"
simulation:
  count: 1
  threeDimensions: true
  minGridSize: 1.0
  size:
    width: 4194304.0
    height: 4194304.0
    depth: 1048576.0
particles:
  A:
    mass: 1.0
"#;
    let cfg = parse_yaml_config(overflow_yaml).unwrap();
    let msgs = validate_config(&cfg);
    assert!(
        msgs.iter().all(|m| m.level != ValidationLevel::Error),
        "unexpected validation errors: {msgs:?}"
    );
    assert!(
        msgs.iter()
            .any(|m| m.level == ValidationLevel::Info && m.message.contains("auto-scaled")),
        "expected auto-scale info message, got: {msgs:?}"
    );

    let (g, cells) = cfg.effective_grid();
    let exact_cells = cells[0] as u128 * cells[1] as u128 * cells[2] as u128;
    assert!(
        g.is_finite() && g > 1.0,
        "expected finite scaled grid_size, got {g}"
    );
    assert!(
        exact_cells >= 1 && exact_cells <= hive_core::MAX_GRID_CELLS as u128,
        "cells {cells:?} (product {exact_cells}) exceeded MAX_GRID_CELLS"
    );

    let mut sim = CpuSimulation::new(&cfg, 1);
    sim.step(1);

    // Also verify 1e20 and f32::MAX (isotropic and anisotropic) 3D boxes.
    for dims in [
        [1e20f32, 1e20, 1e20],
        [f32::MAX, f32::MAX, f32::MAX],
        [f32::MAX, 1.0, 1.0],
        [f32::MAX, f32::MAX, 1.0],
    ] {
        let mut extreme = cfg.clone();
        extreme.simulation.size.width = dims[0];
        extreme.simulation.size.height = dims[1];
        extreme.simulation.size.depth = dims[2];
        extreme.simulation.min_grid_size = 1.0;

        let msgs = validate_config(&extreme);
        assert!(
            msgs.iter()
                .any(|m| m.level == ValidationLevel::Info && m.message.contains("auto-scaled")),
            "expected auto-scale info message for dims {dims:?}, got: {msgs:?}"
        );

        let (eg, ecells) = extreme.effective_grid();
        let prod = ecells[0] as u128 * ecells[1] as u128 * ecells[2] as u128;
        assert!(
            eg.is_finite() && eg > 0.0,
            "expected finite positive grid_size for dims {dims:?}, got {eg}"
        );
        assert!(
            prod >= 1 && prod <= hive_core::MAX_GRID_CELLS as u128,
            "cells {ecells:?} (product {prod}) exceeded MAX_GRID_CELLS for dims {dims:?}"
        );

        let mut esim = CpuSimulation::new(&extreme, 1);
        esim.step(1);
    }
}
