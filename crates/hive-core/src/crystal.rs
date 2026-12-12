//! Deterministic edits of a periodic initial cell. The live simulation is never mutated.
use anyhow::{ensure, Context, Result};
use rand::{seq::SliceRandom, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use crate::{
    ensure_valid_config, serialize_yaml_config, try_init_particles, BoundaryMode, CellSite,
    InitialCell, SimulationConfig, MAX_YAML_BYTES,
};

/// Defect positions and alloy occupancy use this seed independently of the MD velocity seed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrystalEdit {
    pub tiles: [u32; 3],
    pub strain_percent: [f32; 3],
    pub edits: u32,
    pub from: Option<String>,
    /// None removes the selected sites. Substitutions require an existing species.
    pub to: Option<String>,
    pub seed: u64,
}

impl Default for CrystalEdit {
    fn default() -> Self {
        Self {
            tiles: [1; 3],
            strain_percent: [0.; 3],
            edits: 0,
            from: None,
            to: None,
            seed: 42,
        }
    }
}

impl CrystalEdit {
    pub fn apply(&self, source: &SimulationConfig) -> Result<SimulationConfig> {
        ensure_valid_config(source)?;
        let mut cfg = source.clone();
        let sim = &mut cfg.simulation;
        ensure!(
            sim.boundary == BoundaryMode::Periodic,
            "Crystal editing requires periodic boundaries"
        );
        let cell = sim
            .initial_cell
            .as_mut()
            .context("Crystal editing requires simulation.initialCell")?;
        ensure!(
            sim.three_dimensions || (self.tiles[2] == 1 && self.strain_percent[2] == 0.),
            "A 2D sheet has no z strain or z repeat"
        );
        let size = &mut sim.size;
        for (i, length) in [&mut size.width, &mut size.height, &mut size.depth]
            .into_iter()
            .enumerate()
        {
            let (tiles, strain) = (self.tiles[i], self.strain_percent[i]);
            ensure!(
                (1..=12).contains(&tiles) && (-15.0..=15.0).contains(&strain),
                "Each tile multiplier must be 1–12 and strain within ±15%"
            );
            cell.repeat[i] = cell.repeat[i]
                .checked_mul(tiles)
                .context("Too many cells")?;
            sim.count = sim.count.checked_mul(tiles).context("Too many particles")?;
            *length *= tiles as f32 * (1.0 + strain / 100.);
        }
        ensure_valid_config(&cfg)?;
        if self.edits == 0 {
            ensure!(
                self.from.is_none() && self.to.is_none(),
                "Supply a positive number of edited sites"
            );
            return Ok(cfg);
        }
        ensure!(
            cfg.simulation.count <= 4096,
            "Explicit defects support up to 4096 sites before editing"
        );
        let from = self.from.as_deref().context("Select the species to edit")?;
        let from_id = cfg.species_index(from).context("Unknown species to edit")? as u32;
        if let Some(to) = &self.to {
            ensure!(
                to != from && cfg.species_index(to).is_some(),
                "Select a different existing species for substitution"
            );
        }
        let initial = try_init_particles(&cfg, self.seed)?;
        let mut eligible: Vec<_> = initial
            .particles
            .iter()
            .enumerate()
            .filter_map(|(i, p)| (p.type_id() == from_id).then_some(i))
            .collect();
        let n = self.edits as usize;
        ensure!(
            n <= eligible.len() && n < initial.particles.len(),
            "Edit count exceeds the selected population or removes every particle"
        );
        eligible.shuffle(&mut ChaCha8Rng::seed_from_u64(self.seed ^ 0x4345_4c4c));
        let mut selected = vec![false; initial.particles.len()];
        for &i in &eligible[..n] {
            selected[i] = true;
        }
        let old = cfg.simulation.initial_cell.as_ref().unwrap();
        let sites: Vec<_> = initial
            .particles
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let species = if selected[i] {
                    self.to.clone()?
                } else {
                    cfg.particles[p.type_id() as usize].name.clone()
                };
                Some(CellSite {
                    at: old.position(i, [1.; 3]),
                    species: Some(species),
                })
            })
            .collect();
        cfg.simulation.count = sites.len() as u32;
        cfg.simulation.initial_cell = Some(InitialCell {
            repeat: [1; 3],
            sites,
        });
        ensure_valid_config(&cfg)?;
        ensure!(
            serialize_yaml_config(&cfg)?.len() <= MAX_YAML_BYTES,
            "Edited cell exceeds the YAML size limit"
        );
        Ok(cfg)
    }
}
