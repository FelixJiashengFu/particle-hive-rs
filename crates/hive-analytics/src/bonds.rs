use hive_core::{BondStyle, BoundaryMode, ParticleSnapshot, ResolvedBondRule, SimulationConfig};
use serde::{Deserialize, Serialize};

use crate::spatial::{is_finite_pos, SpatialGrid};

/// Renderable bond segment between two particles `a` and `b` (snapshot indices).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BondSegment {
    pub a: usize,
    pub b: usize,
    pub pos_a: [f32; 3],
    pub pos_b: [f32; 3],
    pub kind: BondStyle,
    pub length: f32,
    pub color: [f32; 4],
    pub radius: f32,
}

/// Detects active bonds matching `config.resolve_bond_rules()`, MIC-aware, omitting segments
/// that wrap across periodic box boundaries so rendered visuals stay clean.
pub fn detect_bonds(snapshot: &ParticleSnapshot, config: &SimulationConfig) -> Vec<BondSegment> {
    let n = snapshot.len();
    if n < 2 {
        return Vec::new();
    }

    let mut rules = config.resolve_bond_rules();
    if rules.is_empty() {
        return Vec::new();
    }
    // Sort ascending by cutoff so the tightest matching bond rule wins when multiple rules share a pair.
    rules.sort_by(|a, b| a.cutoff.total_cmp(&b.cutoff));

    let num_species = snapshot
        .species_names
        .len()
        .max(config.species_count())
        .max(1);
    let mut pair_rules: Vec<Vec<&ResolvedBondRule>> = vec![Vec::new(); num_species * num_species];
    let mut max_cutoff = 0.0f32;
    for rule in &rules {
        if rule.cutoff <= 0.0 || rule.species_a >= num_species || rule.species_b >= num_species {
            continue;
        }
        max_cutoff = max_cutoff.max(rule.cutoff);
        pair_rules[rule.species_a * num_species + rule.species_b].push(rule);
        if rule.species_a != rule.species_b {
            pair_rules[rule.species_b * num_species + rule.species_a].push(rule);
        }
    }

    if max_cutoff <= 0.0 {
        return Vec::new();
    }

    let grid = SpatialGrid::build(snapshot, None, max_cutoff);
    let mut bonds = Vec::new();

    for i in 0..n {
        let pos_a = snapshot.positions[i];
        if !is_finite_pos(pos_a, snapshot.is_3d) {
            continue;
        }
        let type_a = snapshot.types.get(i).copied().unwrap_or(0) as usize;
        if type_a >= num_species {
            continue;
        }

        grid.for_each_candidate(pos_a, |j| {
            if j <= i {
                return;
            }
            let pos_b = snapshot.positions[j];
            if !is_finite_pos(pos_b, snapshot.is_3d) {
                return;
            }
            let type_b = snapshot.types.get(j).copied().unwrap_or(0) as usize;
            if type_b >= num_species {
                return;
            }

            let candidates = &pair_rules[type_a * num_species + type_b];
            if candidates.is_empty() {
                return;
            }

            let mic = snapshot.min_image_delta(pos_b, pos_a);
            let dist_sq = mic[0] * mic[0]
                + mic[1] * mic[1]
                + if snapshot.is_3d { mic[2] * mic[2] } else { 0.0 };
            if dist_sq <= 1e-12 || !dist_sq.is_finite() {
                return;
            }
            let dist = dist_sq.sqrt();

            let Some(rule) = candidates.iter().find(|r| dist <= r.cutoff) else {
                return;
            };

            // Skip drawing bonds that wrap across periodic box edges.
            if snapshot.boundary == BoundaryMode::Periodic {
                let raw_dx = pos_b[0] - pos_a[0];
                let raw_dy = pos_b[1] - pos_a[1];
                let raw_dz = if snapshot.is_3d {
                    pos_b[2] - pos_a[2]
                } else {
                    0.0
                };
                if (raw_dx - mic[0]).abs() > 1e-3
                    || (raw_dy - mic[1]).abs() > 1e-3
                    || (raw_dz - mic[2]).abs() > 1e-3
                {
                    return;
                }
            }

            let pa = if snapshot.is_3d {
                pos_a
            } else {
                [pos_a[0], pos_a[1], 0.0]
            };
            let pb = if snapshot.is_3d {
                pos_b
            } else {
                [pos_b[0], pos_b[1], 0.0]
            };

            bonds.push(BondSegment {
                a: i,
                b: j,
                pos_a: pa,
                pos_b: pb,
                kind: rule.style,
                length: dist,
                color: rule.color,
                radius: rule.radius,
            });
        });
    }

    bonds
}
