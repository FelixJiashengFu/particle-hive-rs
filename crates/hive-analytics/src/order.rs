use std::collections::HashSet;

use hive_core::ParticleSnapshot;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::spatial::{effective_box_volume, is_finite_pos, SpatialGrid};

/// Default minimum neighbor count required for a particle to contribute to order metrics.
pub const DEFAULT_MIN_NEIGHBORS: usize = 3;

/// Options controlling order-parameter calculation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OrderOptions {
    /// Explicit neighbor cutoff radius; when `None`, estimated automatically from `1.30 * median_d_min`.
    pub cutoff: Option<f32>,
    /// Optional list of species indices to include; `None` includes all particles.
    pub species_filter: Option<Vec<u32>>,
    /// Minimum number of neighbors required for a particle to contribute to local and global order.
    pub min_neighbors: usize,
}

impl Default for OrderOptions {
    fn default() -> Self {
        Self {
            cutoff: None,
            species_filter: None,
            min_neighbors: DEFAULT_MIN_NEIGHBORS,
        }
    }
}

/// Which order metric to remap by `orig_id` for GPU coloring/upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderKind {
    Psi4,
    Psi6,
    Q4,
    Q6,
    /// Automatically selects `Psi6` in 2D and `Q6` in 3D.
    Primary,
}

/// 2D bond-orientational (`psi_4`, `psi_6`) and 3D Steinhardt (`q_4`, `q_6`) order parameters.
///
/// All `per_particle_*` vectors are indexed in **snapshot order** (`0..snapshot.len()`), matching
/// `snapshot.positions`, `snapshot.types`, and `snapshot.orig_ids`. Use [`OrderMetrics::by_orig_id`]
/// or [`OrderMetrics::primary_by_orig_id`] to remap into persistent `orig_id` order for GPU upload.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OrderMetrics {
    pub psi4_global: f32,
    pub psi6_global: f32,
    pub q4_global: f32,
    pub q6_global: f32,
    /// Mean of per-particle `|psi_4|` over all active particles (2D).
    #[serde(default)]
    pub psi4_local_mean: f32,
    /// Mean of per-particle `|psi_6|` over all active particles (2D).
    #[serde(default)]
    pub psi6_local_mean: f32,
    /// Mean of per-particle Steinhardt `q_4` over all active particles (3D).
    #[serde(default)]
    pub q4_local_mean: f32,
    /// Mean of per-particle Steinhardt `q_6` over all active particles (3D).
    #[serde(default)]
    pub q6_local_mean: f32,
    /// Neighbor cutoff radius actually used for this computation.
    #[serde(default)]
    pub cutoff_used: f32,
    /// Fraction of active particles meeting `min_neighbors`.
    #[serde(default)]
    pub qualified_fraction: f32,
    /// Mean neighbor count within `cutoff_used` across all active particles.
    #[serde(default)]
    pub mean_neighbors: f32,
    /// Per-particle `|psi_4|` in snapshot index order.
    pub per_particle_psi4: Vec<f32>,
    /// Per-particle `|psi_6|` in snapshot index order.
    pub per_particle_psi6: Vec<f32>,
    /// Per-particle Steinhardt `q_4` in snapshot index order.
    pub per_particle_q4: Vec<f32>,
    /// Per-particle Steinhardt `q_6` in snapshot index order.
    pub per_particle_q6: Vec<f32>,
}

impl OrderMetrics {
    /// Remaps any snapshot-ordered `values` slice into persistent `orig_id`-indexed order.
    pub fn values_by_orig_id(snapshot: &ParticleSnapshot, values: &[f32]) -> Vec<f32> {
        let max_id = snapshot
            .orig_ids
            .iter()
            .copied()
            .max()
            .map_or(0, |m| m as usize + 1);
        let len = max_id.max(snapshot.len());
        let mut out = vec![0.0f32; len];
        for (idx, &val) in values.iter().enumerate() {
            let oid = snapshot.orig_ids.get(idx).copied().unwrap_or(idx as u32) as usize;
            if oid < out.len() {
                out[oid] = val;
            }
        }
        out
    }

    pub fn psi4_by_orig_id(&self, snapshot: &ParticleSnapshot) -> Vec<f32> {
        Self::values_by_orig_id(snapshot, &self.per_particle_psi4)
    }

    pub fn psi6_by_orig_id(&self, snapshot: &ParticleSnapshot) -> Vec<f32> {
        Self::values_by_orig_id(snapshot, &self.per_particle_psi6)
    }

    pub fn q4_by_orig_id(&self, snapshot: &ParticleSnapshot) -> Vec<f32> {
        Self::values_by_orig_id(snapshot, &self.per_particle_q4)
    }

    pub fn q6_by_orig_id(&self, snapshot: &ParticleSnapshot) -> Vec<f32> {
        Self::values_by_orig_id(snapshot, &self.per_particle_q6)
    }

    /// Returns `psi6` in 2D or `q6` in 3D, indexed by persistent `orig_id`.
    pub fn primary_by_orig_id(&self, snapshot: &ParticleSnapshot) -> Vec<f32> {
        if snapshot.is_3d {
            self.q6_by_orig_id(snapshot)
        } else {
            self.psi6_by_orig_id(snapshot)
        }
    }

    pub fn by_orig_id(&self, snapshot: &ParticleSnapshot, kind: OrderKind) -> Vec<f32> {
        match kind {
            OrderKind::Psi4 => self.psi4_by_orig_id(snapshot),
            OrderKind::Psi6 => self.psi6_by_orig_id(snapshot),
            OrderKind::Q4 => self.q4_by_orig_id(snapshot),
            OrderKind::Q6 => self.q6_by_orig_id(snapshot),
            OrderKind::Primary => self.primary_by_orig_id(snapshot),
        }
    }
}

/// Computes 2D (`psi_4`, `psi_6`) or 3D Steinhardt (`q_4`, `q_6`) order metrics (MIC-aware).
pub fn compute_order_metrics(snapshot: &ParticleSnapshot, cutoff: Option<f32>) -> OrderMetrics {
    compute_order_metrics_with_options(
        snapshot,
        &OrderOptions {
            cutoff,
            ..Default::default()
        },
    )
}

/// Computes order metrics with optional species filtering and explicit or automatic cutoff.
pub fn compute_order_metrics_with_options(
    snapshot: &ParticleSnapshot,
    options: &OrderOptions,
) -> OrderMetrics {
    let n = snapshot.len();
    let mut per_psi4 = vec![0.0f32; n];
    let mut per_psi6 = vec![0.0f32; n];
    let mut per_q4 = vec![0.0f32; n];
    let mut per_q6 = vec![0.0f32; n];

    let empty_metrics = |per_psi4, per_psi6, per_q4, per_q6| OrderMetrics {
        per_particle_psi4: per_psi4,
        per_particle_psi6: per_psi6,
        per_particle_q4: per_q4,
        per_particle_q6: per_q6,
        ..Default::default()
    };

    if n < 2 {
        return empty_metrics(per_psi4, per_psi6, per_q4, per_q6);
    }

    let filter_set: Option<HashSet<u32>> = options
        .species_filter
        .as_ref()
        .map(|v| v.iter().copied().collect());
    let active_indices: Vec<usize> = (0..n)
        .filter(|&i| {
            is_finite_pos(snapshot.positions[i], snapshot.is_3d)
                && filter_set
                    .as_ref()
                    .is_none_or(|set| snapshot.types.get(i).is_some_and(|t| set.contains(t)))
        })
        .collect();

    if active_indices.len() < 2 {
        return empty_metrics(per_psi4, per_psi6, per_q4, per_q6);
    }

    let cutoff = match options.cutoff {
        Some(c) if c > 0.0 && c.is_finite() => c,
        _ => estimate_first_shell_cutoff(snapshot, &active_indices),
    };

    if cutoff <= 0.0 || !cutoff.is_finite() {
        return empty_metrics(per_psi4, per_psi6, per_q4, per_q6);
    }

    let min_neighbors = options.min_neighbors.max(1);
    let grid = SpatialGrid::build(snapshot, Some(&active_indices), cutoff);
    let cutoff_sq = (cutoff as f64) * (cutoff as f64);
    let denom = active_indices.len() as f64;

    if snapshot.is_3d {
        let local_vals: Vec<(usize, LocalSteinhardt)> = active_indices
            .par_iter()
            .map(|&i| {
                let local = local_steinhardt_q4_q6(snapshot, &grid, i, cutoff_sq, min_neighbors);
                (i, local)
            })
            .collect();

        let mut global_c4 = [0.0f64; 5];
        let mut global_s4 = [0.0f64; 5];
        let mut global_c6 = [0.0f64; 7];
        let mut global_s6 = [0.0f64; 7];
        let mut sum_q4_local = 0.0f64;
        let mut sum_q6_local = 0.0f64;
        let mut qualified_count = 0usize;
        let mut total_neighbors = 0usize;

        for (i, local) in local_vals {
            per_q4[i] = local.q4;
            per_q6[i] = local.q6;
            sum_q4_local += local.q4 as f64;
            sum_q6_local += local.q6 as f64;
            total_neighbors += local.nb;
            if local.qualified {
                qualified_count += 1;
                for m in 0..5 {
                    global_c4[m] += local.c4[m];
                    global_s4[m] += local.s4[m];
                }
                for m in 0..7 {
                    global_c6[m] += local.c6[m];
                    global_s6[m] += local.s6[m];
                }
            }
        }

        let inv_denom2 = 1.0 / (denom * denom);
        let q4_global = steinhardt_norm(4, &global_c4, &global_s4, inv_denom2) as f32;
        let q6_global = steinhardt_norm(6, &global_c6, &global_s6, inv_denom2) as f32;

        OrderMetrics {
            psi4_global: 0.0,
            psi6_global: 0.0,
            q4_global,
            q6_global,
            psi4_local_mean: 0.0,
            psi6_local_mean: 0.0,
            q4_local_mean: (sum_q4_local / denom) as f32,
            q6_local_mean: (sum_q6_local / denom) as f32,
            cutoff_used: cutoff,
            qualified_fraction: (qualified_count as f64 / denom) as f32,
            mean_neighbors: (total_neighbors as f64 / denom) as f32,
            per_particle_psi4: per_psi4,
            per_particle_psi6: per_psi6,
            per_particle_q4: per_q4,
            per_particle_q6: per_q6,
        }
    } else {
        let local_vals: Vec<(usize, LocalPsi)> = active_indices
            .par_iter()
            .map(|&i| {
                let local = local_psi4_psi6(snapshot, &grid, i, cutoff_sq, min_neighbors);
                (i, local)
            })
            .collect();

        let mut sum_re4 = 0.0f64;
        let mut sum_im4 = 0.0f64;
        let mut sum_re6 = 0.0f64;
        let mut sum_im6 = 0.0f64;
        let mut sum_p4_local = 0.0f64;
        let mut sum_p6_local = 0.0f64;
        let mut qualified_count = 0usize;
        let mut total_neighbors = 0usize;

        for (i, local) in local_vals {
            per_psi4[i] = local.psi4_mag;
            per_psi6[i] = local.psi6_mag;
            sum_p4_local += local.psi4_mag as f64;
            sum_p6_local += local.psi6_mag as f64;
            total_neighbors += local.nb;
            if local.qualified {
                qualified_count += 1;
                sum_re4 += local.re4;
                sum_im4 += local.im4;
                sum_re6 += local.re6;
                sum_im6 += local.im6;
            }
        }

        OrderMetrics {
            psi4_global: (sum_re4.hypot(sum_im4) / denom) as f32,
            psi6_global: (sum_re6.hypot(sum_im6) / denom) as f32,
            q4_global: 0.0,
            q6_global: 0.0,
            psi4_local_mean: (sum_p4_local / denom) as f32,
            psi6_local_mean: (sum_p6_local / denom) as f32,
            q4_local_mean: 0.0,
            q6_local_mean: 0.0,
            cutoff_used: cutoff,
            qualified_fraction: (qualified_count as f64 / denom) as f32,
            mean_neighbors: (total_neighbors as f64 / denom) as f32,
            per_particle_psi4: per_psi4,
            per_particle_psi6: per_psi6,
            per_particle_q4: per_q4,
            per_particle_q6: per_q6,
        }
    }
}

fn estimate_first_shell_cutoff(snapshot: &ParticleSnapshot, active: &[usize]) -> f32 {
    let m = active.len();
    if m < 2 {
        return 0.0;
    }

    let mut d_mins: Vec<f32> = if m <= 256 {
        active
            .iter()
            .filter_map(|&i| {
                let pos_i = snapshot.positions[i];
                let mut best = f64::INFINITY;
                for &j in active {
                    if j == i {
                        continue;
                    }
                    let d = snapshot.min_image_delta(snapshot.positions[j], pos_i);
                    let d2 = (d[0] as f64) * (d[0] as f64)
                        + (d[1] as f64) * (d[1] as f64)
                        + if snapshot.is_3d {
                            (d[2] as f64) * (d[2] as f64)
                        } else {
                            0.0
                        };
                    if d2 > 1e-12 && d2 < best {
                        best = d2;
                    }
                }
                best.is_finite().then(|| best.sqrt() as f32)
            })
            .collect()
    } else {
        let vol = effective_box_volume(snapshot, 1000.0);
        let dim = if snapshot.is_3d { 3.0 } else { 2.0 };
        let mean_spacing = (vol / m as f32).powf(1.0 / dim);
        let r_search = (mean_spacing * 2.5).max(1.0);
        let grid = SpatialGrid::build(snapshot, Some(active), r_search);

        let sample_cap = m.min(1024);
        let sampled: Vec<usize> = (0..sample_cap)
            .map(|k| active[(k * m) / sample_cap])
            .collect();
        sampled
            .par_iter()
            .filter_map(|&i| {
                let pos_i = snapshot.positions[i];
                let mut best = f64::INFINITY;
                grid.for_each_candidate(pos_i, |j| {
                    if j == i {
                        return;
                    }
                    let d = snapshot.min_image_delta(snapshot.positions[j], pos_i);
                    let d2 = (d[0] as f64) * (d[0] as f64)
                        + (d[1] as f64) * (d[1] as f64)
                        + if snapshot.is_3d {
                            (d[2] as f64) * (d[2] as f64)
                        } else {
                            0.0
                        };
                    if d2 > 1e-12 && d2 < best {
                        best = d2;
                    }
                });
                best.is_finite().then(|| best.sqrt() as f32)
            })
            .collect()
    };

    if d_mins.is_empty() {
        return 0.0;
    }
    d_mins.sort_by(|a, b| a.total_cmp(b));
    let median = d_mins[d_mins.len() / 2];
    1.30 * median
}

#[derive(Default)]
struct LocalPsi {
    re4: f64,
    im4: f64,
    re6: f64,
    im6: f64,
    psi4_mag: f32,
    psi6_mag: f32,
    nb: usize,
    qualified: bool,
}

fn local_psi4_psi6(
    snapshot: &ParticleSnapshot,
    grid: &SpatialGrid,
    i: usize,
    cutoff_sq: f64,
    min_neighbors: usize,
) -> LocalPsi {
    let pos_i = snapshot.positions[i];
    let mut re4 = 0.0f64;
    let mut im4 = 0.0f64;
    let mut re6 = 0.0f64;
    let mut im6 = 0.0f64;
    let mut nb = 0usize;

    grid.for_each_candidate(pos_i, |j| {
        if j == i {
            return;
        }
        let d = snapshot.min_image_delta(snapshot.positions[j], pos_i);
        let dx = d[0] as f64;
        let dy = d[1] as f64;
        let d2 = dx * dx + dy * dy;
        if d2 <= 1e-12 || d2 > cutoff_sq || !d2.is_finite() {
            return;
        }
        let inv_r = 1.0 / d2.sqrt();
        // Unit vector u = cos(theta) + i * sin(theta); compute u^4 and u^6 directly without trig.
        let ux = dx * inv_r;
        let uy = dy * inv_r;
        let u2x = ux * ux - uy * uy;
        let u2y = 2.0 * ux * uy;
        let u4x = u2x * u2x - u2y * u2y;
        let u4y = 2.0 * u2x * u2y;
        let u6x = u4x * u2x - u4y * u2y;
        let u6y = u4x * u2y + u4y * u2x;

        re4 += u4x;
        im4 += u4y;
        re6 += u6x;
        im6 += u6y;
        nb += 1;
    });

    if nb < min_neighbors {
        return LocalPsi {
            nb,
            ..Default::default()
        };
    }
    let inv_nb = 1.0 / nb as f64;
    let re4_n = re4 * inv_nb;
    let im4_n = im4 * inv_nb;
    let re6_n = re6 * inv_nb;
    let im6_n = im6 * inv_nb;
    LocalPsi {
        re4: re4_n,
        im4: im4_n,
        re6: re6_n,
        im6: im6_n,
        psi4_mag: re4_n.hypot(im4_n) as f32,
        psi6_mag: re6_n.hypot(im6_n) as f32,
        nb,
        qualified: true,
    }
}

#[derive(Default)]
struct LocalSteinhardt {
    c4: [f64; 5],
    s4: [f64; 5],
    c6: [f64; 7],
    s6: [f64; 7],
    q4: f32,
    q6: f32,
    nb: usize,
    qualified: bool,
}

/// Evaluates local 3D Steinhardt `q_4` and `q_6` via real spherical harmonics without pole singularities.
fn local_steinhardt_q4_q6(
    snapshot: &ParticleSnapshot,
    grid: &SpatialGrid,
    i: usize,
    cutoff_sq: f64,
    min_neighbors: usize,
) -> LocalSteinhardt {
    let pos_i = snapshot.positions[i];
    let mut sum_c4 = [0.0f64; 5];
    let mut sum_s4 = [0.0f64; 5];
    let mut sum_c6 = [0.0f64; 7];
    let mut sum_s6 = [0.0f64; 7];
    let mut nb = 0usize;

    grid.for_each_candidate(pos_i, |j| {
        if j == i {
            return;
        }
        let d = snapshot.min_image_delta(snapshot.positions[j], pos_i);
        let dx = d[0] as f64;
        let dy = d[1] as f64;
        let dz = d[2] as f64;
        let d2 = dx * dx + dy * dy + dz * dz;
        if d2 <= 1e-12 || d2 > cutoff_sq || !d2.is_finite() {
            return;
        }
        let inv_r = 1.0 / d2.sqrt();
        let x = dx * inv_r;
        let y = dy * inv_r;
        let z = (dz * inv_r).clamp(-1.0, 1.0);

        // Powers (x + i*y)^m for m = 0..=6
        let mut re_m = [0.0f64; 7];
        let mut im_m = [0.0f64; 7];
        re_m[0] = 1.0;
        for m in 1..=6 {
            re_m[m] = re_m[m - 1] * x - im_m[m - 1] * y;
            im_m[m] = re_m[m - 1] * y + im_m[m - 1] * x;
        }

        // Unnormalized Legendre polynomial derivatives P_l^m(z) / (1 - z^2)^(m/2)
        // for m = 0..=6 and l = m..=6.
        let mut p_mm = 1.0f64;
        for m in 0..=6 {
            if m > 0 {
                p_mm *= (2 * m - 1) as f64;
            }
            let p_m = p_mm;
            let p_m1 = if m < 6 {
                (2 * m + 1) as f64 * z * p_m
            } else {
                0.0
            };

            let mut p_prev2 = p_m;
            let mut p_prev1 = p_m1;

            if m == 4 {
                sum_c4[4] += p_m * re_m[4];
                sum_s4[4] += p_m * im_m[4];
            } else if m == 3 {
                sum_c4[3] += p_m1 * re_m[3];
                sum_s4[3] += p_m1 * im_m[3];
            }

            if m == 6 {
                sum_c6[6] += p_m * re_m[6];
                sum_s6[6] += p_m * im_m[6];
            } else if m == 5 {
                sum_c6[5] += p_m1 * re_m[5];
                sum_s6[5] += p_m1 * im_m[5];
            }

            for l in (m + 2)..=6 {
                let p_l = ((2 * l - 1) as f64 * z * p_prev1 - (l + m - 1) as f64 * p_prev2)
                    / (l - m) as f64;
                if l == 4 {
                    sum_c4[m] += p_l * re_m[m];
                    sum_s4[m] += p_l * im_m[m];
                } else if l == 6 {
                    sum_c6[m] += p_l * re_m[m];
                    sum_s6[m] += p_l * im_m[m];
                }
                p_prev2 = p_prev1;
                p_prev1 = p_l;
            }
        }

        nb += 1;
    });

    if nb < min_neighbors {
        return LocalSteinhardt {
            nb,
            ..Default::default()
        };
    }
    let inv_nb = 1.0 / nb as f64;
    for m in 0..5 {
        sum_c4[m] *= inv_nb;
        sum_s4[m] *= inv_nb;
    }
    for m in 0..7 {
        sum_c6[m] *= inv_nb;
        sum_s6[m] *= inv_nb;
    }
    let q4 = steinhardt_norm(4, &sum_c4, &sum_s4, 1.0) as f32;
    let q6 = steinhardt_norm(6, &sum_c6, &sum_s6, 1.0) as f32;
    LocalSteinhardt {
        c4: sum_c4,
        s4: sum_s4,
        c6: sum_c6,
        s6: sum_s6,
        q4,
        q6,
        nb,
        qualified: true,
    }
}

#[inline]
fn steinhardt_norm(l: usize, sum_c: &[f64], sum_s: &[f64], inv_nb2: f64) -> f64 {
    let mut acc = sum_c[0] * sum_c[0];
    for m in 1..=l {
        let ratio = ((l - m + 1)..=(l + m)).map(|k| k as f64).product::<f64>();
        let weight = 2.0 / ratio;
        acc += weight * (sum_c[m] * sum_c[m] + sum_s[m] * sum_s[m]);
    }
    (acc * inv_nb2).max(0.0).sqrt()
}
