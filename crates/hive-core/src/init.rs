use std::collections::HashMap;

use rand::Rng;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use rand_distr::StandardNormal;

use crate::gpu_types::{AuxParticleGpu, ParticleGpu};
use crate::yaml_compat::ValidatedConfig;

/// A placed particle's position and radius.
type PlacedSite = ([f32; 3], f32);

pub struct InitializedParticles {
    pub particles: Vec<ParticleGpu>,
    pub aux: Vec<AuxParticleGpu>,
}

/// Samples a coordinate along an axis inside `[margin, extent - margin]` without panicking
/// on extreme finite extents or degenerate intervals.
fn sample_axis(rng: &mut ChaCha8Rng, margin: f32, extent: f32) -> f32 {
    let lo = if margin.is_finite() {
        margin.max(0.0)
    } else {
        0.0
    };
    let hi = if extent.is_finite() {
        (extent - lo).max(lo)
    } else {
        lo
    };
    if hi > lo && (hi - lo).is_finite() {
        rng.gen_range(lo..hi)
    } else if extent.is_finite() && extent > 0.0 {
        extent * 0.5
    } else {
        0.0
    }
}

/// Initializes particles deterministically from `config` and `seed`.
pub fn init_particles(config: &ValidatedConfig, seed: u64) -> InitializedParticles {
    let count = config.simulation.count as usize;
    if count == 0 || config.particles.is_empty() {
        return InitializedParticles {
            particles: Vec::new(),
            aux: Vec::new(),
        };
    }

    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let is_3d = config.simulation.three_dimensions;
    let box_arr = config.simulation.size.as_array(is_3d);

    // Compute exact per-species particle counts summing to `count`.
    let total_weight: f64 = config
        .particles
        .iter()
        .map(|s| s.def.distribution.max(0.0) as f64)
        .sum();
    let mut counts = vec![0usize; config.particles.len()];
    if total_weight <= 0.0 {
        counts[0] = count;
    } else {
        let mut assigned = 0usize;
        let mut remainders: Vec<(usize, f64)> = Vec::with_capacity(config.particles.len());
        for (i, s) in config.particles.iter().enumerate() {
            let exact = count as f64 * (s.def.distribution.max(0.0) as f64 / total_weight);
            let base = exact.floor() as usize;
            counts[i] = base;
            assigned += base;
            remainders.push((i, exact - base as f64));
        }
        remainders.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        for (idx, _) in remainders.into_iter().take(count.saturating_sub(assigned)) {
            counts[idx] += 1;
        }
    }

    // Build species ID sequence and shuffle so species are spatially well-mixed.
    let mut type_ids = Vec::with_capacity(count);
    for (sp_idx, &c) in counts.iter().enumerate() {
        type_ids.resize(type_ids.len() + c, sp_idx as u32);
    }
    for i in (1..type_ids.len()).rev() {
        let j = rng.gen_range(0..=i);
        type_ids.swap(i, j);
    }

    // Margin inside walls for non-periodic boxes
    let max_radius = config
        .particles
        .iter()
        .map(|s| s.def.radius.max(0.0))
        .fold(0.5f32, f32::max);
    let cell_spacing = (max_radius * 2.0).max(0.5);
    // Placed positions with their radii, bucketed by cell, for the anti-overlap check.
    let mut occupied: HashMap<(i32, i32, i32), Vec<PlacedSite>> = HashMap::new();

    let mut particles = Vec::with_capacity(count);
    let mut aux = Vec::with_capacity(count);

    for (orig_id, &type_id) in type_ids.iter().enumerate() {
        let def = &config.particles[type_id as usize].def;
        let radius = def.radius.max(0.0);
        let mass = def.mass.max(1e-4);
        let inv_mass = 1.0 / mass;

        let margin_x = (radius + 0.5).min(box_arr[0] * 0.25);
        let margin_y = (radius + 0.5).min(box_arr[1] * 0.25);
        let margin_z = if is_3d {
            (radius + 0.5).min(box_arr[2] * 0.25)
        } else {
            0.0
        };

        let mut chosen = [
            sample_axis(&mut rng, margin_x, box_arr[0]),
            sample_axis(&mut rng, margin_y, box_arr[1]),
            if is_3d {
                sample_axis(&mut rng, margin_z, box_arr[2])
            } else {
                0.0
            },
        ];

        // Light-weight anti-overlap rejection for modest counts so LJ/WCA never spawn on top of each other.
        if count <= 25_000 {
            let max_tries = if count <= 4000 { 12 } else { 4 };
            for attempt in 0..max_tries {
                let candidate = if attempt == 0 {
                    chosen
                } else {
                    [
                        sample_axis(&mut rng, margin_x, box_arr[0]),
                        sample_axis(&mut rng, margin_y, box_arr[1]),
                        if is_3d {
                            sample_axis(&mut rng, margin_z, box_arr[2])
                        } else {
                            0.0
                        },
                    ]
                };
                let cx = (candidate[0] / cell_spacing).floor() as i32;
                let cy = (candidate[1] / cell_spacing).floor() as i32;
                let cz = if is_3d {
                    (candidate[2] / cell_spacing).floor() as i32
                } else {
                    0
                };
                let mut ok = true;
                let dz_range = if is_3d { -1..=1 } else { 0..=0 };
                'check: for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in dz_range.clone() {
                            let key = (
                                cx.saturating_add(dx),
                                cy.saturating_add(dy),
                                cz.saturating_add(dz),
                            );
                            if let Some(pts) = occupied.get(&key) {
                                for (p, other_radius) in pts {
                                    // The larger of the two radii sets the separation: a small
                                    // particle must not land inside a large one placed before it.
                                    let min_sep = (radius.max(*other_radius) * 1.1).max(0.35);
                                    let ddx = candidate[0] - p[0];
                                    let ddy = candidate[1] - p[1];
                                    let ddz = candidate[2] - p[2];
                                    if ddx * ddx + ddy * ddy + ddz * ddz < min_sep * min_sep {
                                        ok = false;
                                        break 'check;
                                    }
                                }
                            }
                        }
                    }
                }
                if ok || attempt + 1 == max_tries {
                    chosen = candidate;
                    break;
                }
            }
            let cx = (chosen[0] / cell_spacing).floor() as i32;
            let cy = (chosen[1] / cell_spacing).floor() as i32;
            let cz = if is_3d {
                (chosen[2] / cell_spacing).floor() as i32
            } else {
                0
            };
            occupied
                .entry((cx, cy, cz))
                .or_default()
                .push((chosen, radius));
        }

        particles.push(ParticleGpu {
            pos_radius: [chosen[0], chosen[1], chosen[2], radius],
            vel_inv_mass: [0.0, 0.0, 0.0, inv_mass],
            force_pot: [0.0, 0.0, 0.0, 0.0],
            meta: [type_id, orig_id as u32, u32::MAX, 0],
        });
        aux.push(AuxParticleGpu {
            unwrapped_local: [chosen[0], chosen[1], chosen[2], 0.0],
        });
    }

    // Optional Maxwell-Boltzmann initial velocity distribution
    if let Some(temp) = config.simulation.init_temperature.filter(|&t| t > 0.0) {
        let mut com_momentum = [0.0f64; 3];
        let mut total_mass = 0.0f64;
        for p in &mut particles {
            let mass = 1.0 / p.vel_inv_mass[3].max(1e-6);
            let sigma_v = (temp / mass).sqrt();
            let vx: f32 = rng.sample::<f32, _>(StandardNormal) * sigma_v;
            let vy: f32 = rng.sample::<f32, _>(StandardNormal) * sigma_v;
            let vz: f32 = if is_3d {
                rng.sample::<f32, _>(StandardNormal) * sigma_v
            } else {
                0.0
            };
            p.vel_inv_mass[0] = vx;
            p.vel_inv_mass[1] = vy;
            p.vel_inv_mass[2] = vz;
            com_momentum[0] += (vx * mass) as f64;
            com_momentum[1] += (vy * mass) as f64;
            com_momentum[2] += (vz * mass) as f64;
            total_mass += mass as f64;
        }
        if count > 1 && total_mass > 0.0 {
            let v_cm = [
                (com_momentum[0] / total_mass) as f32,
                (com_momentum[1] / total_mass) as f32,
                (com_momentum[2] / total_mass) as f32,
            ];
            for p in &mut particles {
                p.vel_inv_mass[0] -= v_cm[0];
                p.vel_inv_mass[1] -= v_cm[1];
                if is_3d {
                    p.vel_inv_mass[2] -= v_cm[2];
                }
            }
        }
    }

    InitializedParticles { particles, aux }
}
