use std::time::Instant;

use anyhow::{bail, Result};
use hive_analytics::{
    compute_order_metrics, compute_thermo, dbscan_clusters, ClusterOptions, ClusterResult,
    MsdTracker, OrderMetrics, ThermoHistory,
};
use hive_core::{CpuSimulation, ParticleSnapshot, SimulationConfig};
use hive_gpu::{Camera3D, CameraPreset, GpuSimulation, SceneRenderer, VisualOptions};

use crate::cli::{
    BackendChoice, BenchArgs, CameraPresetChoice, ColorModeChoice, RenderArgs, RunArgs,
};
use crate::config_io::{load_config_source, scale_benchmark_config};
use crate::export_helpers::{
    build_summary_json, save_summary_json, save_thermo_csv, save_xyz, SummaryContext,
};

pub fn to_gpu_camera_preset(p: CameraPresetChoice) -> CameraPreset {
    match p {
        CameraPresetChoice::Iso => CameraPreset::Iso,
        CameraPresetChoice::Xy => CameraPreset::TopXY,
        CameraPresetChoice::Xz => CameraPreset::FrontXZ,
        CameraPresetChoice::Yz => CameraPreset::SideYZ,
    }
}

pub fn default_cluster_radius(cfg: &SimulationConfig) -> f32 {
    if let Some(br) = cfg.bond_rules.first() {
        return br.cutoff.max(1.0);
    }
    (cfg.simulation.min_grid_size * 0.4).clamp(2.0, 8.0)
}

enum SimBackend {
    Gpu(Box<GpuSimulation>),
    Cpu(Box<CpuSimulation>),
}

impl SimBackend {
    fn step(&mut self, passes: u32) {
        match self {
            Self::Gpu(s) => s.step(passes),
            Self::Cpu(s) => s.step(passes),
        }
    }

    fn snapshot(&self) -> ParticleSnapshot {
        match self {
            Self::Gpu(s) => s.readback_snapshot(),
            Self::Cpu(s) => s.snapshot(),
        }
    }

    fn virial(&self) -> f32 {
        match self {
            Self::Gpu(s) => s.readback_stats().sum_virial,
            Self::Cpu(s) => s.stats().sum_virial,
        }
    }

    fn backend_label(&self) -> &'static str {
        match self {
            Self::Gpu(_) => "gpu",
            Self::Cpu(_) => "cpu",
        }
    }
}

fn resolve_thermo_stride(steps: u64, thermo_every: Option<u64>, need_thermo: bool) -> Option<u64> {
    need_thermo.then(|| {
        thermo_every
            .filter(|&k| k > 0)
            .unwrap_or_else(|| (steps / 400).max(1))
    })
}

fn expected_thermo_samples(steps: u64, stride: u64) -> usize {
    let stride = stride.max(1);
    let interior = steps / stride;
    let final_extra = u64::from(steps > 0 && !steps.is_multiple_of(stride));
    let total = 1u64.saturating_add(interior).saturating_add(final_extra);
    usize::try_from(total).unwrap_or(usize::MAX)
}

fn next_scheduled_step(
    done_steps: u64,
    steps: u64,
    thermo_stride: Option<u64>,
    xyz_stride: Option<u64>,
) -> u64 {
    let mut target = steps;
    if let Some(k) = thermo_stride {
        target = target.min(done_steps.saturating_add(k - (done_steps % k)));
    }
    if let Some(k) = xyz_stride {
        target = target.min(done_steps.saturating_add(k - (done_steps % k)));
    }
    target
}

/// Executes the `run` headless simulation subcommand.
pub fn cmd_run(args: RunArgs) -> Result<()> {
    if args.config.is_none() && args.preset.is_none() {
        bail!("`run` requires either <CONFIG_YML> or --preset <id>.");
    }
    let loaded = load_config_source(
        args.config.as_deref(),
        args.preset.as_deref(),
        "01_morse_liquids",
    )?;
    let cfg = loaded.config;

    let mut sim = match args.backend {
        BackendChoice::Gpu => {
            SimBackend::Gpu(Box::new(GpuSimulation::new_headless(&cfg, args.seed)?))
        }
        BackendChoice::Cpu => SimBackend::Cpu(Box::new(CpuSimulation::new(&cfg, args.seed))),
    };

    if let SimBackend::Gpu(ref gs) = sim {
        println!(
            "Running GPU simulation `{}` on `{}` (N={}, steps={})",
            cfg.name,
            gs.adapter_name(),
            cfg.simulation.count,
            args.steps
        );
    } else {
        println!(
            "Running CPU simulation `{}` (N={}, steps={})",
            cfg.name, cfg.simulation.count, args.steps
        );
    }

    let need_thermo_series = args.out_csv.is_some() || args.out_json.is_some();
    let thermo_stride = resolve_thermo_stride(args.steps, args.thermo_every, need_thermo_series);
    let xyz_stride = args
        .out_xyz
        .is_some()
        .then(|| args.xyz_every.filter(|&k| k > 0))
        .flatten();
    let history_cap = thermo_stride.map_or(1, |k| expected_thermo_samples(args.steps, k));
    let mut history = ThermoHistory::new(history_cap);
    let mut msd = MsdTracker::new();
    let mut last_xyz_step: Option<u64> = None;

    if thermo_stride.is_some() || xyz_stride.is_some() {
        let snap0 = sim.snapshot();
        if thermo_stride.is_some() {
            history.push(compute_thermo(&snap0, &cfg, sim.virial()));
            msd.sample(&snap0);
        }
        if xyz_stride.is_some() {
            if let Some(xyz_path) = &args.out_xyz {
                save_xyz(xyz_path, &snap0, &cfg, false)?;
                last_xyz_step = Some(0);
            }
        }
    }

    let t0 = Instant::now();
    let mut done_steps = 0u64;
    while done_steps < args.steps {
        let target_step = next_scheduled_step(done_steps, args.steps, thermo_stride, xyz_stride);
        let chunk = (target_step - done_steps).min(u32::MAX as u64) as u32;
        sim.step(chunk);
        done_steps += chunk as u64;

        let take_thermo =
            thermo_stride.is_some_and(|k| done_steps.is_multiple_of(k) || done_steps == args.steps);
        let take_xyz = xyz_stride.is_some_and(|k| done_steps.is_multiple_of(k));
        if take_thermo || take_xyz {
            let snap = sim.snapshot();
            if take_thermo {
                history.push(compute_thermo(&snap, &cfg, sim.virial()));
                msd.sample(&snap);
            }
            if take_xyz {
                if let Some(xyz_path) = &args.out_xyz {
                    save_xyz(xyz_path, &snap, &cfg, last_xyz_step.is_some())?;
                    last_xyz_step = Some(done_steps);
                }
            }
        }
    }

    let final_snap = sim.snapshot();
    let final_virial = sim.virial();
    let wall_secs = t0.elapsed().as_secs_f64();

    if let Some(xyz_path) = &args.out_xyz {
        if last_xyz_step != Some(final_snap.step) {
            save_xyz(xyz_path, &final_snap, &cfg, last_xyz_step.is_some())?;
        }
        println!("Wrote Extended XYZ: {}", xyz_path.display());
    }

    if let Some(csv_path) = &args.out_csv {
        if history.is_empty() {
            history.push(compute_thermo(&final_snap, &cfg, final_virial));
        }
        save_thermo_csv(csv_path, &history)?;
        println!("Wrote Thermodynamics CSV: {}", csv_path.display());
    }

    let mut computed_order: Option<OrderMetrics> = None;
    let mut computed_clusters: Option<ClusterResult> = None;

    if let Some(json_path) = &args.out_json {
        let ord = compute_order_metrics(&final_snap, None);
        let cl = dbscan_clusters(
            &final_snap,
            &ClusterOptions {
                species_filter: None,
                radius: default_cluster_radius(&cfg),
                min_points: 3,
            },
        );
        let rdf = (final_snap.len() <= 20_000).then(|| {
            let box_min = final_snap.box_size[..if final_snap.is_3d { 3 } else { 2 }]
                .iter()
                .cloned()
                .fold(f32::INFINITY, f32::min);
            hive_analytics::compute_rdf(&final_snap, &cfg, (box_min * 0.45).clamp(4.0, 28.0), 120)
        });
        let summary = build_summary_json(&SummaryContext {
            config: &cfg,
            snapshot: &final_snap,
            history: &history,
            virial: final_virial,
            order: Some(&ord),
            clusters: Some(&cl),
            backend: sim.backend_label(),
            wall_secs: Some(wall_secs),
            msd: Some(msd.history()),
            rdf: rdf.as_ref(),
            annealing: !cfg.annealing.is_empty(),
            equilibration_discard: args.equilibration_discard,
            msd_fit_skip: args.msd_fit_skip,
        });
        save_summary_json(json_path, &summary)?;
        println!("Wrote Summary JSON: {}", json_path.display());
        computed_order = Some(ord);
        computed_clusters = Some(cl);
    }

    if let Some(png_path) = &args.render_png {
        let box_arr = cfg
            .simulation
            .size
            .as_array(cfg.simulation.three_dimensions);
        let cam = Camera3D::for_box(box_arr, cfg.simulation.three_dimensions);
        let vis = VisualOptions {
            show_bonds: !cfg.bond_rules.is_empty(),
            fog_strength: if cfg.simulation.three_dimensions {
                0.14
            } else {
                0.0
            },
            ..Default::default()
        };

        match &mut sim {
            SimBackend::Gpu(gs) => {
                let mut renderer = SceneRenderer::new(gs.device(), wgpu::TextureFormat::Rgba8Unorm);
                renderer.render_to_png(gs, &cam, &vis, args.width, args.height, png_path)?;
            }
            SimBackend::Cpu(_) => {
                let mut gs = GpuSimulation::new_headless(&cfg, args.seed)?;
                let mut left = args.steps;
                while left > 0 {
                    let chunk = left.min(u32::MAX as u64) as u32;
                    gs.step(chunk);
                    left -= chunk as u64;
                }
                let mut renderer = SceneRenderer::new(gs.device(), wgpu::TextureFormat::Rgba8Unorm);
                renderer.render_to_png(&mut gs, &cam, &vis, args.width, args.height, png_path)?;
            }
        }
        println!("Wrote PNG render: {}", png_path.display());
    }

    let latest = history
        .latest()
        .cloned()
        .unwrap_or_else(|| compute_thermo(&final_snap, &cfg, final_virial));
    let _ = (computed_order, computed_clusters);
    println!(
        "Completed {} steps in {:.3}s | T={:.4} | KE={:.2} | PE={:.2} | Etot={:.2}",
        final_snap.step,
        wall_secs,
        latest.temperature,
        latest.kinetic_energy,
        latest.potential_energy,
        latest.total_energy
    );
    Ok(())
}

/// Executes the `bench` subcommand across one or more particle counts.
pub fn cmd_bench(args: BenchArgs) -> Result<()> {
    let loaded = load_config_source(None, args.preset.as_deref(), "10_benchmark_100k")?;
    let base_cfg = loaded.config;

    println!(
        "Benchmarking `{}` ({:?}, {} steps per count)",
        loaded.preset_id.as_deref().unwrap_or(&base_cfg.name),
        args.backend,
        args.steps
    );
    println!(
        "{:<10} {:<8} {:>8} {:>12} {:>12} {:>16}  DEVICE",
        "COUNT", "BACKEND", "STEPS", "WALL (ms)", "ms/step", "M p-steps/s"
    );
    println!("{}", "-".repeat(86));

    for &count in &args.counts {
        let cfg = scale_benchmark_config(&base_cfg, count);
        match args.backend {
            BackendChoice::Gpu => {
                let mut sim = GpuSimulation::new_headless(&cfg, args.seed)?;
                let dev_name = sim.adapter_name().to_string();
                sim.step(5);
                let _ = sim.readback_stats();

                let t0 = Instant::now();
                let mut rem = args.steps;
                while rem > 0 {
                    let c = rem.min(u32::MAX as u64) as u32;
                    sim.step(c);
                    rem -= c as u64;
                }
                // Force full GPU completion before reading wall time
                let _ = sim.readback_stats();
                let secs = t0.elapsed().as_secs_f64();

                let ms = secs * 1000.0;
                let ms_step = ms / args.steps.max(1) as f64;
                let mp_s = (count as f64 * args.steps as f64) / (secs.max(1e-9) * 1e6);
                println!(
                    "{:<10} {:<8} {:>8} {:>12.2} {:>12.4} {:>16.2}  {}",
                    count, "gpu", args.steps, ms, ms_step, mp_s, dev_name
                );
            }
            BackendChoice::Cpu => {
                let mut sim = CpuSimulation::new(&cfg, args.seed);
                sim.step(2);

                let t0 = Instant::now();
                let mut rem = args.steps;
                while rem > 0 {
                    let c = rem.min(u32::MAX as u64) as u32;
                    sim.step(c);
                    rem -= c as u64;
                }
                let secs = t0.elapsed().as_secs_f64();

                let ms = secs * 1000.0;
                let ms_step = ms / args.steps.max(1) as f64;
                let mp_s = (count as f64 * args.steps as f64) / (secs.max(1e-9) * 1e6);
                println!(
                    "{:<10} {:<8} {:>8} {:>12.2} {:>12.4} {:>16.2}  CPU (Rayon)",
                    count, "cpu", args.steps, ms, ms_step, mp_s
                );
            }
        }
    }

    Ok(())
}

/// Executes the `render` subcommand producing a high-resolution offscreen PNG.
pub fn cmd_render(args: RenderArgs) -> Result<()> {
    if args.config.is_none() && args.preset.is_none() {
        bail!("`render` requires either <CONFIG_YML> or --preset <id>.");
    }
    let loaded = load_config_source(
        args.config.as_deref(),
        args.preset.as_deref(),
        "03_water_hexagonal_ice",
    )?;
    let cfg = loaded.config;
    let is_3d = cfg.simulation.three_dimensions;
    let box_arr = cfg.simulation.size.as_array(is_3d);

    let mut sim = GpuSimulation::new_headless(&cfg, args.seed)?;
    let t0 = Instant::now();
    let mut rem = args.steps;
    while rem > 0 {
        let c = rem.min(u32::MAX as u64) as u32;
        sim.step(c);
        rem -= c as u64;
    }

    match args.color_mode {
        ColorModeChoice::Cluster => {
            let snap = sim.readback_snapshot();
            let cl = dbscan_clusters(
                &snap,
                &ClusterOptions {
                    species_filter: None,
                    radius: default_cluster_radius(&cfg),
                    min_points: 3,
                },
            );
            sim.upload_clusters(&cl.assignments_by_orig_id);
        }
        ColorModeChoice::Order => {
            let snap = sim.readback_snapshot();
            let ord = compute_order_metrics(&snap, None);
            sim.upload_order_params(&ord.primary_by_orig_id(&snap));
        }
        _ => {}
    }

    let mut cam = Camera3D::for_box(box_arr, is_3d);
    if let Some(cp) = args.camera {
        cam.apply_preset(to_gpu_camera_preset(cp), box_arr, is_3d);
    }

    let mut vis = VisualOptions {
        color_mode: args.color_mode.to_gpu(),
        colormap: args.colormap.to_gpu(),
        show_bonds: args.bonds,
        show_box: true,
        fog_strength: if is_3d { 0.14 } else { 0.0 },
        background: args.backdrop.to_gpu(),
        ..Default::default()
    };
    if let Some(id) = &args.theme {
        let theme = crate::ui::themes::find_theme(id).ok_or_else(|| {
            anyhow::anyhow!("unknown theme `{id}`; `particle-hive-rs themes` lists them")
        })?;
        let appearance = crate::ui::themes::AppearanceState {
            theme_id: theme.id.to_string(),
            ..Default::default()
        };
        // Patterns are sized for a ~1440p window; scale them with the render.
        let style = appearance.backdrop_style((args.height as f32 / 1080.0).max(0.5));
        vis.background_color = [style.stops[1][0], style.stops[1][1], style.stops[1][2], 1.0];
        vis.background = hive_gpu::SceneBackground::Styled(style);
    }

    let mut renderer = SceneRenderer::new(sim.device(), wgpu::TextureFormat::Rgba8Unorm);
    renderer.render_to_png(&mut sim, &cam, &vis, args.width, args.height, &args.out)?;

    println!(
        "Rendered `{}` ({}x{}, N={}, steps={}, mode={:?}, bonds={}) -> {} in {:.2}s on `{}`",
        cfg.name,
        args.width,
        args.height,
        sim.particle_count(),
        sim.step_count(),
        args.color_mode,
        args.bonds,
        args.out.display(),
        t0.elapsed().as_secs_f64(),
        sim.adapter_name(),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::cli::{BackendChoice, ColorModeChoice, ColormapChoice, RunArgs};
    use crate::export_helpers::{EXPORT_DISCARD, EXPORT_MSD_FIT_SKIP};

    fn temp_test_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "particle_hive_headless_{tag}_{}_{}",
            std::process::id(),
            id
        ));
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    fn tiny_yaml_config() -> &'static str {
        r#"
name: "Tiny Headless Test"
simulation:
  count: 8
  minGridSize: 5.0
  dT: 0.005
  threeDimensions: false
  boundary: periodic
  integrator: velocityVerlet
  thermostat: langevin
  targetVelocity: 2.0
  size:
    width: 20
    height: 20
    depth: 20
particles:
  A:
    color: "38bdf8"
    radius: 0.5
    distribution: 1
"#
    }

    const SMALL_TEST_CONFIG_YAML: &str = r#"
name: "Headless MSD Test"
simulation:
  count: 64
  minGridSize: 12.0
  dT: 0.004
  conversionRate: 100
  maxVelocity: 10.0
  maxForce: 5000.0
  targetVelocity: 2.5
  targetVelocityStrength: 2.0
  threeDimensions: false
  passesPerFrame: 1
  boundary: periodic
  integrator: velocityVerlet
  thermostat: berendsen
  size:
    width: 40
    height: 40
    depth: 40
particles:
  ligand:
    color: "38bdf8"
    radius: 1.35
    distribution: 2
  monomer:
    color: "f43f5e"
    radius: 1.35
    distribution: 1
interactions:
  morse:
    ligand-monomer:
      De: 10.0
      a: 1.2
      re: 2.8
    ligand-ligand:
      De: 2.0
      a: 1.0
      re: 4.5
    monomer-monomer:
      De: 2.0
      a: 1.0
      re: 4.5
"#;

    struct TempFileGuard(PathBuf);

    impl Drop for TempFileGuard {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    fn temp_path(name: &str) -> TempFileGuard {
        TempFileGuard(std::env::temp_dir().join(format!(
            "particle_hive_rs_headless_{}_{}",
            std::process::id(),
            name
        )))
    }

    fn cpu_run_args(config: PathBuf, steps: u64, out_json: PathBuf) -> RunArgs {
        RunArgs {
            config: Some(config),
            preset: None,
            steps,
            backend: BackendChoice::Cpu,
            seed: 42,
            out_xyz: None,
            out_csv: None,
            out_json: Some(out_json),
            render_png: None,
            width: 640,
            height: 480,
            xyz_every: None,
            thermo_every: None,
            equilibration_discard: EXPORT_DISCARD,
            msd_fit_skip: EXPORT_MSD_FIT_SKIP,
        }
    }

    #[test]
    fn color_mode_and_colormap_mappings_cover_all_variants() {
        for m in ColorModeChoice::ALL {
            let gpu_m = m.to_gpu();
            assert_eq!(gpu_m.label(), m.label());
        }
        for c in ColormapChoice::ALL {
            let gpu_c = c.to_gpu();
            assert_eq!(gpu_c.label(), c.label());
        }
    }

    #[test]
    fn thermo_stride_and_expected_samples_calculations() {
        assert_eq!(resolve_thermo_stride(1000, None, false), None);
        assert_eq!(resolve_thermo_stride(1000, Some(5), false), None);
        assert_eq!(resolve_thermo_stride(1000, None, true), Some(2));
        assert_eq!(resolve_thermo_stride(5000, None, true), Some(12));
        assert_eq!(resolve_thermo_stride(100, None, true), Some(1));
        assert_eq!(resolve_thermo_stride(0, None, true), Some(1));
        assert_eq!(resolve_thermo_stride(1000, Some(0), true), Some(2));
        assert_eq!(resolve_thermo_stride(1000, Some(7), true), Some(7));

        assert_eq!(expected_thermo_samples(0, 1), 1);
        assert_eq!(expected_thermo_samples(1000, 2), 501);
        assert_eq!(expected_thermo_samples(5000, 12), 418);
        assert_eq!(expected_thermo_samples(4500, 1), 4501);
        assert_eq!(expected_thermo_samples(5, 10), 2);
    }

    #[test]
    fn xyz_every_500_does_not_starve_thermo_statistics() {
        let dir = temp_test_dir("xyz_every_500");
        let cfg_path = dir.join("tiny.yml");
        let json_path = dir.join("summary.json");
        let xyz_path = dir.join("traj.xyz");
        std::fs::write(&cfg_path, tiny_yaml_config()).expect("write tiny config");

        cmd_run(RunArgs {
            config: Some(cfg_path),
            preset: None,
            steps: 1000,
            backend: BackendChoice::Cpu,
            seed: 42,
            out_xyz: Some(xyz_path.clone()),
            out_csv: None,
            out_json: Some(json_path.clone()),
            render_png: None,
            width: 320,
            height: 240,
            xyz_every: Some(500),
            thermo_every: None,
            equilibration_discard: EXPORT_DISCARD,
            msd_fit_skip: EXPORT_MSD_FIT_SKIP,
        })
        .expect("cmd_run with --xyz-every 500");

        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&json_path).expect("read summary json"))
                .expect("parse summary json");
        assert_eq!(json["thermodynamics"]["samples_recorded"], 501);
        assert!(
            !json["statistics"]["thermo"].is_null(),
            "statistics.thermo should be populated even with --xyz-every 500"
        );
        let n_used = json["statistics"]["thermo"]["temperature"]["n"]
            .as_u64()
            .expect("thermo temperature n");
        assert_eq!(n_used, 401);

        // XYZ should only contain 3 frames: step 0, step 500, step 1000 (each 4 particles -> 6 lines/frame).
        let xyz_text = std::fs::read_to_string(&xyz_path).expect("read xyz");
        let frame_headers: Vec<&str> = xyz_text
            .lines()
            .filter(|line| line.starts_with("Lattice="))
            .collect();
        assert_eq!(frame_headers.len(), 3, "expected 3 XYZ frames");
        assert!(frame_headers[0].contains("Step=0"));
        assert!(frame_headers[1].contains("Step=500"));
        assert!(frame_headers[2].contains("Step=1000"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_retains_more_than_4096_samples_without_truncation() {
        let dir = temp_test_dir("history_retention");
        let cfg_path = dir.join("tiny.yml");
        let csv_path = dir.join("thermo.csv");
        let json_path = dir.join("summary.json");
        std::fs::write(&cfg_path, tiny_yaml_config()).expect("write tiny config");

        cmd_run(RunArgs {
            config: Some(cfg_path),
            preset: None,
            steps: 4500,
            backend: BackendChoice::Cpu,
            seed: 42,
            out_xyz: None,
            out_csv: Some(csv_path.clone()),
            out_json: Some(json_path.clone()),
            render_png: None,
            width: 320,
            height: 240,
            xyz_every: None,
            thermo_every: Some(1),
            equilibration_discard: EXPORT_DISCARD,
            msd_fit_skip: EXPORT_MSD_FIT_SKIP,
        })
        .expect("cmd_run with 4500 steps and --thermo-every 1");

        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&json_path).expect("read summary json"))
                .expect("parse summary json");
        assert_eq!(json["thermodynamics"]["samples_recorded"], 4501);

        let csv_text = std::fs::read_to_string(&csv_path).expect("read csv");
        // 1 header line + 4501 data rows
        assert_eq!(csv_text.lines().count(), 4502);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn thermo_every_zero_and_zero_steps_edge_cases() {
        let dir = temp_test_dir("edge_cases");
        let cfg_path = dir.join("tiny.yml");
        let json_zero_stride = dir.join("zero_stride.json");
        let json_zero_steps = dir.join("zero_steps.json");
        std::fs::write(&cfg_path, tiny_yaml_config()).expect("write tiny config");

        cmd_run(RunArgs {
            config: Some(cfg_path.clone()),
            preset: None,
            steps: 100,
            backend: BackendChoice::Cpu,
            seed: 42,
            out_xyz: None,
            out_csv: None,
            out_json: Some(json_zero_stride.clone()),
            render_png: None,
            width: 320,
            height: 240,
            xyz_every: None,
            thermo_every: Some(0),
            equilibration_discard: EXPORT_DISCARD,
            msd_fit_skip: EXPORT_MSD_FIT_SKIP,
        })
        .expect("cmd_run with --thermo-every 0 should not stall");

        let json: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(&json_zero_stride).expect("read zero_stride json"),
        )
        .expect("parse zero_stride json");
        assert_eq!(json["thermodynamics"]["samples_recorded"], 101);
        assert!(!json["statistics"]["thermo"].is_null());

        cmd_run(RunArgs {
            config: Some(cfg_path),
            preset: None,
            steps: 0,
            backend: BackendChoice::Cpu,
            seed: 42,
            out_xyz: None,
            out_csv: None,
            out_json: Some(json_zero_steps.clone()),
            render_png: None,
            width: 320,
            height: 240,
            xyz_every: None,
            thermo_every: None,
            equilibration_discard: EXPORT_DISCARD,
            msd_fit_skip: EXPORT_MSD_FIT_SKIP,
        })
        .expect("cmd_run with 0 steps should succeed");

        let json0: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(&json_zero_steps).expect("read zero_steps json"),
        )
        .expect("parse zero_steps json");
        assert_eq!(json0["thermodynamics"]["samples_recorded"], 1);
        assert!(json0["statistics"]["thermo"].is_null());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cmd_run_out_json_includes_diffusion_fit_for_multi_step_run() {
        let cfg_file = temp_path("multi_step_cfg.yml");
        let json_file = temp_path("multi_step_summary.json");
        fs::write(&cfg_file.0, SMALL_TEST_CONFIG_YAML).expect("write test config");

        cmd_run(cpu_run_args(cfg_file.0.clone(), 20, json_file.0.clone()))
            .expect("cmd_run should succeed");

        let raw = fs::read_to_string(&json_file.0).expect("read summary json");
        let val: serde_json::Value = serde_json::from_str(&raw).expect("parse summary json");
        let diff = &val["statistics"]["diffusion"];
        assert!(
            diff.is_object(),
            "expected statistics.diffusion object, got: {diff}"
        );

        let d = diff["d"].as_f64().expect("diffusion.d should be a number");
        let slope = diff["slope"]
            .as_f64()
            .expect("diffusion.slope should be a number");
        let r2 = diff["r2"]
            .as_f64()
            .expect("diffusion.r2 should be a number");
        let n = diff["n"]
            .as_u64()
            .expect("diffusion.n should be an integer");

        assert!(d.is_finite(), "diffusion.d must be finite: {d}");
        assert!(slope.is_finite(), "diffusion.slope must be finite: {slope}");
        assert!(r2.is_finite(), "diffusion.r2 must be finite: {r2}");
        assert!(n >= 3, "diffusion.n must be >= 3: {n}");
    }

    #[test]
    fn cmd_run_out_json_writes_null_diffusion_when_too_few_samples() {
        let cfg_file = temp_path("short_run_cfg.yml");
        let json_file = temp_path("short_run_summary.json");
        fs::write(&cfg_file.0, SMALL_TEST_CONFIG_YAML).expect("write test config");

        // Initial sample + 3 stepped samples = 4 samples (< 5 minimum for diffusion_fit)
        cmd_run(cpu_run_args(cfg_file.0.clone(), 3, json_file.0.clone()))
            .expect("short cmd_run should succeed");

        let raw = fs::read_to_string(&json_file.0).expect("read summary json");
        let val: serde_json::Value = serde_json::from_str(&raw).expect("parse summary json");
        assert_eq!(val["statistics"]["equilibration_discard"], EXPORT_DISCARD);
        assert_eq!(val["statistics"]["msd_fit_skip"], EXPORT_MSD_FIT_SKIP);
        assert!(
            val["statistics"]["diffusion"].is_null(),
            "expected statistics.diffusion to be null, got: {}",
            val["statistics"]["diffusion"]
        );
    }

    #[test]
    fn cmd_run_exports_non_null_diffusion_and_custom_window_fractions() {
        let cfg_file = temp_path("custom_windows_cfg.yml");
        let json_file = temp_path("custom_windows_summary.json");
        fs::write(&cfg_file.0, SMALL_TEST_CONFIG_YAML).expect("write test config");

        let mut args = cpu_run_args(cfg_file.0.clone(), 60, json_file.0.clone());
        args.equilibration_discard = 0.25;
        args.msd_fit_skip = 0.4;
        cmd_run(args).expect("headless cpu run");

        let raw = fs::read_to_string(&json_file.0).expect("read summary json");
        let val: serde_json::Value = serde_json::from_str(&raw).expect("parse summary json");

        assert_eq!(val["statistics"]["equilibration_discard"], 0.25);
        assert_eq!(val["statistics"]["msd_fit_skip"], 0.4);
        assert!(
            val["statistics"]["diffusion"].is_object(),
            "expected non-null statistics.diffusion, got: {}",
            val["statistics"]["diffusion"]
        );
        assert!(val["statistics"]["diffusion"]["d"].is_number());
        assert!(val["statistics"]["diffusion"]["n"].as_u64().unwrap_or(0) >= 3);
    }
}
