use std::time::Instant;

use anyhow::{bail, Result};
use hive_analytics::{
    compute_order_metrics, compute_thermo, dbscan_clusters, ClusterResult, MsdTracker,
    OrderMetrics, ThermoHistory,
};
use hive_core::{CpuSimulation, ParticleSnapshot};
use hive_gpu::{Camera3D, CameraPreset, GpuSimulation, SceneRenderer};

use crate::app_state::VisualSettingsState;
use crate::cli::{
    BackdropChoice, BackendChoice, BenchArgs, CameraPresetChoice, ColorModeChoice, RenderArgs,
    RunArgs,
};
use crate::config_io::{load_config_source, scale_benchmark_config};
use crate::export_helpers::{
    build_summary_json, save_summary_json, save_thermo_csv, save_xyz, SummaryContext,
};
use crate::orchestration::{
    backdrop_from_choice, build_visual_options, default_cluster_options, resolve_theme_backdrop,
    step_chunked, step_chunked_with_stride, sync_color_mode_analytics,
};

pub fn to_gpu_camera_preset(p: CameraPresetChoice) -> CameraPreset {
    match p {
        CameraPresetChoice::Iso => CameraPreset::Iso,
        CameraPresetChoice::Xy => CameraPreset::TopXY,
        CameraPresetChoice::Xz => CameraPreset::FrontXZ,
        CameraPresetChoice::Yz => CameraPreset::SideYZ,
    }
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

    let mut history = ThermoHistory::new(4096);
    let mut msd = MsdTracker::new();
    let need_thermo_series = args.out_csv.is_some() || args.out_json.is_some();
    let xyz_stride = args.xyz_every.filter(|&k| k > 0);
    let mut last_xyz_step: Option<u64> = None;

    if need_thermo_series || xyz_stride.is_some() {
        let snap0 = sim.snapshot();
        if need_thermo_series {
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
    let sample_stride = match (xyz_stride, need_thermo_series) {
        (Some(k), _) => k,
        (None, true) => (args.steps / 50).clamp(1, 100),
        (None, false) => args.steps.max(1),
    };

    step_chunked_with_stride(
        args.steps,
        sample_stride,
        |chunk, done_steps| -> Result<()> {
            sim.step(chunk);

            let need_snap =
                need_thermo_series || xyz_stride.is_some_and(|k| done_steps.is_multiple_of(k));
            if need_snap {
                let snap = sim.snapshot();
                if need_thermo_series {
                    history.push(compute_thermo(&snap, &cfg, sim.virial()));
                    msd.sample(&snap);
                }
                if let (Some(k), Some(xyz_path)) = (xyz_stride, &args.out_xyz) {
                    if done_steps.is_multiple_of(k) {
                        save_xyz(xyz_path, &snap, &cfg, last_xyz_step.is_some())?;
                        last_xyz_step = Some(done_steps);
                    }
                }
            }
            Ok(())
        },
    )?;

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
        let cl = dbscan_clusters(&final_snap, &default_cluster_options(&cfg));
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
        let is_3d = cfg.simulation.three_dimensions;
        let box_arr = cfg.simulation.size.as_array(is_3d);
        let cam = Camera3D::for_box(box_arr, is_3d);
        let (bg_color, bg) = backdrop_from_choice(BackdropChoice::Solid);
        let vis_settings = VisualSettingsState {
            show_bonds: !cfg.bond_rules.is_empty(),
            ..Default::default()
        };
        let vis = build_visual_options(&vis_settings, is_3d, bg_color, bg, None, None);

        match &mut sim {
            SimBackend::Gpu(gs) => {
                let mut renderer = SceneRenderer::new(gs.device(), wgpu::TextureFormat::Rgba8Unorm);
                renderer.render_to_png(gs, &cam, &vis, args.width, args.height, png_path)?;
            }
            SimBackend::Cpu(_) => {
                let mut gs =
                    GpuSimulation::new_headless_from_snapshot(&cfg, &final_snap, args.seed)?;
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
                step_chunked(args.steps, |c| sim.step(c));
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
                step_chunked(args.steps, |c| sim.step(c));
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
    step_chunked(args.steps, |c| sim.step(c));

    if matches!(
        args.color_mode,
        ColorModeChoice::Cluster | ColorModeChoice::Order
    ) {
        let snap = sim.readback_snapshot();
        let cluster_opts = default_cluster_options(&cfg);
        sync_color_mode_analytics(&mut sim, &snap, args.color_mode, &cluster_opts);
    }

    let mut cam = Camera3D::for_box(box_arr, is_3d);
    if let Some(cp) = args.camera {
        cam.apply_preset(to_gpu_camera_preset(cp), box_arr, is_3d);
    }

    let (bg_color, bg) = match &args.theme {
        Some(id) => resolve_theme_backdrop(id, args.height)?,
        None => backdrop_from_choice(args.backdrop),
    };
    let vis_settings = VisualSettingsState {
        color_mode: args.color_mode,
        colormap: args.colormap,
        show_bonds: args.bonds,
        show_box: true,
        ..Default::default()
    };
    let vis = build_visual_options(&vis_settings, is_3d, bg_color, bg, None, None);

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

    use hive_core::{builtin_presets, parse_yaml_config, serialize_yaml_config};

    use super::*;
    use crate::cli::{ColorModeChoice, ColormapChoice};
    use crate::export_helpers::{EXPORT_DISCARD, EXPORT_MSD_FIT_SKIP};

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
            equilibration_discard: EXPORT_DISCARD,
            msd_fit_skip: EXPORT_MSD_FIT_SKIP,
        }
    }

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempTestDir(PathBuf);

    impl TempTestDir {
        fn new(label: &str) -> Self {
            let id = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "particle_hive_rs_{label}_{}_{}",
                std::process::id(),
                id
            ));
            std::fs::create_dir_all(&dir).expect("create temp test dir");
            Self(dir)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempTestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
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
    fn cmd_run_requires_config_or_preset() {
        let res = cmd_run(RunArgs {
            config: None,
            preset: None,
            steps: 5,
            backend: BackendChoice::Cpu,
            seed: 42,
            out_xyz: None,
            out_csv: None,
            out_json: None,
            render_png: None,
            width: 320,
            height: 240,
            xyz_every: None,
            equilibration_discard: EXPORT_DISCARD,
            msd_fit_skip: EXPORT_MSD_FIT_SKIP,
        });
        assert!(res.is_err());
    }

    #[test]
    fn cmd_run_cpu_exports_diffusion_json_csv_and_xyz() {
        let dir = TempTestDir::new("cmd_run_cpu");
        let mut cfg = parse_yaml_config(builtin_presets()[0].yaml).expect("parse preset");
        cfg.simulation.count = 32;
        let cfg_path = dir.path("small.yml");
        std::fs::write(
            &cfg_path,
            serialize_yaml_config(&cfg).expect("serialize config"),
        )
        .expect("write config");

        let json_path = dir.path("summary.json");
        let csv_path = dir.path("thermo.csv");
        let xyz_path = dir.path("traj.xyz");

        cmd_run(RunArgs {
            config: Some(cfg_path),
            preset: None,
            steps: 60,
            backend: BackendChoice::Cpu,
            seed: 42,
            out_xyz: Some(xyz_path.clone()),
            out_csv: Some(csv_path.clone()),
            out_json: Some(json_path.clone()),
            render_png: None,
            width: 320,
            height: 240,
            xyz_every: Some(5),
            equilibration_discard: EXPORT_DISCARD,
            msd_fit_skip: EXPORT_MSD_FIT_SKIP,
        })
        .expect("cmd_run cpu should succeed");

        let json_text = std::fs::read_to_string(&json_path).expect("read summary json");
        let summary: serde_json::Value =
            serde_json::from_str(&json_text).expect("parse summary json");
        assert_eq!(summary["backend"], "cpu");
        assert_eq!(summary["step"], 60);
        assert_eq!(summary["particle_count"], 32);
        assert!(
            !summary["statistics"]["diffusion"].is_null(),
            "expected non-null statistics.diffusion, got: {}",
            summary["statistics"]
        );

        let csv_text = std::fs::read_to_string(&csv_path).expect("read thermo csv");
        assert!(csv_text.lines().count() > 2);

        let xyz_text = std::fs::read_to_string(&xyz_path).expect("read xyz");
        assert!(!xyz_text.is_empty());
    }

    #[test]
    fn cmd_bench_cpu_runs_small_counts() {
        cmd_bench(BenchArgs {
            counts: vec![16, 32],
            steps: 5,
            backend: BackendChoice::Cpu,
            seed: 7,
            preset: Some("01_morse_liquids".to_string()),
        })
        .expect("cmd_bench cpu should succeed");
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
