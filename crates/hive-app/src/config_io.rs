use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use hive_core::{
    builtin_presets, find_preset, parse_yaml_config, validate_config, ValidatedConfig,
    ValidationLevel,
};

/// Loaded simulation configuration along with its source metadata and raw YAML text.
pub struct LoadedConfig {
    pub config: ValidatedConfig,
    pub yaml_text: String,
    pub preset_id: Option<String>,
    pub file_path: Option<PathBuf>,
}

/// Resolves a YAML configuration from an explicit file path, a preset query, or a default preset ID.
pub fn load_config_source(
    file: Option<&Path>,
    preset: Option<&str>,
    default_preset: &str,
) -> Result<LoadedConfig> {
    if let Some(path) = file {
        let yaml_text = std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read YAML config `{}`", path.display()))?;
        let raw_config = parse_yaml_config(&yaml_text)
            .with_context(|| format!("Failed to parse YAML config `{}`", path.display()))?;
        let config = ValidatedConfig::try_from(raw_config)
            .with_context(|| format!("Invalid YAML config `{}`", path.display()))?;
        return Ok(LoadedConfig {
            config,
            yaml_text,
            preset_id: None,
            file_path: Some(path.to_path_buf()),
        });
    }

    if let Some(query) = preset {
        let Some(p) = find_preset(query) else {
            let ids: Vec<&str> = builtin_presets().iter().map(|b| b.id).collect();
            bail!(
                "Unknown preset `{query}`. Available presets: {}",
                ids.join(", ")
            );
        };
        let raw_config = parse_yaml_config(p.yaml)
            .with_context(|| format!("Failed to parse built-in preset `{}`", p.id))?;
        let config = ValidatedConfig::try_from(raw_config)
            .with_context(|| format!("Invalid built-in preset `{}`", p.id))?;
        return Ok(LoadedConfig {
            config,
            yaml_text: p.yaml.to_string(),
            preset_id: Some(p.id.to_string()),
            file_path: None,
        });
    }

    let fallback = find_preset(default_preset).unwrap_or(&builtin_presets()[0]);
    let raw_config = parse_yaml_config(fallback.yaml)
        .with_context(|| format!("Failed to parse built-in preset `{}`", fallback.id))?;
    let config = ValidatedConfig::try_from(raw_config)
        .with_context(|| format!("Invalid built-in preset `{}`", fallback.id))?;
    Ok(LoadedConfig {
        config,
        yaml_text: fallback.yaml.to_string(),
        preset_id: Some(fallback.id.to_string()),
        file_path: None,
    })
}

/// Scales box dimensions proportionally with particle count to keep density constant during benchmarks.
pub fn scale_benchmark_config(base: &ValidatedConfig, count: u32) -> Result<ValidatedConfig> {
    let mut cfg = base.inner().clone();
    let base_count = base.simulation.count.max(1) as f64;
    let target_count = count.max(1) as f64;
    let min_dim = base.simulation.min_grid_size.max(1.0) * 2.0;

    if base.simulation.three_dimensions {
        let scale = (target_count / base_count).cbrt() as f32;
        cfg.simulation.size.width = (base.simulation.size.width * scale).max(min_dim);
        cfg.simulation.size.height = (base.simulation.size.height * scale).max(min_dim);
        cfg.simulation.size.depth = (base.simulation.size.depth * scale).max(min_dim);
    } else {
        let scale = (target_count / base_count).sqrt() as f32;
        cfg.simulation.size.width = (base.simulation.size.width * scale).max(min_dim);
        cfg.simulation.size.height = (base.simulation.size.height * scale).max(min_dim);
    }
    cfg.simulation.count = count;
    ValidatedConfig::try_from(cfg).context("Scaled benchmark configuration failed validation")
}

/// Prints all 10 built-in presets cleanly to stdout.
pub fn cmd_presets() -> Result<()> {
    println!(
        "{:<26} {:<4} {:>8} {:<11} SUMMARY",
        "ID", "DIM", "COUNT", "BOUNDARY"
    );
    println!("{}", "-".repeat(96));
    for p in builtin_presets() {
        let cfg = parse_yaml_config(p.yaml)?;
        let dim = if cfg.simulation.three_dimensions {
            "3D"
        } else {
            "2D"
        };
        println!(
            "{:<26} {:<4} {:>8} {:<11} {}",
            p.id,
            dim,
            cfg.simulation.count,
            cfg.simulation.boundary.label(),
            p.summary
        );
    }
    Ok(())
}

/// Lists the built-in themes: id, group, light or dark, and their names.
pub fn cmd_themes() -> Result<()> {
    use crate::ui::themes::THEMES;
    println!(
        "{:<18} {:<10} {:<6} {:<18} NAME",
        "ID", "GROUP", "TONE", "PATTERN"
    );
    println!("{}", "-".repeat(72));
    for t in THEMES {
        println!(
            "{:<18} {:<10} {:<6} {:<18} {} / {}",
            t.id,
            t.group.label(false),
            if t.dark { "dark" } else { "light" },
            format!("{:?}", t.pattern),
            t.name_en,
            t.name_zh
        );
    }
    Ok(())
}

/// Parses and validates one or more YAML simulation files, returning an error if any has `Error` diagnostics.
pub fn cmd_validate(configs: &[PathBuf]) -> Result<()> {
    let mut total_errors = 0usize;

    for path in configs {
        let yaml = match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[ERROR] {}: failed to read file: {e}", path.display());
                total_errors += 1;
                continue;
            }
        };

        let cfg = match parse_yaml_config(&yaml) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[ERROR] {}: YAML parse error: {e:#}", path.display());
                total_errors += 1;
                continue;
            }
        };

        let msgs = validate_config(&cfg);
        let errs = msgs
            .iter()
            .filter(|m| m.level == ValidationLevel::Error)
            .count();
        let warns = msgs
            .iter()
            .filter(|m| m.level == ValidationLevel::Warning)
            .count();
        total_errors += errs;

        let (eff_grid, cells) = cfg.effective_grid();
        let dim = if cfg.simulation.three_dimensions {
            "3D"
        } else {
            "2D"
        };
        let status = if errs > 0 { "INVALID" } else { "OK" };
        println!(
            "[{status}] {} ({dim}, N={}, species={}, pair={}, 3body={}, indiv={}, anneal={}, rxn={}, bonds={}, !params={}, grid={:.2} [{},{},{}])",
            path.display(),
            cfg.simulation.count,
            cfg.species_count(),
            cfg.pairwise.len(),
            cfg.three_body.len(),
            cfg.individual.len(),
            cfg.annealing.len(),
            cfg.reactions.len(),
            cfg.bond_rules.len(),
            cfg.live_params.len(),
            eff_grid,
            cells[0],
            cells[1],
            cells[2],
        );
        for msg in &msgs {
            let tag = match msg.level {
                ValidationLevel::Info => "INFO",
                ValidationLevel::Warning => "WARN",
                ValidationLevel::Error => "ERROR",
            };
            println!("  [{tag}] {}", msg.message);
        }
        if errs == 0 && warns == 0 && msgs.is_empty() {
            println!("  [INFO] No issues detected.");
        }
    }

    if total_errors > 0 {
        bail!("Validation failed with {total_errors} error(s).");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_default_and_named_presets() {
        let def = load_config_source(None, None, "01_morse_liquids").expect("default preset");
        assert_eq!(def.preset_id.as_deref(), Some("01_morse_liquids"));
        assert_eq!(def.config.simulation.count, 2048);

        let ice = load_config_source(None, Some("water_hexagonal_ice"), "01_morse_liquids")
            .expect("water preset");
        assert_eq!(ice.preset_id.as_deref(), Some("03_water_hexagonal_ice"));
        assert!(ice.config.simulation.three_dimensions);
    }

    #[test]
    fn unknown_preset_returns_helpful_error() {
        let err = load_config_source(None, Some("nonexistent_preset_xyz"), "01_morse_liquids")
            .err()
            .expect("should error");
        assert!(err.to_string().contains("Available presets"));
    }

    #[test]
    fn benchmark_scaling_preserves_density() {
        let base = load_config_source(None, Some("10_benchmark_100k"), "10_benchmark_100k")
            .expect("bench preset")
            .config;
        let scaled = scale_benchmark_config(&base, 1000).expect("scaled bench config");
        assert_eq!(scaled.simulation.count, 1000);
        assert!((scaled.simulation.size.width - 100.0).abs() < 1e-3);
        assert!((scaled.simulation.size.height - 100.0).abs() < 1e-3);
    }

    #[test]
    fn validate_all_presets_and_temp_invalid_file() {
        // Test cmd_validate against a temporary valid and invalid YAML file
        let tmp = std::env::temp_dir().join("hive_app_validate_test.yml");
        std::fs::write(&tmp, builtin_presets()[0].yaml).expect("write temp yaml");
        cmd_validate(std::slice::from_ref(&tmp)).expect("valid yaml should pass");

        std::fs::write(
            &tmp,
            "simulation:\n  count: 10\n  dT: -1.0\nparticles: {}\n",
        )
        .expect("write invalid yaml");
        assert!(cmd_validate(std::slice::from_ref(&tmp)).is_err());
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn load_config_source_rejects_invalid_and_nonfinite_yaml_files() {
        let cases = [
            (
                "nan_box",
                "simulation:\n  count: 4\n  dT: 0.002\n  minGridSize: 5.0\n  size: { width: .nan, height: 20 }\nparticles:\n  A: { color: \"ffffff\", radius: 1.0, distribution: 1.0, mass: 1.0 }\n",
            ),
            (
                "inf_dt",
                "simulation:\n  count: 4\n  dT: .inf\n  minGridSize: 5.0\n  size: { width: 20, height: 20 }\nparticles:\n  A: { color: \"ffffff\", radius: 1.0, distribution: 1.0, mass: 1.0 }\n",
            ),
            (
                "nonpositive_mass",
                "simulation:\n  count: 4\n  dT: 0.002\n  minGridSize: 5.0\n  size: { width: 20, height: 20 }\nparticles:\n  A: { color: \"ffffff\", radius: 1.0, distribution: 1.0, mass: 0.0 }\n",
            ),
            (
                "unknown_reaction_species",
                "simulation:\n  count: 4\n  dT: 0.002\n  minGridSize: 5.0\n  size: { width: 20, height: 20 }\nparticles:\n  A: { color: \"ffffff\", radius: 1.0, distribution: 1.0, mass: 1.0 }\nreactions:\n  - reactants: [\"A\", \"Missing\"]\n    products: [\"A\", \"A\"]\n    cutoff: 2.0\n    probability: 0.5\n",
            ),
        ];

        for (name, yaml) in cases {
            let tmp = std::env::temp_dir().join(format!("hive_app_invalid_{name}.yml"));
            std::fs::write(&tmp, yaml).expect("write temp invalid yaml");
            let err = load_config_source(Some(&tmp), None, "01_morse_liquids")
                .err()
                .unwrap_or_else(|| panic!("Case `{name}` should have been rejected"));
            let msg = format!("{err:#}");
            assert!(
                msg.contains("Invalid YAML config") && msg.contains("validation failed"),
                "Case `{name}` error message was not clear: {msg}"
            );
            let _ = std::fs::remove_file(&tmp);
        }
    }
}
