use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{bail, Context, Result};
use hive_analytics::{
    compute_order_metrics, compute_rdf, compute_thermo, dbscan_clusters, ensemble_stats,
    EnsembleStats, ThermoHistory,
};
use hive_core::{canonicalize_param_path, CpuSimulation, RuntimeOverrides, SimulationConfig};
use hive_gpu::GpuSimulation;
use rayon::prelude::*;
use serde_json::{json, Value};

use crate::cli::{BackendChoice, CompareArgs, SweepArgs};
use crate::config_io::load_config_source;
use crate::export_helpers::{
    build_summary_json, save_summary_json, SummaryContext, EXPORT_DISCARD, EXPORT_MSD_FIT_SKIP,
};
use crate::orchestration::{default_cluster_options, rdf_first_shell_cutoff};

/// Maximum number of discrete values allowed on a single sweep axis (`--param` or `--linspace`).
pub const MAX_SWEEP_AXIS_VALUES: usize = 10_000;

/// Maximum number of seeds allowed in a single sweep (`--seeds` or `--seed-count`).
pub const MAX_SWEEP_SEEDS: usize = 10_000;

/// Maximum total number of sweep jobs (Cartesian grid conditions × seeds) allowed in one sweep.
pub const MAX_SWEEP_JOBS: usize = 100_000;

/// One validated parameter sweep axis with its canonical path and ordered values.
#[derive(Debug, Clone, PartialEq)]
pub struct SweepAxis {
    pub path: String,
    pub values: Vec<f32>,
}

fn validate_and_canonicalize_path(
    raw_path: &str,
    sample_value: f32,
    base_cfg: &SimulationConfig,
    flag_desc: &str,
) -> Result<String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        bail!("Empty parameter path in `{flag_desc}`.");
    }
    let canon = canonicalize_param_path(trimmed, base_cfg).unwrap_or_else(|| trimmed.to_string());
    let mut probe = base_cfg.clone();
    if !probe.set_param_by_path(&canon, sample_value) {
        bail!(
            "Unknown or unsupported parameter path `{trimmed}` in `{flag_desc}`. \
             Expected `simulation.<field>`, `simulation.size.<x|y|z>`, \
             `particles.<species>.<field>`, or `interactions.<force>.<scope>.<param>`."
        );
    }
    Ok(canon)
}

fn parse_finite_f32(raw: &str, context_desc: &str) -> Result<f32> {
    let val: f32 = raw
        .trim()
        .parse()
        .with_context(|| format!("Invalid numeric value `{raw}` in `{context_desc}`"))?;
    if !val.is_finite() {
        bail!("Non-finite numeric value `{raw}` in `{context_desc}`.");
    }
    Ok(val)
}

/// Parses and validates repeatable `--set PATH=VALUE` arguments against `base_cfg`.
pub fn parse_and_validate_set_overrides(
    specs: &[String],
    base_cfg: &SimulationConfig,
) -> Result<RuntimeOverrides> {
    let mut overrides = RuntimeOverrides::default();
    for spec in specs {
        let Some((raw_path, raw_val)) = spec.split_once('=') else {
            bail!("Invalid `--set` argument `{spec}`: expected `PATH=VALUE`.");
        };
        let flag_desc = format!("--set {spec}");
        let val = parse_finite_f32(raw_val, &flag_desc)?;
        let path = validate_and_canonicalize_path(raw_path, val, base_cfg, &flag_desc)?;
        overrides.params.insert(path, val);
    }
    Ok(overrides)
}

/// Parses and validates `--param PATH=V1,V2,...`.
pub fn parse_param_axis(spec: &str, base_cfg: &SimulationConfig) -> Result<SweepAxis> {
    let Some((raw_path, raw_vals)) = spec.split_once('=') else {
        bail!("Invalid `--param` argument `{spec}`: expected `PATH=V1,V2,...`.");
    };
    let flag_desc = format!("--param {spec}");
    let count = raw_vals
        .split(',')
        .filter(|item| !item.trim().is_empty())
        .count();
    if count == 0 {
        bail!("No numeric values provided in `{flag_desc}`.");
    }
    if count > MAX_SWEEP_AXIS_VALUES {
        bail!(
            "`--param` value count ({count}) exceeds maximum allowed per axis ({MAX_SWEEP_AXIS_VALUES}) in `{flag_desc}`."
        );
    }
    let mut values = Vec::with_capacity(count);
    for item in raw_vals.split(',') {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        values.push(parse_finite_f32(trimmed, &flag_desc)?);
    }
    let path = validate_and_canonicalize_path(raw_path, values[0], base_cfg, &flag_desc)?;
    Ok(SweepAxis { path, values })
}

/// Parses and validates `--linspace PATH=START:END:N`.
pub fn parse_linspace_axis(spec: &str, base_cfg: &SimulationConfig) -> Result<SweepAxis> {
    let Some((raw_path, raw_range)) = spec.split_once('=') else {
        bail!("Invalid `--linspace` argument `{spec}`: expected `PATH=START:END:N`.");
    };
    let flag_desc = format!("--linspace {spec}");
    let parts: Vec<&str> = raw_range.split(':').collect();
    if parts.len() != 3 {
        bail!("Invalid `--linspace` range `{raw_range}` in `{flag_desc}`: expected `START:END:N`.");
    }
    let start = parse_finite_f32(parts[0], &flag_desc)?;
    let end = parse_finite_f32(parts[1], &flag_desc)?;
    let count: usize = parts[2]
        .trim()
        .parse()
        .with_context(|| format!("Invalid count `{}` in `{flag_desc}`", parts[2]))?;
    if count == 0 {
        bail!("`--linspace` count N must be >= 1 in `{flag_desc}`.");
    }
    if count > MAX_SWEEP_AXIS_VALUES {
        bail!(
            "`--linspace` count ({count}) exceeds maximum allowed per axis ({MAX_SWEEP_AXIS_VALUES}) in `{flag_desc}`."
        );
    }
    let path = validate_and_canonicalize_path(raw_path, start, base_cfg, &flag_desc)?;
    let values = if count == 1 {
        vec![start]
    } else {
        let denom = (count - 1) as f64;
        (0..count)
            .map(|i| (start as f64 + (end as f64 - start as f64) * (i as f64 / denom)) as f32)
            .collect()
    };
    Ok(SweepAxis { path, values })
}

/// Resolves deterministic PRNG seeds from `--seeds` or `--seed-count` / `--seed-start`.
pub fn resolve_seeds(
    seeds: Option<&[u64]>,
    seed_count: Option<usize>,
    seed_start: u64,
) -> Result<Vec<u64>> {
    if let Some(list) = seeds {
        if list.is_empty() {
            bail!("`--seeds` must contain at least one seed.");
        }
        if list.len() > MAX_SWEEP_SEEDS {
            bail!(
                "`--seeds` count ({}) exceeds maximum allowed seeds ({MAX_SWEEP_SEEDS}).",
                list.len()
            );
        }
        let unique: BTreeSet<_> = list.iter().copied().collect();
        if unique.len() != list.len() {
            bail!(
                "`--seeds` must not contain duplicate seeds (each run needs a unique output file)."
            );
        }
        return Ok(list.to_vec());
    }
    if let Some(n) = seed_count {
        if n == 0 {
            bail!("`--seed-count` must be >= 1.");
        }
        if n > MAX_SWEEP_SEEDS {
            bail!("`--seed-count` ({n}) exceeds maximum allowed seeds ({MAX_SWEEP_SEEDS}).");
        }
        let last_offset =
            u64::try_from(n - 1).context("`--seed-count` exceeds the supported seed range")?;
        seed_start
            .checked_add(last_offset)
            .context("`--seed-start` + `--seed-count` exceeds the u64 seed range")?;
        return Ok((0..n).map(|i| seed_start + i as u64).collect());
    }
    Ok(vec![42])
}

/// Computes the Cartesian grid cardinality using checked arithmetic and enforces `MAX_SWEEP_JOBS`.
fn checked_grid_len(axes: &[SweepAxis]) -> Result<usize> {
    let mut total: usize = 1;
    for axis in axes {
        if axis.values.len() > MAX_SWEEP_AXIS_VALUES {
            bail!(
                "Sweep axis `{}` has {} values, exceeding maximum allowed per axis ({MAX_SWEEP_AXIS_VALUES}).",
                axis.path,
                axis.values.len()
            );
        }
        let Some(next) = total.checked_mul(axis.values.len()) else {
            bail!(
                "Sweep grid size overflows usize while expanding axis `{}` ({} * {}); maximum allowed jobs is {MAX_SWEEP_JOBS}.",
                axis.path,
                total,
                axis.values.len()
            );
        };
        if next > MAX_SWEEP_JOBS {
            bail!(
                "Sweep grid has {next} conditions (at axis `{}`), exceeding maximum allowed jobs ({MAX_SWEEP_JOBS}).",
                axis.path
            );
        }
        total = next;
    }
    Ok(total)
}

/// Computes total sweep jobs (`conditions * seeds`) using checked arithmetic and enforces `MAX_SWEEP_JOBS`.
fn checked_total_jobs(condition_count: usize, seed_count: usize) -> Result<usize> {
    let Some(total) = condition_count.checked_mul(seed_count) else {
        bail!(
            "Total sweep jobs ({condition_count} conditions x {seed_count} seeds) overflows usize; maximum allowed jobs is {MAX_SWEEP_JOBS}."
        );
    };
    if total > MAX_SWEEP_JOBS {
        bail!(
            "Total sweep jobs ({condition_count} conditions x {seed_count} seeds = {total}) exceeds maximum allowed jobs ({MAX_SWEEP_JOBS})."
        );
    }
    Ok(total)
}

/// Expands the deterministic Cartesian product of sweep axes.
pub fn expand_cartesian_grid(axes: &[SweepAxis]) -> Result<Vec<BTreeMap<String, f32>>> {
    checked_grid_len(axes)?;
    let mut grid: Vec<BTreeMap<String, f32>> = vec![BTreeMap::new()];
    for axis in axes {
        let next_len = grid
            .len()
            .checked_mul(axis.values.len())
            .filter(|&n| n <= MAX_SWEEP_JOBS)
            .with_context(|| {
                format!(
                    "Sweep grid size at axis `{}` exceeds maximum allowed jobs ({MAX_SWEEP_JOBS}).",
                    axis.path
                )
            })?;
        let mut next = Vec::with_capacity(next_len);
        for existing in &grid {
            for &val in &axis.values {
                let mut point = existing.clone();
                point.insert(axis.path.clone(), val);
                next.push(point);
            }
        }
        grid = next;
    }
    Ok(grid)
}

fn collect_numeric_leaves(prefix: &str, val: &Value, out: &mut BTreeMap<String, f64>) {
    match val {
        Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                if f.is_finite() {
                    out.insert(prefix.to_string(), f);
                }
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                // Skip non-observable metadata keys inside statistics/thermo/clusters
                if matches!(
                    k.as_str(),
                    "equilibration_discard"
                        | "samples_recorded"
                        | "n"
                        | "per_species_msqv"
                        | "size_histogram"
                ) {
                    continue;
                }
                let child = format!("{prefix}.{k}");
                collect_numeric_leaves(&child, v, out);
            }
        }
        _ => {}
    }
}

/// Extracts flat numeric observables from `thermodynamics`, `order_parameters`, `statistics`,
/// and `clusters` sections of a summary JSON produced by `build_summary_json`.
pub fn extract_numeric_observables(summary: &Value) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    for section in [
        "thermodynamics",
        "order_parameters",
        "statistics",
        "clusters",
    ] {
        if let Some(val) = summary.get(section) {
            collect_numeric_leaves(section, val, &mut out);
        }
    }
    out
}

struct SweepJob {
    condition_index: usize,
    seed: u64,
    applied_overrides: BTreeMap<String, f32>,
    out_path: PathBuf,
}

struct SweepRunOutcome {
    condition_index: usize,
    seed: u64,
    file_name: String,
    wall_secs: f64,
    observables: BTreeMap<String, f64>,
}

fn execute_sweep_job(
    base_cfg: &SimulationConfig,
    preset_id: Option<&str>,
    config_path: Option<&str>,
    backend: BackendChoice,
    steps: u64,
    job: &SweepJob,
) -> Result<SweepRunOutcome> {
    let overrides = RuntimeOverrides {
        params: job.applied_overrides.clone(),
        ..Default::default()
    };
    let cfg = base_cfg.apply_overrides(&overrides);

    let mut history = ThermoHistory::new(4096);
    let sample_stride = (steps / 50).clamp(1, 100);
    let t0 = Instant::now();

    let (final_snap, final_virial, backend_label) = match backend {
        BackendChoice::Cpu => {
            let mut sim = CpuSimulation::new(&cfg, job.seed);
            let snap0 = sim.snapshot();
            history.push(compute_thermo(&snap0, &cfg, sim.stats().sum_virial));

            let mut done = 0u64;
            while done < steps {
                let chunk = (steps - done).min(sample_stride).min(u32::MAX as u64) as u32;
                sim.step(chunk);
                done += chunk as u64;
                let snap = sim.snapshot();
                history.push(compute_thermo(&snap, &cfg, sim.stats().sum_virial));
            }
            let final_snap = sim.snapshot();
            let final_virial = sim.stats().sum_virial;
            (final_snap, final_virial, "cpu")
        }
        BackendChoice::Gpu => {
            let mut sim = GpuSimulation::new_headless(&cfg, job.seed)?;
            let snap0 = sim.readback_snapshot()?;
            history.push(compute_thermo(
                &snap0,
                &cfg,
                sim.readback_stats()?.sum_virial,
            ));

            let mut done = 0u64;
            while done < steps {
                let chunk = (steps - done).min(sample_stride).min(u32::MAX as u64) as u32;
                sim.step(chunk);
                done += chunk as u64;
                let snap = sim.readback_snapshot()?;
                history.push(compute_thermo(
                    &snap,
                    &cfg,
                    sim.readback_stats()?.sum_virial,
                ));
            }
            let final_snap = sim.readback_snapshot()?;
            let final_virial = sim.readback_stats()?.sum_virial;
            (final_snap, final_virial, "gpu")
        }
    };

    let wall_secs = t0.elapsed().as_secs_f64();
    let cl = dbscan_clusters(&final_snap, &default_cluster_options(&cfg));
    let rdf = (final_snap.len() <= 20_000).then(|| {
        let box_min = final_snap.box_size[..if final_snap.is_3d { 3 } else { 2 }]
            .iter()
            .cloned()
            .fold(f32::INFINITY, f32::min);
        compute_rdf(&final_snap, &cfg, (box_min * 0.45).clamp(4.0, 28.0), 120)
    });
    let ord = compute_order_metrics(
        &final_snap,
        rdf_first_shell_cutoff(&final_snap, &cfg, rdf.as_ref()),
    );

    let summary = build_summary_json(&SummaryContext {
        config: &cfg,
        snapshot: &final_snap,
        history: &history,
        virial: final_virial,
        order: Some(&ord),
        clusters: Some(&cl),
        backend: backend_label,
        wall_secs: Some(wall_secs),
        msd: None,
        msd_origin_time: None,
        rdf: rdf.as_ref(),
        annealing: !cfg.annealing.is_empty(),
        seed: Some(job.seed),
        preset: preset_id,
        config_path,
        overrides: Some(&job.applied_overrides),
        equilibration_discard: EXPORT_DISCARD,
        msd_fit_skip: EXPORT_MSD_FIT_SKIP,
    })?;

    // Stream per-run JSON directly to disk so full snapshots are never retained in RAM.
    save_summary_json(&job.out_path, &summary)?;
    let observables = extract_numeric_observables(&summary);
    let file_name = job
        .out_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("run.json")
        .to_string();

    Ok(SweepRunOutcome {
        condition_index: job.condition_index,
        seed: job.seed,
        file_name,
        wall_secs,
        observables,
    })
}

fn ensure_parent_dir(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create directory {}", parent.display()))?;
        }
    }
    Ok(())
}

fn write_sweep_table_csv(
    path: &Path,
    axes: &[SweepAxis],
    condition_params: &[BTreeMap<String, f32>],
    condition_stats: &[BTreeMap<String, EnsembleStats>],
    seed_counts: &[usize],
) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);

    let mut obs_keys = BTreeSet::new();
    for map in condition_stats {
        for k in map.keys() {
            obs_keys.insert(k.clone());
        }
    }
    let obs_keys: Vec<String> = obs_keys.into_iter().collect();

    write!(w, "condition_index")?;
    for axis in axes {
        write!(w, ",{}", axis.path)?;
    }
    write!(w, ",n_seeds")?;
    for key in &obs_keys {
        write!(w, ",{key}_mean,{key}_std,{key}_sem")?;
    }
    writeln!(w)?;

    for (idx, params) in condition_params.iter().enumerate() {
        write!(w, "{idx}")?;
        for axis in axes {
            let v = params.get(&axis.path).copied().unwrap_or(f32::NAN);
            write!(w, ",{v}")?;
        }
        write!(w, ",{}", seed_counts[idx])?;
        let stats_map = &condition_stats[idx];
        for key in &obs_keys {
            if let Some(st) = stats_map.get(key) {
                write!(w, ",{:.8},{:.8},{:.8}", st.mean, st.std, st.sem)?;
            } else {
                write!(w, ",,,")?;
            }
        }
        writeln!(w)?;
    }
    w.flush()?;
    Ok(())
}

/// Executes the `sweep` subcommand.
pub fn cmd_sweep(args: SweepArgs) -> Result<()> {
    if args.config.is_none() && args.preset.is_none() {
        bail!("`sweep` requires either <CONFIG_YML> or --preset <id>.");
    }
    let loaded = load_config_source(
        args.config.as_deref(),
        args.preset.as_deref(),
        "01_morse_liquids",
    )?;
    let base_cfg = loaded.config;

    // Validate all --set, --param, --linspace, and seed arguments before launching any simulation.
    let fixed_overrides = parse_and_validate_set_overrides(&args.set, &base_cfg)?;
    let mut axes = Vec::new();
    let mut seen_axes = BTreeSet::new();
    for spec in &args.params {
        let axis = parse_param_axis(spec, &base_cfg)?;
        if !seen_axes.insert(axis.path.clone()) {
            bail!("Duplicate sweep axis for parameter `{}`.", axis.path);
        }
        axes.push(axis);
    }
    for spec in &args.linspace {
        let axis = parse_linspace_axis(spec, &base_cfg)?;
        if !seen_axes.insert(axis.path.clone()) {
            bail!("Duplicate sweep axis for parameter `{}`.", axis.path);
        }
        axes.push(axis);
    }
    let seeds = resolve_seeds(args.seeds.as_deref(), args.seed_count, args.seed_start)?;

    let condition_count = checked_grid_len(&axes)?;
    let total_jobs = checked_total_jobs(condition_count, seeds.len())?;
    let conditions = expand_cartesian_grid(&axes)?;

    fs::create_dir_all(&args.out_dir)
        .with_context(|| format!("failed to create output dir {}", args.out_dir.display()))?;

    let mut jobs = Vec::with_capacity(total_jobs);
    for (cond_idx, cond_params) in conditions.iter().enumerate() {
        for &seed in &seeds {
            let mut applied = fixed_overrides.params.clone();
            for (k, &v) in cond_params {
                applied.insert(k.clone(), v);
            }
            let out_path = args
                .out_dir
                .join(format!("run_c{cond_idx:03}_s{seed}.json"));
            jobs.push(SweepJob {
                condition_index: cond_idx,
                seed,
                applied_overrides: applied,
                out_path,
            });
        }
    }

    println!(
        "Running sweep `{}`: {} condition(s) x {} seed(s) = {} runs ({:?}, steps={})",
        loaded.preset_id.as_deref().unwrap_or(&base_cfg.name),
        conditions.len(),
        seeds.len(),
        jobs.len(),
        args.backend,
        args.steps
    );

    let preset_id = loaded.preset_id.as_deref();
    let config_path = loaded.file_path.as_deref().and_then(|p| p.to_str());
    let t_all = Instant::now();

    let outcomes: Vec<SweepRunOutcome> = match args.backend {
        BackendChoice::Cpu => jobs
            .par_iter()
            .map(|job| {
                execute_sweep_job(
                    &base_cfg,
                    preset_id,
                    config_path,
                    args.backend,
                    args.steps,
                    job,
                )
            })
            .collect::<Result<Vec<_>>>()?,
        BackendChoice::Gpu => jobs
            .iter()
            .map(|job| {
                execute_sweep_job(
                    &base_cfg,
                    preset_id,
                    config_path,
                    args.backend,
                    args.steps,
                    job,
                )
            })
            .collect::<Result<Vec<_>>>()?,
    };

    let total_wall_secs = t_all.elapsed().as_secs_f64();

    // Group outcomes by condition_index and compute ensemble statistics across seeds.
    let mut condition_stats: Vec<BTreeMap<String, EnsembleStats>> =
        Vec::with_capacity(conditions.len());
    let mut condition_files: Vec<Vec<String>> = vec![Vec::new(); conditions.len()];
    let mut seed_counts: Vec<usize> = vec![0; conditions.len()];

    for cond_idx in 0..conditions.len() {
        let mut per_obs: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        for o in outcomes.iter().filter(|o| o.condition_index == cond_idx) {
            condition_files[cond_idx].push(o.file_name.clone());
            seed_counts[cond_idx] += 1;
            for (k, &v) in &o.observables {
                per_obs.entry(k.clone()).or_default().push(v);
            }
        }
        let mut agg = BTreeMap::new();
        for (k, vals) in per_obs {
            if let Some(st) = ensemble_stats(&vals) {
                agg.insert(k, st);
            }
        }
        condition_stats.push(agg);
    }

    let conditions_json: Vec<Value> = conditions
        .iter()
        .enumerate()
        .map(|(idx, params)| {
            json!({
                "condition_index": idx,
                "params": params,
                "n_seeds": seed_counts[idx],
                "run_files": condition_files[idx],
                "observables": condition_stats[idx],
            })
        })
        .collect();

    let runs_json: Vec<Value> = outcomes
        .iter()
        .map(|o| {
            json!({
                "condition_index": o.condition_index,
                "seed": o.seed,
                "file": o.file_name,
                "wall_seconds": o.wall_secs,
            })
        })
        .collect();

    let axes_json: Vec<Value> = axes
        .iter()
        .map(|a| json!({ "path": a.path, "values": a.values }))
        .collect();

    let sweep_summary = json!({
        "name": base_cfg.name,
        "preset": preset_id,
        "config": config_path,
        "backend": match args.backend { BackendChoice::Cpu => "cpu", BackendChoice::Gpu => "gpu" },
        "steps": args.steps,
        "seeds": seeds,
        "fixed_overrides": fixed_overrides.params,
        "axes": axes_json,
        "total_runs": outcomes.len(),
        "wall_seconds": total_wall_secs,
        "conditions": conditions_json,
        "runs": runs_json,
    });

    let summary_path = args.out_dir.join("sweep_summary.json");
    save_summary_json(&summary_path, &sweep_summary)?;

    let table_path = args.out_dir.join("sweep_table.csv");
    write_sweep_table_csv(
        &table_path,
        &axes,
        &conditions,
        &condition_stats,
        &seed_counts,
    )?;

    println!(
        "Sweep complete: {} runs in {:.2}s -> {}, {}",
        outcomes.len(),
        total_wall_secs,
        summary_path.display(),
        table_path.display()
    );
    Ok(())
}

/// Resolves a list of file/directory arguments into sorted run summary JSON file paths.
fn resolve_summary_json_files(inputs: &[PathBuf], label: &str) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for path in inputs {
        if !path.exists() {
            bail!("{label} path `{}` does not exist.", path.display());
        }
        if path.is_dir() {
            let mut dir_files = Vec::new();
            for entry in fs::read_dir(path)
                .with_context(|| format!("failed to read directory `{}`", path.display()))?
            {
                let entry = entry?;
                let p = entry.path();
                if p.is_file()
                    && p.extension().and_then(|e| e.to_str()) == Some("json")
                    && p.file_name().and_then(|n| n.to_str()) != Some("sweep_summary.json")
                {
                    dir_files.push(p);
                }
            }
            dir_files.sort();
            files.extend(dir_files);
        } else {
            files.push(path.clone());
        }
    }
    if files.is_empty() {
        bail!("No summary JSON files found for {label}.");
    }
    Ok(files)
}

fn load_ensemble_observables(files: &[PathBuf], label: &str) -> Result<BTreeMap<String, Vec<f64>>> {
    let mut acc: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut valid_count = 0usize;
    for path in files {
        let text = fs::read_to_string(path)
            .with_context(|| format!("failed to read {label} JSON `{}`", path.display()))?;
        let val: Value = serde_json::from_str(&text)
            .with_context(|| format!("failed to parse {label} JSON `{}`", path.display()))?;
        if val.get("thermodynamics").is_none() {
            continue;
        }
        valid_count += 1;
        for (k, v) in extract_numeric_observables(&val) {
            acc.entry(k).or_default().push(v);
        }
    }
    if valid_count == 0 {
        bail!("No valid run summary JSON files (containing `thermodynamics`) found for {label}.");
    }
    Ok(acc)
}

#[derive(Debug, Clone)]
struct ObservableComparison {
    observable: String,
    baseline: EnsembleStats,
    candidate: EnsembleStats,
    delta: f64,
    rel_delta: Option<f64>,
    combined_sem: f64,
    z_score: Option<f64>,
}

fn write_compare_csv(path: &Path, rows: &[ObservableComparison]) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);
    writeln!(
        w,
        "observable,baseline_n,baseline_mean,baseline_std,baseline_sem,candidate_n,candidate_mean,candidate_std,candidate_sem,delta,rel_delta,combined_sem,z_score"
    )?;
    for r in rows {
        let rel = r.rel_delta.map(|v| format!("{v:.8}")).unwrap_or_default();
        let z = r.z_score.map(|v| format!("{v:.6}")).unwrap_or_default();
        writeln!(
            w,
            "{},{},{:.8},{:.8},{:.8},{},{:.8},{:.8},{:.8},{:.8},{},{:.8},{}",
            r.observable,
            r.baseline.n,
            r.baseline.mean,
            r.baseline.std,
            r.baseline.sem,
            r.candidate.n,
            r.candidate.mean,
            r.candidate.std,
            r.candidate.sem,
            r.delta,
            rel,
            r.combined_sem,
            z
        )?;
    }
    w.flush()?;
    Ok(())
}

/// Executes the `compare` subcommand.
pub fn cmd_compare(args: CompareArgs) -> Result<()> {
    let base_files = resolve_summary_json_files(&args.baseline, "baseline")?;
    let cand_files = resolve_summary_json_files(&args.against, "candidate")?;

    let base_obs = load_ensemble_observables(&base_files, "baseline")?;
    let cand_obs = load_ensemble_observables(&cand_files, "candidate")?;

    let mut rows = Vec::new();
    for (key, b_vals) in &base_obs {
        let Some(c_vals) = cand_obs.get(key) else {
            continue;
        };
        let (Some(b_st), Some(c_st)) = (ensemble_stats(b_vals), ensemble_stats(c_vals)) else {
            continue;
        };
        let delta = c_st.mean - b_st.mean;
        let rel_delta = if b_st.mean.abs() > 1e-12 {
            Some(delta / b_st.mean.abs())
        } else {
            None
        };
        let combined_sem = (b_st.sem.powi(2) + c_st.sem.powi(2)).sqrt();
        let z_score = if combined_sem > 1e-12 {
            Some(delta / combined_sem)
        } else {
            None
        };
        rows.push(ObservableComparison {
            observable: key.clone(),
            baseline: b_st,
            candidate: c_st,
            delta,
            rel_delta,
            combined_sem,
            z_score,
        });
    }

    if rows.is_empty() {
        bail!("No shared numeric observables found between baseline and candidate summaries.");
    }

    println!(
        "Comparing baseline (n={}) vs candidate (n={}) across {} shared observables:",
        base_files.len(),
        cand_files.len(),
        rows.len()
    );
    println!(
        "{:<42} {:>22} {:>22} {:>13} {:>10} {:>12}",
        "OBSERVABLE", "BASELINE (mean±sem)", "CANDIDATE (mean±sem)", "DELTA", "REL %", "COMB SEM"
    );
    println!("{}", "-".repeat(126));
    for r in &rows {
        let base_str = format!("{:.4} ± {:.4}", r.baseline.mean, r.baseline.sem);
        let cand_str = format!("{:.4} ± {:.4}", r.candidate.mean, r.candidate.sem);
        let rel_str = match r.rel_delta {
            Some(v) => format!("{:+.2}%", v * 100.0),
            None => "n/a".to_string(),
        };
        println!(
            "{:<42} {:>22} {:>22} {:>+13.4} {:>10} {:>12.4}",
            r.observable, base_str, cand_str, r.delta, rel_str, r.combined_sem
        );
    }

    if let Some(json_path) = &args.out_json {
        let obs_json: Vec<Value> = rows
            .iter()
            .map(|r| {
                json!({
                    "observable": r.observable,
                    "baseline": r.baseline,
                    "candidate": r.candidate,
                    "delta": r.delta,
                    "rel_delta": r.rel_delta,
                    "combined_sem": r.combined_sem,
                    "z_score": r.z_score,
                })
            })
            .collect();
        let report = json!({
            "baseline_files": base_files.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "candidate_files": cand_files.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "baseline_count": base_files.len(),
            "candidate_count": cand_files.len(),
            "observables": obs_json,
        });
        save_summary_json(json_path, &report)?;
        println!("Wrote Comparison JSON: {}", json_path.display());
    }

    if let Some(csv_path) = &args.out_csv {
        write_compare_csv(csv_path, &rows)?;
        println!("Wrote Comparison CSV: {}", csv_path.display());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn seed_sequences_are_unique_and_do_not_overflow() {
        assert!(super::resolve_seeds(Some(&[7, 7]), None, 1).is_err());
        assert!(super::resolve_seeds(None, Some(2), u64::MAX).is_err());
        assert_eq!(
            super::resolve_seeds(None, Some(1), u64::MAX).unwrap(),
            vec![u64::MAX]
        );
        assert_eq!(
            super::resolve_seeds(None, Some(2), u64::MAX - 1).unwrap(),
            vec![u64::MAX - 1, u64::MAX]
        );
        assert_eq!(
            super::resolve_seeds(Some(&[9, 2]), None, 1).unwrap(),
            vec![9, 2]
        );
    }
    use super::*;
    use hive_core::{find_preset, parse_yaml_config};

    #[test]
    fn validate_set_overrides_accepts_valid_and_rejects_unknown() {
        let cfg = parse_yaml_config(find_preset("06_stillinger_weber_3d").unwrap().yaml).unwrap();
        let overrides = parse_and_validate_set_overrides(
            &[
                "interactions.stillinger_weber.Si-Si-Si.lambda=30".to_string(),
                "simulation.targetVelocity=2.5".to_string(),
                "simulation.count=64".to_string(),
            ],
            &cfg,
        )
        .expect("valid overrides");
        let applied = cfg.apply_overrides(&overrides);
        assert_eq!(applied.simulation.count, 64);
        assert!((applied.simulation.target_velocity - 2.5).abs() < 1e-5);
        assert!(
            (applied
                .get_param_by_path("interactions.stillinger_weber.Si-Si-Si.lambda")
                .unwrap()
                - 30.0)
                .abs()
                < 1e-5
        );

        let err =
            parse_and_validate_set_overrides(&["interactions.unknown.path=1.0".to_string()], &cfg)
                .unwrap_err();
        assert!(err
            .to_string()
            .contains("Unknown or unsupported parameter path"));
    }

    #[test]
    fn linspace_and_cartesian_product_are_deterministic() {
        let cfg = parse_yaml_config(find_preset("06_stillinger_weber_3d").unwrap().yaml).unwrap();
        let a1 = parse_linspace_axis(
            "interactions.stillinger_weber.Si-Si-Si.lambda=10:30:3",
            &cfg,
        )
        .expect("linspace");
        assert_eq!(a1.values, vec![10.0, 20.0, 30.0]);
        let a2 = parse_param_axis("simulation.targetVelocity=0.5,1.5", &cfg).expect("param");
        let grid = expand_cartesian_grid(&[a1, a2]).expect("cartesian grid");
        assert_eq!(grid.len(), 6);
        assert_eq!(
            grid[0].get("interactions.stillinger_weber.Si-Si-Si.lambda"),
            Some(&10.0)
        );
        assert_eq!(grid[0].get("simulation.targetVelocity"), Some(&0.5));
        assert_eq!(
            grid[5].get("interactions.stillinger_weber.Si-Si-Si.lambda"),
            Some(&30.0)
        );
        assert_eq!(grid[5].get("simulation.targetVelocity"), Some(&1.5));
    }

    #[test]
    fn sweep_and_compare_end_to_end_cpu() {
        let tmp_root = std::env::temp_dir().join(format!(
            "hive_app_sweep_compare_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_root);
        let sweep_dir = tmp_root.join("sweep");
        let base_dir = tmp_root.join("base");
        let cand_dir = tmp_root.join("cand");
        let diff_json = tmp_root.join("diff.json");
        let diff_csv = tmp_root.join("diff.csv");

        // 2 values x 2 seeds = 4 runs on CPU
        cmd_sweep(SweepArgs {
            config: None,
            preset: Some("01_morse_liquids".to_string()),
            params: vec!["simulation.targetVelocity=1.0,4.0".to_string()],
            linspace: vec![],
            set: vec!["simulation.count=32".to_string()],
            seeds: Some(vec![1, 2]),
            seed_count: None,
            seed_start: 1,
            steps: 20,
            backend: BackendChoice::Cpu,
            out_dir: sweep_dir.clone(),
        })
        .expect("cmd_sweep");

        assert!(sweep_dir.join("run_c000_s1.json").is_file());
        assert!(sweep_dir.join("run_c000_s2.json").is_file());
        assert!(sweep_dir.join("run_c001_s1.json").is_file());
        assert!(sweep_dir.join("run_c001_s2.json").is_file());
        assert!(sweep_dir.join("sweep_summary.json").is_file());
        assert!(sweep_dir.join("sweep_table.csv").is_file());

        let summary_val: Value = serde_json::from_str(
            &fs::read_to_string(sweep_dir.join("sweep_summary.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(summary_val["total_runs"], 4);
        assert_eq!(summary_val["conditions"].as_array().unwrap().len(), 2);

        let csv_text = fs::read_to_string(sweep_dir.join("sweep_table.csv")).unwrap();
        assert_eq!(csv_text.lines().count(), 3); // header + 2 conditions

        // Copy condition 0 runs to base_dir and condition 1 runs to cand_dir, then run compare
        fs::create_dir_all(&base_dir).unwrap();
        fs::create_dir_all(&cand_dir).unwrap();
        fs::copy(
            sweep_dir.join("run_c000_s1.json"),
            base_dir.join("run_c000_s1.json"),
        )
        .unwrap();
        fs::copy(
            sweep_dir.join("run_c000_s2.json"),
            base_dir.join("run_c000_s2.json"),
        )
        .unwrap();
        fs::copy(
            sweep_dir.join("run_c001_s1.json"),
            cand_dir.join("run_c001_s1.json"),
        )
        .unwrap();
        fs::copy(
            sweep_dir.join("run_c001_s2.json"),
            cand_dir.join("run_c001_s2.json"),
        )
        .unwrap();

        cmd_compare(CompareArgs {
            baseline: vec![base_dir],
            against: vec![cand_dir],
            out_json: Some(diff_json.clone()),
            out_csv: Some(diff_csv.clone()),
        })
        .expect("cmd_compare");

        let cmp_val: Value =
            serde_json::from_str(&fs::read_to_string(&diff_json).unwrap()).unwrap();
        assert_eq!(cmp_val["baseline_count"], 2);
        assert_eq!(cmp_val["candidate_count"], 2);
        let obs = cmp_val["observables"].as_array().unwrap();
        assert!(obs
            .iter()
            .any(|o| o["observable"] == "thermodynamics.temperature"));
        assert!(obs
            .iter()
            .any(|o| o["observable"] == "order_parameters.psi6_global"));
        assert!(diff_csv.is_file());

        let _ = fs::remove_dir_all(&tmp_root);
    }

    #[test]
    fn oversized_axis_and_seed_counts_are_rejected_before_allocation() {
        let cfg = parse_yaml_config(find_preset("01_morse_liquids").unwrap().yaml).unwrap();

        let over_axis = MAX_SWEEP_AXIS_VALUES + 1;
        let linspace_err =
            parse_linspace_axis(&format!("simulation.targetVelocity=1:2:{over_axis}"), &cfg)
                .unwrap_err();
        assert!(linspace_err.to_string().contains(&over_axis.to_string()));
        assert!(linspace_err
            .to_string()
            .contains(&MAX_SWEEP_AXIS_VALUES.to_string()));

        let max_usize_err = parse_linspace_axis(
            &format!("simulation.targetVelocity=1:2:{}", usize::MAX),
            &cfg,
        )
        .unwrap_err();
        assert!(max_usize_err
            .to_string()
            .contains(&MAX_SWEEP_AXIS_VALUES.to_string()));

        let oversized_param_vals = std::iter::repeat_n("1.0", over_axis)
            .collect::<Vec<_>>()
            .join(",");
        let param_err = parse_param_axis(
            &format!("simulation.targetVelocity={oversized_param_vals}"),
            &cfg,
        )
        .unwrap_err();
        assert!(param_err.to_string().contains(&over_axis.to_string()));
        assert!(param_err
            .to_string()
            .contains(&MAX_SWEEP_AXIS_VALUES.to_string()));

        let over_seeds = MAX_SWEEP_SEEDS + 1;
        let seed_count_err = resolve_seeds(None, Some(over_seeds), 1).unwrap_err();
        assert!(seed_count_err.to_string().contains(&over_seeds.to_string()));
        assert!(seed_count_err
            .to_string()
            .contains(&MAX_SWEEP_SEEDS.to_string()));

        let seed_max_err = resolve_seeds(None, Some(usize::MAX), 1).unwrap_err();
        assert!(seed_max_err
            .to_string()
            .contains(&MAX_SWEEP_SEEDS.to_string()));

        let oversized_seed_list: Vec<u64> = (0..over_seeds as u64).collect();
        let seeds_list_err = resolve_seeds(Some(&oversized_seed_list), None, 1).unwrap_err();
        assert!(seeds_list_err.to_string().contains(&over_seeds.to_string()));
        assert!(seeds_list_err
            .to_string()
            .contains(&MAX_SWEEP_SEEDS.to_string()));
    }

    #[test]
    fn cartesian_grid_and_total_jobs_enforce_checked_limits() {
        let a1 = SweepAxis {
            path: "simulation.targetVelocity".to_string(),
            values: vec![1.0; 1_000],
        };
        let a2 = SweepAxis {
            path: "simulation.dT".to_string(),
            values: vec![0.001; 1_000],
        };
        let a3 = SweepAxis {
            path: "simulation.size.x".to_string(),
            values: vec![10.0; 1_000],
        };
        let grid_err = expand_cartesian_grid(&[a1, a2, a3]).unwrap_err();
        assert!(grid_err.to_string().contains(&MAX_SWEEP_JOBS.to_string()));

        let overflow_err = checked_total_jobs(usize::MAX, 2).unwrap_err();
        assert!(overflow_err.to_string().contains("overflows usize"));

        let over_jobs_err = checked_total_jobs(1_000, 101).unwrap_err();
        assert!(over_jobs_err.to_string().contains("101000"));
        assert!(over_jobs_err
            .to_string()
            .contains(&MAX_SWEEP_JOBS.to_string()));
    }

    #[test]
    fn cmd_sweep_rejects_oversized_jobs_without_creating_out_dir() {
        let out_dir = std::env::temp_dir().join(format!(
            "hive_app_oversized_sweep_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&out_dir);

        // 1_000 conditions x 101 seeds = 101_000 > MAX_SWEEP_JOBS (100_000)
        let err = cmd_sweep(SweepArgs {
            config: None,
            preset: Some("01_morse_liquids".to_string()),
            params: vec![],
            linspace: vec!["simulation.targetVelocity=1:2:1000".to_string()],
            set: vec![],
            seeds: None,
            seed_count: Some(101),
            seed_start: 1,
            steps: 1,
            backend: BackendChoice::Cpu,
            out_dir: out_dir.clone(),
        })
        .unwrap_err();

        assert!(err.to_string().contains(&MAX_SWEEP_JOBS.to_string()));
        assert!(
            !out_dir.exists(),
            "rejected sweep must not create output directory"
        );
    }
}
