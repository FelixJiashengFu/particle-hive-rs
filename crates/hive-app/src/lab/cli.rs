use crate::config_io::{load_config_source, LoadedConfig};
use anyhow::{ensure, Context, Result};
use hive_core::{crystal::CrystalEdit, serialize_yaml_config};
use std::io::Write;
use std::path::PathBuf;

#[derive(Debug, Clone, clap::Args)]
pub struct Source {
    /// Read a YAML configuration instead of a preset.
    #[arg(value_name = "CONFIG_YML", conflicts_with = "preset")]
    file: Option<PathBuf>,
    /// Built-in model, default 21 (graphene).
    #[arg(long)]
    preset: Option<String>,
}

impl Source {
    fn load(&self) -> Result<LoadedConfig> {
        load_config_source(self.file.as_deref(), self.preset.as_deref(), "21")
    }
}

#[derive(Debug, Clone, clap::Args)]
pub struct Crystal {
    #[command(flatten)]
    source: Source,
    /// Supercell multipliers along x,y,z, e.g. 2,2,1.
    #[arg(long, value_delimiter = ',', default_value = "1,1,1")]
    tiles: Vec<u32>,
    /// Engineering strain (%) along x,y,z, e.g. --strain=3,-1,0.
    #[arg(
        long,
        value_delimiter = ',',
        default_value = "0,0,0",
        allow_negative_numbers = true
    )]
    strain: Vec<f32>,
    /// Number of sites to remove or replace.
    #[arg(long, default_value_t = 0)]
    edits: u32,
    /// Select sites of this species.
    #[arg(long)]
    from: Option<String>,
    /// Substitute this existing species. Omit to create vacancies.
    #[arg(long)]
    to: Option<String>,
    /// Placement seed. Does not set the velocity seed of a subsequent run.
    #[arg(long, default_value_t = 42)]
    seed: u64,
    /// New editable YAML file. Refuses to replace an existing file.
    #[arg(long)]
    out: PathBuf,
}

pub fn crystal(args: Crystal) -> Result<()> {
    let input = args.source.load()?;
    ensure!(
        args.tiles.len() == 3 && args.strain.len() == 3,
        "Expected three comma-separated values along x,y,z"
    );
    let edit = CrystalEdit {
        tiles: args.tiles.try_into().unwrap(),
        strain_percent: args.strain.try_into().unwrap(),
        edits: args.edits,
        from: args.from,
        to: args.to,
        seed: args.seed,
    };
    let cfg = edit.apply(&input.config)?;
    let text = serialize_yaml_config(&cfg)?;
    let parent = args
        .out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(text.as_bytes())?;
    file.persist_noclobber(&args.out)
        .with_context(|| format!("Cannot create {}", args.out.display()))?;
    println!(
        "Saved {} sites to {}",
        cfg.simulation.count,
        args.out.display()
    );
    Ok(())
}
