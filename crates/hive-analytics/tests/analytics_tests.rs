use std::f32::consts::SQRT_2;

use hive_analytics::{
    compute_order_metrics, compute_order_metrics_with_options, compute_rdf, compute_thermo,
    compute_velocity_histogram, dbscan_clusters, detect_bonds, write_clusters_csv,
    write_density_profile_csv, write_extended_xyz, write_msd_csv, write_order_history_csv,
    write_rdf_csv, write_structure_factor_csv, write_summary_json, write_thermo_csv,
    write_velocity_csv, ClusterOptions, DensityProfile, MsdPoint, MsdTracker, OrderKind,
    OrderOptions, RdfResult, StructureFactor, ThermoHistory, VelocityHistogram,
};
use hive_core::{
    BondRule, BondStyle, BoundaryMode, BoxSize, ParticleDef, ParticleSnapshot, SimulationConfig,
    SpeciesSpec,
};

struct TestRng(u64);

impl TestRng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn gen_range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
    }

    fn normal(&mut self) -> f32 {
        let u1 = self.next_f32().max(1e-7);
        let u2 = self.next_f32();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f32::consts::PI * u2).cos()
    }
}

fn make_empty_snapshot(
    is_3d: bool,
    boundary: BoundaryMode,
    box_size: [f32; 3],
) -> ParticleSnapshot {
    ParticleSnapshot {
        positions: Vec::new(),
        velocities: Vec::new(),
        forces: Vec::new(),
        potential_energies: Vec::new(),
        unwrapped_positions: Vec::new(),
        types: Vec::new(),
        orig_ids: Vec::new(),
        local_counts: Vec::new(),
        cluster_ids: None,
        step: 0,
        sim_time: 0.0,
        box_size,
        is_3d,
        boundary,
        species_names: vec!["A".to_string()],
        species_masses: vec![1.0],
        species_radii: vec![0.5],
    }
}

fn make_snapshot_from_positions(
    positions: Vec<[f32; 3]>,
    is_3d: bool,
    boundary: BoundaryMode,
    box_size: [f32; 3],
) -> ParticleSnapshot {
    let n = positions.len();
    let mut snap = make_empty_snapshot(is_3d, boundary, box_size);
    snap.unwrapped_positions = positions.clone();
    snap.positions = positions;
    snap.velocities = vec![[0.0; 3]; n];
    snap.forces = vec![[0.0; 3]; n];
    snap.potential_energies = vec![0.0; n];
    snap.types = vec![0; n];
    snap.orig_ids = (0..n as u32).collect();
    snap.local_counts = vec![0.0; n];
    snap
}

fn default_test_config(
    is_3d: bool,
    boundary: BoundaryMode,
    box_size: [f32; 3],
) -> SimulationConfig {
    let mut cfg = SimulationConfig::default();
    cfg.simulation.three_dimensions = is_3d;
    cfg.simulation.boundary = boundary;
    cfg.simulation.size = BoxSize {
        width: box_size[0],
        height: box_size[1],
        depth: box_size[2],
    };
    cfg.particles = vec![SpeciesSpec {
        name: "Alpha".to_string(),
        def: ParticleDef::default(),
    }];
    cfg
}

#[test]
fn test_order_2d_square_and_hex_lattices() {
    // 1) 2D ideal square lattice (10x10, spacing = 2.0, PBC)
    let a = 2.0f32;
    let nx = 10usize;
    let ny = 10usize;
    let mut sq_pos = Vec::with_capacity(nx * ny);
    for iy in 0..ny {
        for ix in 0..nx {
            sq_pos.push([ix as f32 * a + 1.0, iy as f32 * a + 1.0, 0.0]);
        }
    }
    let sq_snap = make_snapshot_from_positions(
        sq_pos,
        false,
        BoundaryMode::Periodic,
        [nx as f32 * a, ny as f32 * a, 0.0],
    );
    let sq_order = compute_order_metrics(&sq_snap, None);
    assert!(
        sq_order.psi4_global > 0.99,
        "expected psi4_global > 0.99 for square lattice, got {}",
        sq_order.psi4_global
    );
    assert!(
        sq_order.psi6_global < 0.05,
        "expected psi6_global < 0.05 for square lattice, got {}",
        sq_order.psi6_global
    );

    // 2) 2D ideal hexagonal (triangular) lattice (10x10, even ny for PBC!)
    let mut hex_pos = Vec::with_capacity(nx * ny);
    let row_h = a * (3.0f32).sqrt() * 0.5;
    for iy in 0..ny {
        let x_off = if iy % 2 == 1 { 0.5 * a } else { 0.0 };
        for ix in 0..nx {
            hex_pos.push([ix as f32 * a + x_off + 0.5, iy as f32 * row_h + 0.5, 0.0]);
        }
    }
    let hex_snap = make_snapshot_from_positions(
        hex_pos,
        false,
        BoundaryMode::Periodic,
        [nx as f32 * a, ny as f32 * row_h, 0.0],
    );
    let hex_order = compute_order_metrics(&hex_snap, None);
    assert!(
        hex_order.psi6_global > 0.99,
        "expected psi6_global > 0.99 for hex lattice, got {}",
        hex_order.psi6_global
    );
    assert!(
        hex_order.psi4_global < 0.05,
        "expected psi4_global < 0.05 for hex lattice, got {}",
        hex_order.psi4_global
    );
}

#[test]
fn test_order_3d_tetrahedral_and_fcc_and_orig_id_remap() {
    // 1) Isolated 5-atom regular tetrahedral cluster (center + 4 vertices)
    let r_bond = 2.0f32;
    let s = r_bond / (3.0f32).sqrt();
    let c = [50.0, 50.0, 50.0];
    let tet_pos = vec![
        c,
        [c[0] + s, c[1] + s, c[2] + s],
        [c[0] + s, c[1] - s, c[2] - s],
        [c[0] - s, c[1] + s, c[2] - s],
        [c[0] - s, c[1] - s, c[2] + s],
    ];
    let mut tet_snap =
        make_snapshot_from_positions(tet_pos, true, BoundaryMode::SoftWall, [100.0, 100.0, 100.0]);
    // Permute orig_ids to test by_orig_id remapping
    tet_snap.orig_ids = vec![4, 1, 3, 0, 2];
    let tet_order = compute_order_metrics(&tet_snap, Some(2.5));
    let expected_tet_q4 = (21.0f32).sqrt() / 9.0; // ~0.509175
    let expected_tet_q6 = 0.628_539_4f32;
    assert!(
        (tet_order.per_particle_q4[0] - expected_tet_q4).abs() < 1e-4,
        "tetrahedral center q4: got {}, expected {}",
        tet_order.per_particle_q4[0],
        expected_tet_q4
    );
    assert!(
        (tet_order.per_particle_q6[0] - expected_tet_q6).abs() < 1e-4,
        "tetrahedral center q6: got {}, expected {}",
        tet_order.per_particle_q6[0],
        expected_tet_q6
    );
    let q6_remapped = tet_order.by_orig_id(&tet_snap, OrderKind::Q6);
    assert!((q6_remapped[4] - tet_order.per_particle_q6[0]).abs() < 1e-6);

    // 2) Periodic 3D diamond lattice (2x2x2 unit cells = 64 atoms, every atom has 4 tet bonds)
    let a_dia = 4.0f32;
    let basis = [
        [0.0, 0.0, 0.0],
        [0.0, 0.5, 0.5],
        [0.5, 0.0, 0.5],
        [0.5, 0.5, 0.0],
        [0.25, 0.25, 0.25],
        [0.25, 0.75, 0.75],
        [0.75, 0.25, 0.75],
        [0.75, 0.75, 0.25],
    ];
    let mut dia_pos = Vec::new();
    for iz in 0..2 {
        for iy in 0..2 {
            for ix in 0..2 {
                for b in &basis {
                    dia_pos.push([
                        (ix as f32 + b[0]) * a_dia,
                        (iy as f32 + b[1]) * a_dia,
                        (iz as f32 + b[2]) * a_dia,
                    ]);
                }
            }
        }
    }
    let dia_snap = make_snapshot_from_positions(
        dia_pos,
        true,
        BoundaryMode::Periodic,
        [2.0 * a_dia, 2.0 * a_dia, 2.0 * a_dia],
    );
    let dia_order = compute_order_metrics(&dia_snap, None);
    assert!(
        (dia_order.q4_global - expected_tet_q4).abs() < 1e-4,
        "diamond q4_global: got {}, expected {}",
        dia_order.q4_global,
        expected_tet_q4
    );
    assert!(
        (dia_order.q6_global - expected_tet_q6).abs() < 1e-4,
        "diamond q6_global: got {}, expected {}",
        dia_order.q6_global,
        expected_tet_q6
    );

    // 3) 3D FCC 13-atom cluster + periodic 4x4x4 FCC crystal (256 atoms)
    let fcc_nn = SQRT_2; // for conventional cell a = 2.0
    let mut fcc_cluster = vec![[50.0, 50.0, 50.0]];
    for (dx, dy, dz) in [
        (1.0, 1.0, 0.0),
        (1.0, -1.0, 0.0),
        (-1.0, 1.0, 0.0),
        (-1.0, -1.0, 0.0),
        (1.0, 0.0, 1.0),
        (1.0, 0.0, -1.0),
        (-1.0, 0.0, 1.0),
        (-1.0, 0.0, -1.0),
        (0.0, 1.0, 1.0),
        (0.0, 1.0, -1.0),
        (0.0, -1.0, 1.0),
        (0.0, -1.0, -1.0),
    ] {
        fcc_cluster.push([50.0 + dx, 50.0 + dy, 50.0 + dz]);
    }
    let fcc_cluster_snap = make_snapshot_from_positions(
        fcc_cluster,
        true,
        BoundaryMode::SoftWall,
        [100.0, 100.0, 100.0],
    );
    let fcc_c_order = compute_order_metrics(&fcc_cluster_snap, Some(fcc_nn * 1.2));
    assert!((fcc_c_order.per_particle_q4[0] - 0.190_941).abs() < 1e-4);
    assert!((fcc_c_order.per_particle_q6[0] - 0.574_524).abs() < 1e-4);

    let a_fcc = 2.0f32;
    let fcc_basis = [
        [0.0, 0.0, 0.0],
        [0.0, 0.5, 0.5],
        [0.5, 0.0, 0.5],
        [0.5, 0.5, 0.0],
    ];
    let mut fcc_pos = Vec::new();
    for iz in 0..4 {
        for iy in 0..4 {
            for ix in 0..4 {
                for b in &fcc_basis {
                    fcc_pos.push([
                        (ix as f32 + b[0]) * a_fcc,
                        (iy as f32 + b[1]) * a_fcc,
                        (iz as f32 + b[2]) * a_fcc,
                    ]);
                }
            }
        }
    }
    let fcc_snap = make_snapshot_from_positions(
        fcc_pos,
        true,
        BoundaryMode::Periodic,
        [4.0 * a_fcc, 4.0 * a_fcc, 4.0 * a_fcc],
    );
    let fcc_order = compute_order_metrics(&fcc_snap, None);
    assert!(
        (fcc_order.q4_global - 0.190_941).abs() < 1e-4,
        "FCC q4_global: got {}",
        fcc_order.q4_global
    );
    assert!(
        (fcc_order.q6_global - 0.574_524).abs() < 1e-4,
        "FCC q6_global: got {}",
        fcc_order.q6_global
    );

    // Species filter excludes all unmatched species cleanly
    let filtered = compute_order_metrics_with_options(
        &fcc_snap,
        &OrderOptions {
            cutoff: None,
            species_filter: Some(vec![99]),
        },
    );
    assert_eq!(filtered.q6_global, 0.0);
}

#[test]
fn test_rdf_uniform_random_gas_2d_and_3d_and_sampled() {
    let mut rng = TestRng::new(42);

    // 2D uniform gas (4000 particles in 100x100 PBC)
    let n_2d = 4000;
    let pos_2d: Vec<[f32; 3]> = (0..n_2d)
        .map(|_| [rng.gen_range(0.0, 100.0), rng.gen_range(0.0, 100.0), 0.0])
        .collect();
    let mut snap_2d =
        make_snapshot_from_positions(pos_2d, false, BoundaryMode::Periodic, [100.0, 100.0, 0.0]);
    snap_2d.species_names = vec!["GasA".to_string(), "GasB".to_string()];
    snap_2d.species_masses = vec![1.0, 1.0];
    snap_2d.species_radii = vec![0.5, 0.5];
    snap_2d.types = (0..n_2d).map(|i| (i % 2) as u32).collect();
    let cfg_2d = default_test_config(false, BoundaryMode::Periodic, [100.0, 100.0, 0.0]);
    let rdf_2d = compute_rdf(&snap_2d, &cfg_2d, 12.0, 24);
    assert_eq!(rdf_2d.r_bins.len(), 24);
    assert_eq!(rdf_2d.pair_gr.len(), 3); // GasA-GasA, GasA-GasB, GasB-GasB
    for &g in &rdf_2d.total_gr[4..] {
        assert!(
            (g - 1.0).abs() < 0.08,
            "2D uniform gas g(r) expected near 1.0, got {g}"
        );
    }
    for (_, pair_vals) in &rdf_2d.pair_gr {
        for &g in &pair_vals[6..] {
            assert!(
                (g - 1.0).abs() < 0.12,
                "2D uniform gas pair g(r) expected near 1.0, got {g}"
            );
        }
    }

    // 3D uniform gas with N > 8000 (tests center sampling cap and 3D shell normalization)
    let n_3d = 9500;
    let pos_3d: Vec<[f32; 3]> = (0..n_3d)
        .map(|_| {
            [
                rng.gen_range(0.0, 50.0),
                rng.gen_range(0.0, 50.0),
                rng.gen_range(0.0, 50.0),
            ]
        })
        .collect();
    let snap_3d =
        make_snapshot_from_positions(pos_3d, true, BoundaryMode::Periodic, [50.0, 50.0, 50.0]);
    let cfg_3d = default_test_config(true, BoundaryMode::Periodic, [50.0, 50.0, 50.0]);
    let rdf_3d = compute_rdf(&snap_3d, &cfg_3d, 10.0, 20);
    assert_eq!(rdf_3d.r_bins.len(), 20);
    for &g in &rdf_3d.total_gr[5..] {
        assert!(
            (g - 1.0).abs() < 0.08,
            "3D uniform gas g(r) expected near 1.0, got {g}"
        );
    }
}

#[test]
fn test_dbscan_clustering_universal_and_pbc() {
    // Non-monomer species ("Silica", "Oxygen", "Water") + cluster wrapping across PBC!
    let positions = vec![
        // Cluster A (size 4) wrapping across x=0 / x=100 Periodic boundary!
        [0.5, 50.0, 0.0],
        [99.5, 50.0, 0.0],
        [0.5, 51.0, 0.0],
        [99.5, 51.0, 0.0],
        // Cluster B (size 3) inside box
        [40.0, 40.0, 0.0],
        [41.0, 40.0, 0.0],
        [40.5, 41.0, 0.0],
        // Noise (2 isolated points too far apart)
        [75.0, 75.0, 0.0],
        [20.0, 80.0, 0.0],
    ];
    let mut snap = make_snapshot_from_positions(
        positions,
        false,
        BoundaryMode::Periodic,
        [100.0, 100.0, 0.0],
    );
    snap.species_names = vec![
        "Silica".to_string(),
        "Oxygen".to_string(),
        "Water".to_string(),
    ];
    snap.types = vec![0, 1, 0, 2, 1, 1, 2, 0, 2];
    snap.orig_ids = vec![8, 3, 5, 1, 7, 2, 6, 4, 0];

    // 1) species_filter: None on non-monomer species works without error
    let res_all = dbscan_clusters(
        &snap,
        &ClusterOptions {
            species_filter: None,
            radius: 1.6,
            min_points: 3,
        },
    );
    assert_eq!(res_all.num_clusters, 2);
    assert_eq!(res_all.sizes, vec![4, 3]);
    assert_eq!(res_all.largest_cluster, 4);
    assert_eq!(res_all.noise_count, 2);
    assert!((res_all.mean_size - 3.5).abs() < 1e-6);
    assert_eq!(res_all.size_histogram, vec![(3, 1), (4, 1)]);
    // Verify PBC cluster A members all share cluster 0 by orig_id
    assert_eq!(res_all.assignments_by_orig_id[8], 0);
    assert_eq!(res_all.assignments_by_orig_id[3], 0);
    assert_eq!(res_all.assignments_by_orig_id[5], 0);
    assert_eq!(res_all.assignments_by_orig_id[1], 0);
    // Noise points are -1
    assert_eq!(res_all.assignments_by_orig_id[4], -1);
    assert_eq!(res_all.assignments_by_orig_id[0], -1);

    // 2) Filter to species 1 ("Oxygen") only: indices 1, 4, 5 -> 2 near 40,40 (too small for min_points=3)
    let res_sp1 = dbscan_clusters(
        &snap,
        &ClusterOptions {
            species_filter: Some(vec![1]),
            radius: 1.6,
            min_points: 3,
        },
    );
    assert_eq!(res_sp1.num_clusters, 0);
    assert_eq!(res_sp1.noise_count, 3);
}

#[test]
fn test_thermo_velocity_and_msd() {
    // 1) Thermo 2D vs 3D DOF and virial pressure + ThermoHistory bounding
    let mut snap2 = make_snapshot_from_positions(
        vec![[10.0, 10.0, 0.0], [20.0, 20.0, 0.0]],
        false,
        BoundaryMode::Periodic,
        [100.0, 100.0, 0.0],
    );
    snap2.species_names = vec!["A".to_string(), "B".to_string()];
    snap2.species_masses = vec![1.0, 2.0];
    snap2.types = vec![0, 1];
    snap2.velocities = vec![[2.0, 0.0, 99.0], [0.0, 1.0, 99.0]]; // z must be ignored in 2D
    snap2.potential_energies = vec![-1.5, -2.5];
    snap2.step = 10;
    snap2.sim_time = 0.5;

    let mut cfg = default_test_config(false, BoundaryMode::Periodic, [100.0, 100.0, 0.0]);
    cfg.particles = vec![
        SpeciesSpec {
            name: "A".into(),
            def: ParticleDef {
                mass: 1.0,
                ..Default::default()
            },
        },
        SpeciesSpec {
            name: "B".into(),
            def: ParticleDef {
                mass: 2.0,
                ..Default::default()
            },
        },
    ];

    let tp = compute_thermo(&snap2, &cfg, 100.0);
    // KE = 0.5*1*4 + 0.5*2*1 = 3.0; dof = 2*2 = 4 => T = 2*3/4 = 1.5
    assert!((tp.kinetic_energy - 3.0).abs() < 1e-5);
    assert!((tp.potential_energy - (-4.0)).abs() < 1e-5);
    assert!((tp.total_energy - (-1.0)).abs() < 1e-5);
    assert!((tp.temperature - 1.5).abs() < 1e-5);
    assert!((tp.msqv - 2.5).abs() < 1e-5);
    assert!((tp.per_species_msqv[0] - 4.0).abs() < 1e-5);
    assert!((tp.per_species_msqv[1] - 1.0).abs() < 1e-5);
    // P = (2*3 + 100) / (2 * 10000) = 106 / 20000 = 0.0053
    assert!((tp.pressure - 0.0053).abs() < 1e-6);

    let mut hist = ThermoHistory::new(2);
    hist.push(tp.clone());
    hist.push(tp.clone());
    hist.push(tp);
    assert_eq!(hist.points().len(), 2);
    assert!(hist.latest().is_some());
    hist.clear();
    assert!(hist.points().is_empty());

    // 2) Velocity histogram + Maxwell-Boltzmann 2D & 3D normalization & match
    let mut rng = TestRng::new(7);
    let temp = 2.0f32;
    let n_vel = 8000;
    let sigma = temp.sqrt();

    let mut snap2_vel = make_snapshot_from_positions(
        vec![[0.0; 3]; n_vel],
        false,
        BoundaryMode::Periodic,
        [100.0, 100.0, 0.0],
    );
    snap2_vel.velocities = (0..n_vel)
        .map(|_| [rng.normal() * sigma, rng.normal() * sigma, 0.0])
        .collect();
    let vhist2 = compute_velocity_histogram(&snap2_vel, 40);
    let dv2 = vhist2.bin_centers[1] - vhist2.bin_centers[0];
    let int_hist2: f32 = vhist2.densities.iter().map(|&d| d * dv2).sum();
    let int_mb2: f32 = vhist2.maxwell_boltzmann.iter().map(|&d| d * dv2).sum();
    assert!((int_hist2 - 1.0).abs() < 1e-3);
    assert!((int_mb2 - 1.0).abs() < 0.02);
    let max_diff2 = vhist2
        .densities
        .iter()
        .zip(vhist2.maxwell_boltzmann.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(max_diff2 < 0.05, "2D MB mismatch max_diff={max_diff2}");

    let mut snap3 = make_snapshot_from_positions(
        vec![[0.0; 3]; n_vel],
        true,
        BoundaryMode::Periodic,
        [50.0, 50.0, 50.0],
    );
    snap3.velocities = (0..n_vel)
        .map(|_| {
            [
                rng.normal() * sigma,
                rng.normal() * sigma,
                rng.normal() * sigma,
            ]
        })
        .collect();
    let vhist = compute_velocity_histogram(&snap3, 40);
    let dv = vhist.bin_centers[1] - vhist.bin_centers[0];
    let integral_hist: f32 = vhist.densities.iter().map(|&d| d * dv).sum();
    let integral_mb: f32 = vhist.maxwell_boltzmann.iter().map(|&d| d * dv).sum();
    assert!((integral_hist - 1.0).abs() < 1e-3);
    assert!((integral_mb - 1.0).abs() < 0.02);
    let max_diff = vhist
        .densities
        .iter()
        .zip(vhist.maxwell_boltzmann.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(max_diff < 0.04, "MB mismatch max_diff={max_diff}");

    // 3) MSD tracker with shuffled orig_ids
    let mut msd_snap0 = make_snapshot_from_positions(
        vec![[0.0, 0.0, 0.0], [10.0, 10.0, 0.0]],
        false,
        BoundaryMode::Periodic,
        [100.0, 100.0, 0.0],
    );
    msd_snap0.orig_ids = vec![10, 20];
    msd_snap0.sim_time = 1.0;

    let mut tracker = MsdTracker::new();
    tracker.reset(&msd_snap0);

    // Shuffle snapshot order in step 1 and move particle 10 by (3, 4) and particle 20 by (0, 0)
    let mut msd_snap1 = make_snapshot_from_positions(
        vec![[10.0, 10.0, 0.0], [3.0, 4.0, 0.0]],
        false,
        BoundaryMode::Periodic,
        [100.0, 100.0, 0.0],
    );
    msd_snap1.orig_ids = vec![20, 10];
    msd_snap1.sim_time = 3.0; // dt_elapsed = 2.0

    let pt = tracker.sample(&msd_snap1);
    // MSD = (0 + 25) / 2 = 12.5; D = 12.5 / (2 * 2 * 2.0) = 1.5625
    assert!((pt.msd - 12.5).abs() < 1e-5);
    assert!((pt.diffusion_coeff - 1.5625).abs() < 1e-5);
    assert_eq!(tracker.history().len(), 1);
}

#[test]
fn test_bonds_detection_skips_pbc_wrapped_edges() {
    let mut cfg = default_test_config(false, BoundaryMode::Periodic, [10.0, 10.0, 0.0]);
    cfg.bond_rules.push(BondRule {
        pair: "Alpha-Alpha".into(),
        cutoff: 2.0,
        style: BondStyle::Solid,
        color: None,
        radius: None,
    });
    let snap = make_snapshot_from_positions(
        vec![
            [1.0, 5.0, 0.0],
            [2.2, 5.0, 0.0], // intra-box bond length 1.2
            [9.5, 5.0, 0.0], // MIC distance 1.5 to particle 0, but wraps across x=0/10!
        ],
        false,
        BoundaryMode::Periodic,
        [10.0, 10.0, 0.0],
    );
    let bonds = detect_bonds(&snap, &cfg);
    assert_eq!(bonds.len(), 1);
    assert_eq!((bonds[0].a, bonds[0].b), (0, 1));
    assert!((bonds[0].length - 1.2).abs() < 1e-5);
}

#[test]
fn test_exports_xyz_csv_json_roundtrip_and_cleanup() {
    let dir =
        std::env::temp_dir().join(format!("hive_analytics_test_{}_{}", std::process::id(), 42));
    let xyz_path = dir.join("traj.xyz");
    let thermo_path = dir.join("thermo.csv");
    let clusters_path = dir.join("clusters.csv");
    let json_path = dir.join("summary.json");

    let mut snap = make_snapshot_from_positions(
        vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]],
        true,
        BoundaryMode::Periodic,
        [20.0, 20.0, 20.0],
    );
    snap.species_names = vec!["O".into(), "H".into()];
    snap.types = vec![0, 1];
    snap.velocities = vec![[0.1, 0.2, 0.3], [-0.1, -0.2, -0.3]];
    snap.forces = vec![[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]];
    snap.step = 5;
    snap.sim_time = 0.25;

    let cfg = default_test_config(true, BoundaryMode::Periodic, [20.0, 20.0, 20.0]);
    write_extended_xyz(&xyz_path, &snap, &cfg, None, None, false).unwrap();
    snap.step = 10;
    snap.sim_time = 0.50;
    write_extended_xyz(&xyz_path, &snap, &cfg, None, None, true).unwrap();

    let xyz_text = std::fs::read_to_string(&xyz_path).unwrap();
    let lines: Vec<&str> = xyz_text.lines().collect();
    assert_eq!(lines.len(), 8); // 2 frames * (1 count + 1 comment + 2 atoms)
    assert_eq!(lines[0], "2");
    assert!(lines[1].contains("Lattice=\"20.000000"));
    assert!(lines[1].contains("Properties=species:S:1:pos:R:3:velo:R:3:force:R:3:id:I:1"));
    assert!(lines[2].starts_with("O 1.000000 2.000000 3.000000"));
    assert_eq!(lines[4], "2");

    let mut hist = ThermoHistory::new(16);
    hist.push(compute_thermo(&snap, &cfg, 1.0));
    write_thermo_csv(&thermo_path, &hist, &snap.species_names).unwrap();
    let thermo_text = std::fs::read_to_string(&thermo_path).unwrap();
    assert!(thermo_text.starts_with(
        "step,time,kinetic_energy,potential_energy,total_energy,temperature,msqv,pressure"
    ));
    assert_eq!(thermo_text.lines().count(), 2);

    let cres = dbscan_clusters(
        &snap,
        &ClusterOptions {
            species_filter: None,
            radius: 1.0,
            min_points: 2,
        },
    );
    write_clusters_csv(&clusters_path, &cres).unwrap();
    let cl_text = std::fs::read_to_string(&clusters_path).unwrap();
    assert!(cl_text.starts_with("orig_id,cluster_id,cluster_size"));
    assert_eq!(cl_text.lines().count(), 3);

    let summary = serde_json::json!({
        "particles": snap.len(),
        "step": snap.step,
        "species": snap.species_names,
    });
    write_summary_json(&json_path, &summary).unwrap();
    let parsed: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
    assert_eq!(parsed["particles"], 2);
    assert_eq!(parsed["step"], 10);

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn test_edge_cases_empty_and_small_counts() {
    let mut rng = TestRng::new(99);
    for count in [0usize, 1, 7, 31] {
        let positions: Vec<[f32; 3]> = (0..count)
            .map(|_| [rng.gen_range(0.0, 20.0), rng.gen_range(0.0, 20.0), 0.0])
            .collect();
        let snap = make_snapshot_from_positions(
            positions,
            false,
            BoundaryMode::SoftWall,
            [20.0, 20.0, 0.0],
        );
        let cfg = default_test_config(false, BoundaryMode::SoftWall, [20.0, 20.0, 0.0]);
        let tp = compute_thermo(&snap, &cfg, 0.0);
        assert!(tp.temperature.is_finite() && tp.pressure.is_finite());

        let vh = compute_velocity_histogram(&snap, 16);
        assert!(vh.mean_speed.is_finite() && vh.rms_speed.is_finite());

        let rdf = compute_rdf(&snap, &cfg, 5.0, 10);
        assert!(rdf.total_gr.iter().all(|v| v.is_finite()));

        let ord = compute_order_metrics(&snap, None);
        assert_eq!(ord.per_particle_psi6.len(), count);
        assert!(ord.psi6_global.is_finite());

        let cl = dbscan_clusters(&snap, &ClusterOptions::default());
        assert_eq!(cl.assignments_by_orig_id.len(), count);

        let bonds = detect_bonds(&snap, &cfg);
        assert!(bonds.is_empty());

        let mut msd = MsdTracker::new();
        let pt = msd.sample(&snap);
        assert!(pt.msd.is_finite() && pt.diffusion_coeff.is_finite());
    }
}

#[test]
fn test_curve_csv_writers_headers_rows_and_sanitization() {
    let dir = std::env::temp_dir().join(format!(
        "hive_analytics_curves_{}_{}",
        std::process::id(),
        101
    ));

    // 1. Velocity histogram CSV
    let speeds_path = dir.join("speeds.csv");
    let vh = VelocityHistogram {
        bin_centers: vec![0.5, 1.5, 2.5],
        densities: vec![0.2, 0.5, 0.3],
        maxwell_boltzmann: vec![0.18, 0.49, 0.31],
        mean_speed: 1.5,
        rms_speed: 1.7,
    };
    write_velocity_csv(&speeds_path, &vh).unwrap();
    let speeds_text = std::fs::read_to_string(&speeds_path).unwrap();
    let lines: Vec<&str> = speeds_text.lines().collect();
    assert_eq!(lines[0], "speed_bin,density,maxwell_boltzmann");
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[1], "0.500000,0.200000,0.180000");

    // 2. RDF CSV with pair name sanitization
    let rdf_path = dir.join("rdf.csv");
    let rdf = RdfResult {
        r_bins: vec![0.5, 1.0],
        total_gr: vec![0.1, 2.4],
        pair_gr: vec![
            ("Water O-Water O".into(), vec![0.2, 2.5]),
            ("\"Na+\", 'Cl-'".into(), vec![0.0, 1.8]),
            ("   ".into(), vec![0.3, 0.4]),
        ],
    };
    write_rdf_csv(&rdf_path, &rdf).unwrap();
    let rdf_text = std::fs::read_to_string(&rdf_path).unwrap();
    let lines: Vec<&str> = rdf_text.lines().collect();
    assert_eq!(lines[0], "r,total_gr,Water_O-Water_O,Na+_Cl-,pair_2");
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[2].split(',').count(), 5);

    // 3. MSD CSV
    let msd_path = dir.join("msd.csv");
    let msd_pts = vec![
        MsdPoint {
            time: 0.0,
            msd: 0.0,
            diffusion_coeff: 0.0,
        },
        MsdPoint {
            time: 1.25,
            msd: 4.5,
            diffusion_coeff: 0.9,
        },
    ];
    write_msd_csv(&msd_path, &msd_pts).unwrap();
    let msd_text = std::fs::read_to_string(&msd_path).unwrap();
    let lines: Vec<&str> = msd_text.lines().collect();
    assert_eq!(lines[0], "time,msd,diffusion_coeff");
    assert_eq!(lines.len(), 3);

    // 4. Order history CSV (2D -> psi6, 3D -> q6)
    let ord_2d_path = dir.join("order_2d.csv");
    let ord_3d_path = dir.join("order_3d.csv");
    let ord_hist = vec![[0.0, 0.42], [1.0, 0.78]];
    write_order_history_csv(&ord_2d_path, &ord_hist, false).unwrap();
    write_order_history_csv(&ord_3d_path, &ord_hist, true).unwrap();
    let ord_2d = std::fs::read_to_string(&ord_2d_path).unwrap();
    let ord_3d = std::fs::read_to_string(&ord_3d_path).unwrap();
    assert_eq!(ord_2d.lines().next().unwrap(), "time,psi6");
    assert_eq!(ord_2d.lines().count(), 3);
    assert_eq!(ord_3d.lines().next().unwrap(), "time,q6");
    assert_eq!(ord_3d.lines().count(), 3);

    // 5. Structure factor CSV
    let sq_path = dir.join("sq.csv");
    let sq = StructureFactor {
        q: vec![1.0, 2.0, 3.0],
        s: vec![0.8, 2.7, 1.1],
        peak: Some((2.0, 2.7)),
    };
    write_structure_factor_csv(&sq_path, &sq).unwrap();
    let sq_text = std::fs::read_to_string(&sq_path).unwrap();
    let lines: Vec<&str> = sq_text.lines().collect();
    assert_eq!(lines[0], "q,s_q");
    assert_eq!(lines.len(), 4);

    // 6. Density profile CSV with species sanitization
    let density_path = dir.join("density.csv");
    let prof = DensityProfile {
        axis: 0,
        centers: vec![2.5, 7.5],
        total: vec![0.5, 0.7],
        per_species: vec![
            ("Heavy \"A\", 1".into(), vec![0.2, 0.5]),
            ("".into(), vec![0.3, 0.2]),
        ],
        segregation: 0.25,
    };
    write_density_profile_csv(&density_path, &prof).unwrap();
    let density_text = std::fs::read_to_string(&density_path).unwrap();
    let lines: Vec<&str> = density_text.lines().collect();
    assert_eq!(lines[0], "position,total_density,Heavy_A_1,species_1");
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[1].split(',').count(), 4);

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn test_thermo_csv_species_name_sanitization_and_fallback() {
    let dir = std::env::temp_dir().join(format!(
        "hive_analytics_thermo_names_{}_{}",
        std::process::id(),
        102
    ));
    let path = dir.join("thermo_named.csv");

    let mut snap = make_snapshot_from_positions(
        vec![[1.0, 1.0, 0.0], [2.0, 2.0, 0.0], [3.0, 3.0, 0.0]],
        false,
        BoundaryMode::Periodic,
        [10.0, 10.0, 0.0],
    );
    snap.types = vec![0, 1, 2];
    snap.species_names = vec!["Alpha, \"1\"".into(), "   ".into(), "Gamma".into()];
    snap.species_masses = vec![1.0, 1.0, 1.0];
    let cfg = default_test_config(false, BoundaryMode::Periodic, [10.0, 10.0, 0.0]);
    let mut hist = ThermoHistory::new(8);
    hist.push(compute_thermo(&snap, &cfg, 0.0));

    // Pass only 2 species names (one with comma/quotes, one blank) so index 2 tests missing fallback.
    let names = vec!["Alpha, \"1\"".to_string(), "   ".to_string()];
    write_thermo_csv(&path, &hist, &names).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let header = text.lines().next().unwrap();
    assert_eq!(
        header,
        "step,time,kinetic_energy,potential_energy,total_energy,temperature,msqv,pressure,Alpha_1_msqv,species_1_msqv,species_2_msqv"
    );

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn test_extended_xyz_2d_and_3d_with_and_without_optional_properties() {
    let dir = std::env::temp_dir().join(format!(
        "hive_analytics_xyz_enriched_{}_{}",
        std::process::id(),
        103
    ));

    // --- 2D snapshot with order and clusters ---
    let mut snap2d = make_snapshot_from_positions(
        vec![[1.0, 2.0, 0.0], [2.0, 2.0, 0.0], [1.5, 2.866, 0.0]],
        false,
        BoundaryMode::Periodic,
        [20.0, 20.0, 0.0],
    );
    snap2d.species_names = vec!["Atom \"A\", 1".into()];
    snap2d.potential_energies = vec![-1.5, -1.2, -1.3];
    snap2d.unwrapped_positions = vec![[21.0, 2.0, 0.0], [22.0, 2.0, 0.0], [21.5, 2.866, 0.0]];
    snap2d.local_counts = vec![2.0, 2.0, 2.0];
    let cfg2d = default_test_config(false, BoundaryMode::Periodic, [20.0, 20.0, 0.0]);
    let ord2d = compute_order_metrics(&snap2d, Some(1.5));
    let cl2d = dbscan_clusters(
        &snap2d,
        &ClusterOptions {
            species_filter: None,
            radius: 1.5,
            min_points: 2,
        },
    );

    let xyz2d_full = dir.join("full_2d.xyz");
    write_extended_xyz(
        &xyz2d_full,
        &snap2d,
        &cfg2d,
        Some(&ord2d),
        Some(&cl2d),
        false,
    )
    .unwrap();
    let text = std::fs::read_to_string(&xyz2d_full).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 5);
    assert!(lines[1].contains(
        "Properties=species:S:1:pos:R:3:velo:R:3:force:R:3:id:I:1:potential_energy:R:1:unwrapped_pos:R:3:local_count:R:1:cluster_id:I:1:psi4:R:1:psi6:R:1"
    ));
    assert!(!lines[1].contains(":q4:"));
    assert!(!lines[1].contains(":q6:"));
    // 1 + 3 + 3 + 3 + 1 + 1 + 3 + 1 + 1 + 1 + 1 = 19 whitespace-separated columns
    let cols: Vec<&str> = lines[2].split_whitespace().collect();
    assert_eq!(cols.len(), 19);
    assert_eq!(cols[0], "Atom_A_1");

    // --- 2D snapshot without order/clusters and without optional snapshot vectors ---
    let mut snap2d_min = snap2d.clone();
    snap2d_min.potential_energies.clear();
    snap2d_min.unwrapped_positions.clear();
    snap2d_min.local_counts.clear();
    snap2d_min.cluster_ids = None;
    let xyz2d_min = dir.join("min_2d.xyz");
    write_extended_xyz(&xyz2d_min, &snap2d_min, &cfg2d, None, None, false).unwrap();
    let text_min = std::fs::read_to_string(&xyz2d_min).unwrap();
    let lines_min: Vec<&str> = text_min.lines().collect();
    assert!(lines_min[1].contains("Properties=species:S:1:pos:R:3:velo:R:3:force:R:3:id:I:1 Step="));
    // 1 + 3 + 3 + 3 + 1 = 11 columns
    assert_eq!(lines_min[2].split_whitespace().count(), 11);

    // --- 3D snapshot with order and snapshot.cluster_ids fallback (including u32::MAX -> -1) ---
    let mut snap3d = make_snapshot_from_positions(
        vec![[1.0, 2.0, 3.0], [2.0, 2.0, 3.0], [1.5, 2.8, 3.5]],
        true,
        BoundaryMode::Periodic,
        [20.0, 20.0, 20.0],
    );
    snap3d.potential_energies = vec![-2.0, -2.1, -1.9];
    snap3d.unwrapped_positions = vec![[1.0, 2.0, 23.0], [2.0, 2.0, 23.0], [1.5, 2.8, 23.5]];
    snap3d.local_counts = vec![3.0, 3.0, 2.0];
    snap3d.cluster_ids = Some(vec![0, 0, u32::MAX]);
    let cfg3d = default_test_config(true, BoundaryMode::Periodic, [20.0, 20.0, 20.0]);
    let ord3d = compute_order_metrics(&snap3d, Some(2.0));

    let xyz3d_full = dir.join("full_3d.xyz");
    write_extended_xyz(&xyz3d_full, &snap3d, &cfg3d, Some(&ord3d), None, false).unwrap();
    let text3d = std::fs::read_to_string(&xyz3d_full).unwrap();
    let lines3d: Vec<&str> = text3d.lines().collect();
    assert!(lines3d[1].contains(
        "Properties=species:S:1:pos:R:3:velo:R:3:force:R:3:id:I:1:potential_energy:R:1:unwrapped_pos:R:3:local_count:R:1:cluster_id:I:1:q4:R:1:q6:R:1"
    ));
    assert!(!lines3d[1].contains(":psi4:"));
    assert!(!lines3d[1].contains(":psi6:"));
    let row0: Vec<&str> = lines3d[2].split_whitespace().collect();
    let row2: Vec<&str> = lines3d[4].split_whitespace().collect();
    assert_eq!(row0.len(), 19);
    assert_eq!(row0[16], "0");
    assert_eq!(row2[16], "-1");

    std::fs::remove_dir_all(&dir).unwrap();
}
