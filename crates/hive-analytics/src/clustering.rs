use std::collections::{BTreeMap, HashSet, VecDeque};

use hive_core::ParticleSnapshot;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::spatial::{bounded_orig_id_len, is_finite_pos, SpatialGrid};

/// Parameters controlling universal spatial-grid DBSCAN clustering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClusterOptions {
    /// Optional species ID filter; `None` clusters all species together without error.
    pub species_filter: Option<Vec<u32>>,
    pub radius: f32,
    pub min_points: usize,
}

impl Default for ClusterOptions {
    fn default() -> Self {
        Self {
            species_filter: None,
            radius: 3.0,
            min_points: 3,
        }
    }
}

/// Summary and per-particle assignments produced by DBSCAN clustering.
///
/// Cluster IDs in `assignments_by_orig_id` are `-1` for noise or unselected species, and `>= 0`
/// for clusters sorted descending by size (`0` = largest cluster).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClusterResult {
    pub assignments_by_orig_id: Vec<i32>,
    pub sizes: Vec<usize>,
    pub num_clusters: usize,
    pub noise_count: usize,
    pub size_histogram: Vec<(usize, usize)>,
    pub mean_size: f32,
    pub largest_cluster: usize,
}

/// Runs MIC-aware, spatial-grid accelerated DBSCAN over `snapshot`.
pub fn dbscan_clusters(snapshot: &ParticleSnapshot, options: &ClusterOptions) -> ClusterResult {
    let n = snapshot.len();
    let out_len = bounded_orig_id_len(snapshot);
    let mut assignments_by_orig_id = vec![-1i32; out_len];

    if n == 0 || options.radius <= 0.0 || !options.radius.is_finite() {
        return ClusterResult {
            assignments_by_orig_id,
            sizes: Vec::new(),
            num_clusters: 0,
            noise_count: 0,
            size_histogram: Vec::new(),
            mean_size: 0.0,
            largest_cluster: 0,
        };
    }

    let filter_set: Option<HashSet<u32>> = options
        .species_filter
        .as_ref()
        .map(|v| v.iter().copied().collect());

    let mut selected: Vec<usize> = (0..n)
        .filter(|&i| {
            is_finite_pos(snapshot.positions[i], snapshot.is_3d)
                && filter_set
                    .as_ref()
                    .is_none_or(|set| snapshot.types.get(i).is_some_and(|t| set.contains(t)))
        })
        .collect();

    // Sort deterministically by orig_id so cluster formation order is invariant to GPU spatial sorting.
    selected.par_sort_by_key(|&i| snapshot.orig_ids.get(i).copied().unwrap_or(i as u32));

    let m = selected.len();
    if m == 0 {
        return ClusterResult {
            assignments_by_orig_id,
            sizes: Vec::new(),
            num_clusters: 0,
            noise_count: 0,
            size_histogram: Vec::new(),
            mean_size: 0.0,
            largest_cluster: 0,
        };
    }

    let mut snap_to_sel = vec![usize::MAX; n];
    for (sel_idx, &snap_idx) in selected.iter().enumerate() {
        snap_to_sel[snap_idx] = sel_idx;
    }

    let min_pts = options.min_points.max(1);
    let radius_sq = (options.radius as f64) * (options.radius as f64);
    let cell_size = if m < 256 {
        options.radius
    } else {
        options.radius / 2.0
    };
    let grid = SpatialGrid::build(snapshot, Some(&selected), cell_size);

    let core_neighbors: Vec<Vec<u32>> = (0..m)
        .into_par_iter()
        .map(|sel_idx| {
            let snap_idx = selected[sel_idx];
            let pos_i = snapshot.positions[snap_idx];
            let mut neighbors = Vec::new();
            grid.for_each_candidate_within(pos_i, options.radius, |j| {
                let sel_j = snap_to_sel[j];
                if sel_j == usize::MAX {
                    return;
                }
                if j == snap_idx {
                    neighbors.push(sel_j as u32);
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
                if d2 <= radius_sq && d2.is_finite() {
                    neighbors.push(sel_j as u32);
                }
            });
            if neighbors.len() < min_pts {
                Vec::new()
            } else {
                neighbors
            }
        })
        .collect();

    const UNVISITED: i32 = -2;
    const NOISE: i32 = -1;
    let mut labels = vec![UNVISITED; m];
    let mut queued = vec![false; m];
    let mut queue = VecDeque::new();
    let mut raw_sizes: Vec<(usize, u32)> = Vec::new(); // (size, min_orig_id)

    for start in 0..m {
        if labels[start] != UNVISITED {
            continue;
        }
        if core_neighbors[start].is_empty() {
            labels[start] = NOISE;
            continue;
        }

        let cid = raw_sizes.len() as i32;
        labels[start] = cid;
        let mut count = 1usize;
        let mut min_oid = snapshot
            .orig_ids
            .get(selected[start])
            .copied()
            .unwrap_or(selected[start] as u32);

        queue.clear();
        for &nb_u32 in &core_neighbors[start] {
            let nb = nb_u32 as usize;
            if nb != start && !queued[nb] && (labels[nb] == UNVISITED || labels[nb] == NOISE) {
                queued[nb] = true;
                queue.push_back(nb);
            }
        }

        while let Some(q) = queue.pop_front() {
            if labels[q] == NOISE {
                labels[q] = cid;
                count += 1;
                let oid = snapshot
                    .orig_ids
                    .get(selected[q])
                    .copied()
                    .unwrap_or(selected[q] as u32);
                min_oid = min_oid.min(oid);
                continue;
            }
            if labels[q] != UNVISITED {
                continue;
            }
            labels[q] = cid;
            count += 1;
            let oid = snapshot
                .orig_ids
                .get(selected[q])
                .copied()
                .unwrap_or(selected[q] as u32);
            min_oid = min_oid.min(oid);

            for &nb_u32 in &core_neighbors[q] {
                let nb = nb_u32 as usize;
                if !queued[nb] && (labels[nb] == UNVISITED || labels[nb] == NOISE) {
                    queued[nb] = true;
                    queue.push_back(nb);
                }
            }
        }

        raw_sizes.push((count, min_oid));
    }

    // Reorder cluster IDs descending by size (tie-break ascending by lowest orig_id).
    let mut order: Vec<usize> = (0..raw_sizes.len()).collect();
    order.sort_by(|&a, &b| {
        raw_sizes[b]
            .0
            .cmp(&raw_sizes[a].0)
            .then_with(|| raw_sizes[a].1.cmp(&raw_sizes[b].1))
    });
    let mut remap = vec![0i32; raw_sizes.len()];
    for (new_id, &old_id) in order.iter().enumerate() {
        remap[old_id] = new_id as i32;
    }

    let sizes: Vec<usize> = order.iter().map(|&old_id| raw_sizes[old_id].0).collect();
    let mut noise_count = 0usize;
    for (sel_idx, &snap_idx) in selected.iter().enumerate() {
        let oid = snapshot
            .orig_ids
            .get(snap_idx)
            .copied()
            .unwrap_or(snap_idx as u32) as usize;
        let lbl = labels[sel_idx];
        if lbl >= 0 {
            if oid < assignments_by_orig_id.len() {
                assignments_by_orig_id[oid] = remap[lbl as usize];
            }
        } else {
            noise_count += 1;
        }
    }

    let num_clusters = sizes.len();
    let largest_cluster = sizes.first().copied().unwrap_or(0);
    let mean_size = if num_clusters > 0 {
        sizes.iter().sum::<usize>() as f32 / num_clusters as f32
    } else {
        0.0
    };

    let mut hist_map: BTreeMap<usize, usize> = BTreeMap::new();
    for &sz in &sizes {
        *hist_map.entry(sz).or_insert(0) += 1;
    }
    let size_histogram = hist_map.into_iter().collect();

    ClusterResult {
        assignments_by_orig_id,
        sizes,
        num_clusters,
        noise_count,
        size_histogram,
        mean_size,
        largest_cluster,
    }
}
