use std::fs;
use std::path::Path;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use hive_analytics::{
    compute_order_metrics, compute_thermo, dbscan_clusters, density_profile, synthesize,
    thermo_summary, ClusterOptions, ClusterResult, DensityProfile, DiffusionFit, Ensemble,
    MsdTracker, OrderMetrics, ResearchSynthesisReport, SynthesisInput, SynthesisProvenance,
    SynthesisThresholds, ThermoHistory, ThermoPoint, ThermoSummary,
};
use hive_core::{CpuSimulation, ParticleSnapshot, SimulationConfig};
use hive_gpu::{Camera3D, CameraPreset, GpuSimulation, SceneRenderer, VisualOptions};

use crate::cli::{
    BackendChoice, BenchArgs, CameraPresetChoice, ColorModeChoice, RenderArgs, ReportFormat,
    RunArgs, SynthesizeArgs,
};
use crate::config_io::{load_config_source, scale_benchmark_config};
use crate::export_helpers::{
    build_summary_and_report, save_summary_json, save_synthesis_json, save_synthesis_markdown,
    save_thermo_csv, save_xyz, SummaryContext, EXPORT_DENSITY_BINS,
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
    let need_summary = args.out_json.is_some() || args.out_report.is_some();
    let need_thermo_series = args.out_csv.is_some() || need_summary;
    let xyz_stride = args.xyz_every.filter(|&k| k > 0);
    let mut last_xyz_step: Option<u64> = None;
    let energy_ref_step = 200u64.min(args.steps / 5);
    let mut energy_reference: Option<f64> = None;

    if need_thermo_series || xyz_stride.is_some() {
        let snap0 = sim.snapshot();
        if need_thermo_series {
            let pt0 = compute_thermo(&snap0, &cfg, sim.virial());
            if energy_reference.is_none() && snap0.step >= energy_ref_step {
                energy_reference = Some(pt0.total_energy as f64);
            }
            history.push(pt0);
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

    let mut done_steps = 0u64;
    while done_steps < args.steps {
        let chunk = (args.steps - done_steps)
            .min(sample_stride)
            .min(u32::MAX as u64) as u32;
        sim.step(chunk);
        done_steps += chunk as u64;

        let need_snap =
            need_thermo_series || xyz_stride.is_some_and(|k| done_steps.is_multiple_of(k));
        if need_snap {
            let snap = sim.snapshot();
            if need_thermo_series {
                let pt = compute_thermo(&snap, &cfg, sim.virial());
                if energy_reference.is_none() && snap.step >= energy_ref_step {
                    energy_reference = Some(pt.total_energy as f64);
                }
                history.push(pt);
                msd.sample(&snap);
            }
            if let (Some(k), Some(xyz_path)) = (xyz_stride, &args.out_xyz) {
                if done_steps.is_multiple_of(k) {
                    save_xyz(xyz_path, &snap, &cfg, last_xyz_step.is_some())?;
                    last_xyz_step = Some(done_steps);
                }
            }
        }
    }

    let final_snap = sim.snapshot();
    let final_virial = sim.virial();
    let wall_secs = t0.elapsed().as_secs_f64();

    if need_thermo_series
        && history
            .latest()
            .is_none_or(|latest| latest.step != final_snap.step)
    {
        let pt = compute_thermo(&final_snap, &cfg, final_virial);
        if energy_reference.is_none() {
            energy_reference = Some(pt.total_energy as f64);
        }
        history.push(pt);
        msd.sample(&final_snap);
    }

    let energy_drift = energy_reference.and_then(|e0| {
        let e = history.latest()?.total_energy as f64;
        if e.is_finite() && e0.is_finite() && e0.abs() >= 1e-6 {
            Some((e - e0) / e0.abs())
        } else {
            None
        }
    });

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

    if need_summary {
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
        let dens = density_profile(&final_snap, 0, EXPORT_DENSITY_BINS);
        let (summary, report) = build_summary_and_report(&SummaryContext {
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
            density_profile: dens.as_ref(),
            energy_drift,
            annealing: !cfg.annealing.is_empty(),
            equilibration_discard: args.equilibration_discard,
            msd_fit_skip: args.msd_fit_skip,
        });
        if let Some(json_path) = &args.out_json {
            save_summary_json(json_path, &summary)?;
            println!("Wrote Summary JSON: {}", json_path.display());
        }
        if let Some(report_path) = &args.out_report {
            match args.report_format {
                ReportFormat::Md => save_synthesis_markdown(report_path, &report)?,
                ReportFormat::Json => save_synthesis_json(report_path, &report)?,
            }
            println!("Wrote Synthesis Report: {}", report_path.display());
        }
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

/// Executes the `synthesize` subcommand on an exported summary JSON or thermo CSV file.
pub fn cmd_synthesize(args: SynthesizeArgs) -> Result<()> {
    let raw = fs::read_to_string(&args.input)
        .with_context(|| format!("failed to read {}", args.input.display()))?;
    let trimmed = raw.trim_start();
    let is_json = args
        .input
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        || trimmed.starts_with('{');

    let report = if is_json {
        synthesize_from_summary_json(&args.input, &raw)?
    } else {
        synthesize_from_thermo_csv(&args.input, &raw, args.discard)?
    };

    if let Some(out_path) = &args.out {
        match args.format {
            ReportFormat::Md => save_synthesis_markdown(out_path, &report)?,
            ReportFormat::Json => save_synthesis_json(out_path, &report)?,
        }
        println!("Wrote Synthesis Report: {}", out_path.display());
    } else {
        match args.format {
            ReportFormat::Md => print!("{}", report.to_markdown()),
            ReportFormat::Json => println!("{}", serde_json::to_string_pretty(&report)?),
        }
    }
    Ok(())
}

fn synthesize_from_summary_json(path: &Path, raw: &str) -> Result<ResearchSynthesisReport> {
    let v: serde_json::Value = serde_json::from_str(raw)
        .with_context(|| format!("failed to parse JSON from {}", path.display()))?;

    let stats = v.get("statistics");
    let ensemble = stats
        .and_then(|s| s.get("ensemble"))
        .and_then(|e| serde_json::from_value::<Ensemble>(e.clone()).ok())
        .unwrap_or(Ensemble::Nvt);
    let canonical = stats
        .and_then(|s| s.get("canonical_fluctuations"))
        .and_then(|b| b.as_bool())
        .unwrap_or(ensemble == Ensemble::Nve);
    let discard = stats
        .and_then(|s| s.get("equilibration_discard"))
        .and_then(|d| d.as_f64())
        .unwrap_or(0.2);

    let thermo: Option<ThermoSummary> = stats
        .and_then(|s| s.get("thermo"))
        .filter(|x| !x.is_null())
        .and_then(|x| serde_json::from_value(x.clone()).ok());
    let diffusion: Option<DiffusionFit> = stats
        .and_then(|s| s.get("diffusion"))
        .filter(|x| !x.is_null())
        .and_then(|x| serde_json::from_value(x.clone()).ok());
    let sq_peak = stats
        .and_then(|s| s.get("structure_factor_peak"))
        .and_then(|p| Some((p.get("q")?.as_f64()?, p.get("s")?.as_f64()?)));
    let density: Option<DensityProfile> = v
        .get("density_profile")
        .filter(|x| !x.is_null())
        .and_then(|x| serde_json::from_value(x.clone()).ok());
    let energy_drift = v.get("energy_drift").and_then(|x| x.as_f64());

    let order = v.get("order_parameters").map(|o| OrderMetrics {
        psi4_global: o.get("psi4_global").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
        psi6_global: o.get("psi6_global").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
        q4_global: o.get("q4_global").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
        q6_global: o.get("q6_global").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
        per_particle_psi4: Vec::new(),
        per_particle_psi6: Vec::new(),
        per_particle_q4: Vec::new(),
        per_particle_q6: Vec::new(),
    });

    let provenance = SynthesisProvenance {
        simulation_name: v
            .get("name")
            .and_then(|x| x.as_str())
            .unwrap_or("Imported Run")
            .to_string(),
        backend: v
            .get("backend")
            .and_then(|x| x.as_str())
            .unwrap_or("unknown")
            .to_string(),
        step: v.get("step").and_then(|x| x.as_u64()).unwrap_or(0),
        sim_time: v.get("sim_time").and_then(|x| x.as_f64()).unwrap_or(0.0),
        particle_count: v
            .get("particle_count")
            .and_then(|x| x.as_u64())
            .unwrap_or(0) as usize,
        is_3d: v.get("is_3d").and_then(|x| x.as_bool()).unwrap_or(false),
        ensemble,
        canonical_fluctuations: canonical,
        equilibration_discard: discard,
        source: path.display().to_string(),
    };

    Ok(synthesize(&SynthesisInput {
        provenance,
        thermo_summary: thermo.as_ref(),
        diffusion: diffusion.as_ref(),
        structure_factor_peak: sq_peak,
        order: order.as_ref(),
        density_profile: density.as_ref(),
        energy_drift,
        thresholds: SynthesisThresholds::default(),
    }))
}

fn synthesize_from_thermo_csv(
    path: &Path,
    raw: &str,
    discard: f64,
) -> Result<ResearchSynthesisReport> {
    let mut points = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || (idx == 0 && line.starts_with("step,")) {
            continue;
        }
        let cols: Vec<&str> = line.split(',').collect();
        if cols.len() < 8 {
            continue;
        }
        let step: u64 = cols[0].trim().parse().unwrap_or(idx as u64);
        let time: f64 = cols[1].trim().parse().unwrap_or(0.0);
        let ke: f32 = cols[2].trim().parse().unwrap_or(0.0);
        let pe: f32 = cols[3].trim().parse().unwrap_or(0.0);
        let etot: f32 = cols[4].trim().parse().unwrap_or(0.0);
        let temp: f32 = cols[5].trim().parse().unwrap_or(0.0);
        let msqv: f32 = cols[6].trim().parse().unwrap_or(0.0);
        let pressure: f32 = cols[7].trim().parse().unwrap_or(0.0);
        points.push(ThermoPoint {
            step,
            time,
            kinetic_energy: ke,
            potential_energy: pe,
            total_energy: etot,
            temperature: temp,
            msqv,
            pressure,
            per_species_msqv: Vec::new(),
        });
    }

    if points.is_empty() {
        bail!("no valid thermodynamic rows found in {}", path.display());
    }

    let last = points.last().unwrap();
    let thermo = thermo_summary(&points, 1, false, Ensemble::Nvt, discard);
    let provenance = SynthesisProvenance {
        simulation_name: path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Thermo CSV")
            .to_string(),
        backend: "csv".to_string(),
        step: last.step,
        sim_time: last.time,
        particle_count: 0,
        is_3d: false,
        ensemble: Ensemble::Nvt,
        canonical_fluctuations: true,
        equilibration_discard: discard,
        source: path.display().to_string(),
    };

    Ok(synthesize(&SynthesisInput {
        provenance,
        thermo_summary: thermo.as_ref(),
        diffusion: None,
        structure_factor_peak: None,
        order: None,
        density_profile: None,
        energy_drift: None,
        thresholds: SynthesisThresholds::default(),
    }))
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
    use std::path::PathBuf;

    use super::*;
    use crate::cli::{BackendChoice, ColorModeChoice, ColormapChoice, ReportFormat, RunArgs};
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
            out_report: None,
            report_format: ReportFormat::Md,
            render_png: None,
            width: 640,
            height: 480,
            xyz_every: None,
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
    fn headless_run_exports_synthesis_and_offline_synthesize_reproduces_it() {
        let dir = std::env::temp_dir().join(format!("hive_headless_synth_{}", std::process::id()));
        let json_path = dir.join("summary.json");
        let csv_path = dir.join("thermo.csv");
        let report_path = dir.join("report.md");
        let resynth_md = dir.join("resynth.md");
        let resynth_json = dir.join("resynth.json");
        let csv_report = dir.join("csv_report.md");

        cmd_run(RunArgs {
            config: None,
            preset: Some("01_morse_liquids".to_string()),
            steps: 120,
            backend: BackendChoice::Cpu,
            seed: 42,
            out_xyz: None,
            out_csv: Some(csv_path.clone()),
            out_json: Some(json_path.clone()),
            out_report: Some(report_path.clone()),
            report_format: ReportFormat::Md,
            render_png: None,
            width: 320,
            height: 240,
            xyz_every: None,
            equilibration_discard: EXPORT_DISCARD,
            msd_fit_skip: EXPORT_MSD_FIT_SKIP,
        })
        .expect("headless run");

        let summary_raw = fs::read_to_string(&json_path).expect("read summary json");
        let summary: serde_json::Value =
            serde_json::from_str(&summary_raw).expect("parse summary json");
        assert!(summary["statistics"]["diffusion"].is_object());
        assert!(summary["density_profile"].is_object());
        assert!(summary["energy_drift"].is_number());
        assert_eq!(
            summary["synthesis"]["schema_version"],
            hive_analytics::SYNTHESIS_SCHEMA_VERSION
        );
        let run_md = fs::read_to_string(&report_path).expect("read report md");
        assert!(run_md.contains("# Research Synthesis Report:"));
        assert!(run_md.contains("## Diagnostic Criteria"));

        cmd_synthesize(SynthesizeArgs {
            input: json_path.clone(),
            out: Some(resynth_md.clone()),
            format: ReportFormat::Md,
            discard: 0.2,
        })
        .expect("synthesize from json -> md");
        let offline_md = fs::read_to_string(&resynth_md).expect("read resynth md");
        assert!(offline_md.contains("## Diagnostic Criteria"));

        cmd_synthesize(SynthesizeArgs {
            input: json_path.clone(),
            out: Some(resynth_json.clone()),
            format: ReportFormat::Json,
            discard: 0.2,
        })
        .expect("synthesize from json -> json");
        let offline_report: ResearchSynthesisReport =
            serde_json::from_str(&fs::read_to_string(&resynth_json).unwrap())
                .expect("parse offline report");
        let run_report: ResearchSynthesisReport =
            serde_json::from_value(summary["synthesis"].clone()).expect("parse embedded report");
        assert_eq!(offline_report.overall_verdict, run_report.overall_verdict);
        assert_eq!(offline_report.criteria, run_report.criteria);

        cmd_synthesize(SynthesizeArgs {
            input: csv_path.clone(),
            out: Some(csv_report.clone()),
            format: ReportFormat::Md,
            discard: 0.2,
        })
        .expect("synthesize from csv -> md");
        let csv_md = fs::read_to_string(&csv_report).expect("read csv report");
        assert!(csv_md.contains("## Thermodynamic Summary"));

        let _ = fs::remove_dir_all(&dir);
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
