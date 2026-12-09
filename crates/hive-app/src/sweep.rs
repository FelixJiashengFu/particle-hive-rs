use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};
use hive_core::{RuntimeOverrides, SimulationConfig};
use serde_json::{json, Value};

use crate::cli::SweepArgs;
use crate::config_io::load_config_source;
use crate::export_helpers::save_summary_json;
use crate::headless::run_headless_summary;

/// A single parsed `--param <PATH>=<VALUES_OR_RANGE>` sweep dimension.
#[derive(Debug, Clone, PartialEq)]
pub struct SweepParamSpec {
    pub path: String,
    pub values: Vec<f32>,
}

/// Parses a single `--set <PATH=VALUE>` override flag.
pub fn parse_set_override(spec: &str) -> Result<(String, f32)> {
    let Some((raw_path, raw_val)) = spec.split_once('=') else {
        bail!("invalid --set `{spec}`: expected `PATH=VALUE`");
    };
    let path = raw_path.trim();
    if path.is_empty() {
        bail!("invalid --set `{spec}`: parameter path cannot be empty");
    }
    let val_str = raw_val.trim();
    let val: f32 = val_str.parse().with_context(|| {
        format!("invalid value `{val_str}` for parameter `{path}`: expected a finite number")
    })?;
    if !val.is_finite() {
        bail!("invalid value `{val_str}` for parameter `{path}`: must be finite");
    }
    Ok((path.to_string(), val))
}

/// Parses a single `--param <PATH>=<VALUES_OR_RANGE>` flag.
///
/// Supported value formats:
/// - Explicit comma-separated list: `0.5,1.0,1.5,2.0`
/// - Linearly spaced range: `START:END:COUNT` (inclusive endpoints, `COUNT >= 1`)
pub fn parse_param_spec(spec: &str) -> Result<SweepParamSpec> {
    let Some((raw_path, raw_rhs)) = spec.split_once('=') else {
        bail!("invalid --param `{spec}`: expected `PATH=v1,v2,...` or `PATH=START:END:COUNT`");
    };
    let path = raw_path.trim();
    if path.is_empty() {
        bail!("invalid --param `{spec}`: parameter path cannot be empty");
    }
    let rhs = raw_rhs.trim();
    if rhs.is_empty() {
        bail!("invalid --param `{spec}`: value list or range cannot be empty");
    }

    let values = if rhs.contains(':') {
        let parts: Vec<&str> = rhs.split(':').collect();
        if parts.len() != 3 {
            bail!("invalid range `{rhs}` for parameter `{path}`: expected `START:END:COUNT`");
        }
        let start: f64 = parts[0].trim().parse().with_context(|| {
            format!(
                "invalid range start `{}` for parameter `{path}`",
                parts[0].trim()
            )
        })?;
        let end: f64 = parts[1].trim().parse().with_context(|| {
            format!(
                "invalid range end `{}` for parameter `{path}`",
                parts[1].trim()
            )
        })?;
        let count: usize = parts[2].trim().parse().with_context(|| {
            format!(
                "invalid range count `{}` for parameter `{path}`: expected a positive integer",
                parts[2].trim()
            )
        })?;
        if !start.is_finite() || !end.is_finite() {
            bail!("invalid range `{rhs}` for parameter `{path}`: start and end must be finite");
        }
        if count == 0 {
            bail!("invalid range `{rhs}` for parameter `{path}`: COUNT must be >= 1");
        }
        if count == 1 {
            vec![start as f32]
        } else {
            let denom = (count - 1) as f64;
            (0..count)
                .map(|i| (start + (end - start) * (i as f64 / denom)) as f32)
                .collect()
        }
    } else {
        let mut out = Vec::new();
        for item in rhs.split(',') {
            let trimmed = item.trim();
            if trimmed.is_empty() {
                bail!("invalid value list `{rhs}` for parameter `{path}`: empty entry");
            }
            let v: f32 = trimmed.parse().with_context(|| {
                format!(
                    "invalid value `{trimmed}` for parameter `{path}`: expected a finite number"
                )
            })?;
            if !v.is_finite() {
                bail!("invalid value `{trimmed}` for parameter `{path}`: must be finite");
            }
            out.push(v);
        }
        if out.is_empty() {
            bail!("invalid value list `{rhs}` for parameter `{path}`: at least one value required");
        }
        out
    };

    Ok(SweepParamSpec {
        path: path.to_string(),
        values,
    })
}

/// Validates that `path` is accepted by `SimulationConfig::set_param_by_path` on `base_cfg`.
pub fn validate_param_path(
    base_cfg: &SimulationConfig,
    path: &str,
    sample_value: f32,
) -> Result<()> {
    let mut probe = base_cfg.clone();
    if !probe.set_param_by_path(path, sample_value) {
        bail!(
            "invalid parameter path `{path}`: not a recognized simulation, particle, or interaction parameter for `{}`",
            base_cfg.name
        );
    }
    Ok(())
}

/// Parses repeatable `--set` flags, validates every path against `base_cfg`, and builds `RuntimeOverrides`.
pub fn parse_and_validate_set_overrides(
    base_cfg: &SimulationConfig,
    specs: &[String],
) -> Result<RuntimeOverrides> {
    let mut overrides = RuntimeOverrides::default();
    for spec in specs {
        let (path, value) = parse_set_override(spec)?;
        validate_param_path(base_cfg, &path, value)?;
        overrides.params.insert(path, value);
    }
    Ok(overrides)
}

/// Executes the `sweep` headless parameter sweep subcommand.
pub fn cmd_sweep(args: SweepArgs) -> Result<()> {
    if args.config.is_none() && args.preset.is_none() {
        bail!("`sweep` requires either <CONFIG_YML> or --preset <id>.");
    }
    if args.param.is_empty() || args.param.len() > 2 {
        bail!(
            "`sweep` requires 1 or 2 `--param` specifications (got {}).",
            args.param.len()
        );
    }
    if args.seeds.is_empty() {
        bail!("`sweep` requires at least one seed in `--seeds`.");
    }

    let loaded = load_config_source(
        args.config.as_deref(),
        args.preset.as_deref(),
        "01_morse_liquids",
    )?;
    let base_cfg = loaded.config;

    // Validate fixed `--set` overrides fail-fast before any simulation runs.
    let fixed_overrides = parse_and_validate_set_overrides(&base_cfg, &args.set)?;

    // Parse and validate every `--param` spec fail-fast before any simulation runs.
    let mut param_specs = Vec::with_capacity(args.param.len());
    for raw in &args.param {
        let spec = parse_param_spec(raw)?;
        if param_specs
            .iter()
            .any(|existing: &SweepParamSpec| existing.path == spec.path)
        {
            bail!("duplicate `--param` path `{}`", spec.path);
        }
        validate_param_path(&base_cfg, &spec.path, spec.values[0])?;
        param_specs.push(spec);
    }

    // Build Cartesian product of parameter assignments.
    let mut param_points: Vec<Vec<(String, f32)>> = vec![Vec::new()];
    for spec in &param_specs {
        let mut next = Vec::with_capacity(param_points.len() * spec.values.len());
        for prefix in &param_points {
            for &v in &spec.values {
                let mut combo = prefix.clone();
                combo.push((spec.path.clone(), v));
                next.push(combo);
            }
        }
        param_points = next;
    }

    let total_runs = param_points.len() * args.seeds.len();
    fs::create_dir_all(&args.out_dir).with_context(|| {
        format!(
            "failed to create sweep output directory `{}`",
            args.out_dir.display()
        )
    })?;
    let runs_dir = args.out_dir.join("runs");
    if args.save_runs {
        fs::create_dir_all(&runs_dir).with_context(|| {
            format!(
                "failed to create per-run output directory `{}`",
                runs_dir.display()
            )
        })?;
    }

    println!(
        "Starting sweep on `{}` ({} runs: {} parameter point(s) × {} seed(s), steps={}, backend={:?})",
        base_cfg.name,
        total_runs,
        param_points.len(),
        args.seeds.len(),
        args.steps,
        args.backend
    );

    let mut csv_lines = Vec::with_capacity(total_runs + 1);
    let mut header = vec!["run_index".to_string(), "seed".to_string()];
    for spec in &param_specs {
        header.push(spec.path.clone());
    }
    header.extend(
        [
            "step",
            "sim_time",
            "wall_seconds",
            "temperature",
            "kinetic_energy",
            "potential_energy",
            "total_energy",
            "pressure",
            "mean_temperature",
            "mean_total_energy",
            "mean_pressure",
            "psi4_global",
            "psi6_global",
            "q4_global",
            "q6_global",
            "num_clusters",
            "largest_cluster",
            "mean_cluster_size",
            "noise_count",
            "diffusion_d",
            "sq_peak_q",
            "sq_peak_s",
        ]
        .into_iter()
        .map(String::from),
    );
    csv_lines.push(header.join(","));

    let mut manifest_runs = Vec::with_capacity(total_runs);
    let mut run_index = 0usize;

    for point in &param_points {
        for &seed in &args.seeds {
            let mut overrides = fixed_overrides.clone();
            let mut param_map = BTreeMap::new();
            for (path, val) in point {
                overrides.params.insert(path.clone(), *val);
                param_map.insert(path.clone(), *val);
            }
            let run_cfg = base_cfg.apply_overrides(&overrides);
            let (summary, wall_secs) =
                run_headless_summary(&run_cfg, args.backend, seed, args.steps)?;

            let run_file = if args.save_runs {
                let rel = format!("runs/run_{run_index:04}.json");
                let abs = args.out_dir.join(&rel);
                save_summary_json(&abs, &summary)?;
                Some(rel)
            } else {
                None
            };

            let mut row = vec![run_index.to_string(), seed.to_string()];
            for (_, val) in point {
                row.push(format!("{val}"));
            }
            row.push(json_str(&summary["step"]));
            row.push(json_num(&summary["sim_time"]));
            row.push(format!("{wall_secs:.6}"));
            row.push(json_num(&summary["thermodynamics"]["temperature"]));
            row.push(json_num(&summary["thermodynamics"]["kinetic_energy"]));
            row.push(json_num(&summary["thermodynamics"]["potential_energy"]));
            row.push(json_num(&summary["thermodynamics"]["total_energy"]));
            row.push(json_num(&summary["thermodynamics"]["pressure"]));
            row.push(json_num(
                &summary["statistics"]["thermo"]["temperature"]["mean"],
            ));
            row.push(json_num(&summary["statistics"]["thermo"]["total"]["mean"]));
            row.push(json_num(
                &summary["statistics"]["thermo"]["pressure"]["mean"],
            ));
            row.push(json_num(&summary["order_parameters"]["psi4_global"]));
            row.push(json_num(&summary["order_parameters"]["psi6_global"]));
            row.push(json_num(&summary["order_parameters"]["q4_global"]));
            row.push(json_num(&summary["order_parameters"]["q6_global"]));
            row.push(json_str(&summary["clusters"]["num_clusters"]));
            row.push(json_str(&summary["clusters"]["largest_cluster"]));
            row.push(json_num(&summary["clusters"]["mean_size"]));
            row.push(json_str(&summary["clusters"]["noise_count"]));
            row.push(json_num(&summary["statistics"]["diffusion"]["d"]));
            row.push(json_num(
                &summary["statistics"]["structure_factor_peak"]["q"],
            ));
            row.push(json_num(
                &summary["statistics"]["structure_factor_peak"]["s"],
            ));
            csv_lines.push(row.join(","));

            let params_desc: Vec<String> = point.iter().map(|(k, v)| format!("{k}={v}")).collect();
            println!(
                "  [{}/{}] seed={} {} | T={} | psi6={} | clusters={} ({:.2}s)",
                run_index + 1,
                total_runs,
                seed,
                params_desc.join(", "),
                json_num(&summary["thermodynamics"]["temperature"]),
                json_num(&summary["order_parameters"]["psi6_global"]),
                json_str(&summary["clusters"]["num_clusters"]),
                wall_secs
            );

            manifest_runs.push(json!({
                "run_index": run_index,
                "seed": seed,
                "params": param_map,
                "wall_seconds": wall_secs,
                "summary_file": run_file,
                "summary": summary,
            }));

            run_index += 1;
        }
    }

    let csv_path = args.out_dir.join("sweep_summary.csv");
    write_text_file(&csv_path, &format!("{}\n", csv_lines.join("\n")))?;

    let manifest = json!({
        "config_name": base_cfg.name,
        "preset_id": loaded.preset_id,
        "config_path": args.config.as_ref().map(|p| p.display().to_string()),
        "backend": format!("{:?}", args.backend).to_lowercase(),
        "steps": args.steps,
        "seeds": args.seeds,
        "fixed_overrides": fixed_overrides.params,
        "params": param_specs.iter().map(|p| json!({
            "path": p.path,
            "values": p.values,
        })).collect::<Vec<_>>(),
        "total_runs": total_runs,
        "summary_csv": "sweep_summary.csv",
        "runs": manifest_runs,
    });
    let manifest_path = args.out_dir.join("sweep_manifest.json");
    save_summary_json(&manifest_path, &manifest)?;

    println!(
        "Sweep complete: {} runs -> {} & {}",
        total_runs,
        csv_path.display(),
        manifest_path.display()
    );
    Ok(())
}

fn write_text_file(path: &Path, content: &str) -> Result<()> {
    fs::write(path, content).with_context(|| format!("failed to write `{}`", path.display()))
}

fn json_num(v: &Value) -> String {
    v.as_f64()
        .filter(|x| x.is_finite())
        .map(|x| format!("{x:.6}"))
        .unwrap_or_default()
}

fn json_str(v: &Value) -> String {
    if let Some(u) = v.as_u64() {
        u.to_string()
    } else if let Some(i) = v.as_i64() {
        i.to_string()
    } else if let Some(s) = v.as_str() {
        s.to_string()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::BackendChoice;
    use hive_core::{builtin_presets, parse_yaml_config};

    #[test]
    fn parse_set_override_valid_and_invalid() {
        let (k, v) = parse_set_override("simulation.target_velocity=2.5").unwrap();
        assert_eq!(k, "simulation.target_velocity");
        assert!((v - 2.5).abs() < 1e-6);

        let (k2, v2) = parse_set_override("interactions.morse.A-A.depth=-1.25").unwrap();
        assert_eq!(k2, "interactions.morse.A-A.depth");
        assert!((v2 + 1.25).abs() < 1e-6);

        assert!(parse_set_override("missing_equals").is_err());
        assert!(parse_set_override("=1.0").is_err());
        assert!(parse_set_override("simulation.dt=notanumber").is_err());
        assert!(parse_set_override("simulation.dt=NaN").is_err());
    }

    #[test]
    fn parse_param_spec_list_and_range() {
        let list = parse_param_spec("simulation.target_velocity=0.5,1.0,2.0").unwrap();
        assert_eq!(list.path, "simulation.target_velocity");
        assert_eq!(list.values, vec![0.5, 1.0, 2.0]);

        let range = parse_param_spec("simulation.target_velocity=0.5:2.0:4").unwrap();
        assert_eq!(range.path, "simulation.target_velocity");
        assert_eq!(range.values.len(), 4);
        assert!((range.values[0] - 0.5).abs() < 1e-6);
        assert!((range.values[1] - 1.0).abs() < 1e-6);
        assert!((range.values[2] - 1.5).abs() < 1e-6);
        assert!((range.values[3] - 2.0).abs() < 1e-6);

        let single = parse_param_spec("simulation.dt=0.01:0.05:1").unwrap();
        assert_eq!(single.values, vec![0.01]);

        assert!(parse_param_spec("simulation.dt=0.01:0.05:0").is_err());
        assert!(parse_param_spec("simulation.dt=0.01:0.05").is_err());
        assert!(parse_param_spec("simulation.dt=").is_err());
    }

    #[test]
    fn validate_param_path_fails_fast_on_unknown_path() {
        let cfg = parse_yaml_config(builtin_presets()[0].yaml).unwrap();
        assert!(validate_param_path(&cfg, "simulation.target_velocity", 2.0).is_ok());

        let err = validate_param_path(&cfg, "simulation.nonexistent", 1.0)
            .expect_err("unknown path must fail");
        let msg = err.to_string();
        assert!(
            msg.contains("simulation.nonexistent"),
            "error message should name invalid path, got: {msg}"
        );
    }

    #[test]
    fn cmd_sweep_runs_cpu_sweep_and_writes_csv_and_manifest() {
        let tmp = std::env::temp_dir().join(format!("hive_sweep_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);

        let args = SweepArgs {
            config: None,
            preset: Some("01_morse_liquids".to_string()),
            param: vec!["simulation.target_velocity=0.5:2.0:4".to_string()],
            set: vec!["simulation.dt=0.005".to_string()],
            seeds: vec![42],
            steps: 10,
            backend: BackendChoice::Cpu,
            out_dir: tmp.clone(),
            save_runs: true,
        };
        cmd_sweep(args).expect("cpu sweep should succeed");

        let csv_text = fs::read_to_string(tmp.join("sweep_summary.csv")).expect("read csv");
        let lines: Vec<&str> = csv_text.lines().collect();
        assert_eq!(lines.len(), 5, "1 header + 4 data rows");
        assert!(lines[0].contains("simulation.target_velocity"));

        let manifest_text =
            fs::read_to_string(tmp.join("sweep_manifest.json")).expect("read manifest");
        let manifest: Value = serde_json::from_str(&manifest_text).expect("valid json");
        assert_eq!(manifest["total_runs"], 4);
        assert_eq!(manifest["runs"].as_array().unwrap().len(), 4);
        assert!(tmp.join("runs/run_0000.json").exists());
        assert!(tmp.join("runs/run_0003.json").exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn cmd_sweep_rejects_invalid_param_path_before_running() {
        let tmp =
            std::env::temp_dir().join(format!("hive_sweep_invalid_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);

        let args = SweepArgs {
            config: None,
            preset: Some("01_morse_liquids".to_string()),
            param: vec!["simulation.nonexistent=1.0,2.0".to_string()],
            set: vec![],
            seeds: vec![42],
            steps: 10,
            backend: BackendChoice::Cpu,
            out_dir: tmp.clone(),
            save_runs: false,
        };
        let err = cmd_sweep(args).expect_err("invalid param path must fail");
        assert!(err.to_string().contains("simulation.nonexistent"));
        assert!(!tmp.exists(), "should fail fast before creating output dir");
    }
}
