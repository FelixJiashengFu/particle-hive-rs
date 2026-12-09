use std::collections::HashMap;

use hive_core::{BoundaryMode, ParticleSnapshot};

const MAX_DENSE_CELLS: usize = 262_144;
/// Upper bound on dense `orig_id`-indexed output vectors when `orig_ids` are sparse.
pub(crate) const MAX_DENSE_ORIG_ID_LEN: usize = 1_048_576;

#[inline]
pub(crate) fn bounded_orig_id_len(snapshot: &ParticleSnapshot) -> usize {
    let n = snapshot.len();
    let max_oid = snapshot
        .orig_ids
        .iter()
        .copied()
        .max()
        .map_or(0, |m| (m as usize).saturating_add(1));
    let cap = n.max(MAX_DENSE_ORIG_ID_LEN);
    max_oid.max(n).min(cap)
}

/// Spatial-hash cell grid supporting 2D/3D Periodic (MIC) and non-periodic particle queries.
pub(crate) struct SpatialGrid {
    is_3d: bool,
    boundary: BoundaryMode,
    box_size: [f32; 3],
    cell_size: f32,
    backend: GridBackend,
}

enum GridBackend {
    Dense {
        origin: [f32; 3],
        dims: [usize; 3],
        actual_cell: [f32; 3],
        offsets: Vec<usize>,
        items: Vec<usize>,
    },
    Hash {
        buckets: HashMap<(i32, i32, i32), Vec<usize>>,
    },
}

impl SpatialGrid {
    /// Builds a spatial grid over `snapshot` particles (or only `subset` indices if provided).
    pub fn build(snapshot: &ParticleSnapshot, subset: Option<&[usize]>, cell_size: f32) -> Self {
        let cell_size = cell_size.max(1e-3);
        let is_3d = snapshot.is_3d;
        let boundary = snapshot.boundary;
        let box_size = [
            snapshot.box_size[0].max(1e-3),
            snapshot.box_size[1].max(1e-3),
            if is_3d {
                snapshot.box_size[2].max(1e-3)
            } else {
                1.0
            },
        ];

        let count = subset.map_or(snapshot.len(), |s| s.len());
        if count == 0 {
            return Self {
                is_3d,
                boundary,
                box_size,
                cell_size,
                backend: GridBackend::Dense {
                    origin: [0.0; 3],
                    dims: [1, 1, 1],
                    actual_cell: box_size,
                    offsets: vec![0, 0],
                    items: Vec::new(),
                },
            };
        }

        let iter_indices = |f: &mut dyn FnMut(usize, [f32; 3])| {
            if let Some(sub) = subset {
                for &idx in sub {
                    if let Some(&pos) = snapshot.positions.get(idx) {
                        if is_finite_pos(pos, is_3d) {
                            f(idx, pos);
                        }
                    }
                }
            } else {
                for (idx, &pos) in snapshot.positions.iter().enumerate() {
                    if is_finite_pos(pos, is_3d) {
                        f(idx, pos);
                    }
                }
            }
        };

        if boundary == BoundaryMode::Periodic {
            let mut dims = [
                (box_size[0] / cell_size).floor().max(1.0) as usize,
                (box_size[1] / cell_size).floor().max(1.0) as usize,
                if is_3d {
                    (box_size[2] / cell_size).floor().max(1.0) as usize
                } else {
                    1
                },
            ];
            cap_dims(&mut dims, is_3d);
            let actual_cell = [
                box_size[0] / dims[0] as f32,
                box_size[1] / dims[1] as f32,
                if is_3d {
                    box_size[2] / dims[2] as f32
                } else {
                    1.0
                },
            ];
            let total_cells = dims[0].saturating_mul(dims[1]).saturating_mul(dims[2]);
            let mut counts = vec![0usize; total_cells];
            iter_indices(&mut |_, pos| {
                let c = periodic_cell(pos, box_size, actual_cell, dims, is_3d);
                counts[c] += 1;
            });

            let offsets = prefix_sum_offsets(&counts);
            let total_items = offsets[total_cells];
            let mut cursor = offsets[..total_cells].to_vec();
            let mut items = vec![0usize; total_items];
            iter_indices(&mut |idx, pos| {
                let c = periodic_cell(pos, box_size, actual_cell, dims, is_3d);
                items[cursor[c]] = idx;
                cursor[c] += 1;
            });

            return Self {
                is_3d,
                boundary,
                box_size,
                cell_size,
                backend: GridBackend::Dense {
                    origin: [0.0; 3],
                    dims,
                    actual_cell,
                    offsets,
                    items,
                },
            };
        }

        // Non-periodic: compute AABB of finite points so out-of-box coords still hash accurately.
        let mut min_p = [f32::INFINITY; 3];
        let mut max_p = [f32::NEG_INFINITY; 3];
        iter_indices(&mut |_, pos| {
            min_p[0] = min_p[0].min(pos[0]);
            min_p[1] = min_p[1].min(pos[1]);
            max_p[0] = max_p[0].max(pos[0]);
            max_p[1] = max_p[1].max(pos[1]);
            if is_3d {
                min_p[2] = min_p[2].min(pos[2]);
                max_p[2] = max_p[2].max(pos[2]);
            }
        });

        if !min_p[0].is_finite() {
            return Self {
                is_3d,
                boundary,
                box_size,
                cell_size,
                backend: GridBackend::Dense {
                    origin: [0.0; 3],
                    dims: [1, 1, 1],
                    actual_cell: [cell_size; 3],
                    offsets: vec![0, 0],
                    items: Vec::new(),
                },
            };
        }

        if !is_3d {
            min_p[2] = 0.0;
            max_p[2] = 0.0;
        }

        let nx = (((max_p[0] - min_p[0]) / cell_size).floor().max(0.0) as u64).saturating_add(1);
        let ny = (((max_p[1] - min_p[1]) / cell_size).floor().max(0.0) as u64).saturating_add(1);
        let nz = if is_3d {
            (((max_p[2] - min_p[2]) / cell_size).floor().max(0.0) as u64).saturating_add(1)
        } else {
            1
        };

        if nx.saturating_mul(ny).saturating_mul(nz) <= MAX_DENSE_CELLS as u64 {
            let dims = [nx as usize, ny as usize, nz as usize];
            let actual_cell = [cell_size; 3];
            let total_cells = dims[0].saturating_mul(dims[1]).saturating_mul(dims[2]);
            let mut counts = vec![0usize; total_cells];
            iter_indices(&mut |_, pos| {
                let c = bounded_cell(pos, min_p, actual_cell, dims, is_3d);
                counts[c] += 1;
            });

            let offsets = prefix_sum_offsets(&counts);
            let total_items = offsets[total_cells];
            let mut cursor = offsets[..total_cells].to_vec();
            let mut items = vec![0usize; total_items];
            iter_indices(&mut |idx, pos| {
                let c = bounded_cell(pos, min_p, actual_cell, dims, is_3d);
                items[cursor[c]] = idx;
                cursor[c] += 1;
            });

            Self {
                is_3d,
                boundary,
                box_size,
                cell_size,
                backend: GridBackend::Dense {
                    origin: min_p,
                    dims,
                    actual_cell,
                    offsets,
                    items,
                },
            }
        } else {
            let mut buckets: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::with_capacity(count);
            iter_indices(&mut |idx, pos| {
                let key = hash_cell_key(pos, cell_size, is_3d);
                buckets.entry(key).or_default().push(idx);
            });
            Self {
                is_3d,
                boundary,
                box_size,
                cell_size,
                backend: GridBackend::Hash { buckets },
            }
        }
    }

    /// Visits every candidate neighbor snapshot index in the 3^d cell neighborhood of `pos`.
    pub fn for_each_candidate(&self, pos: [f32; 3], mut visitor: impl FnMut(usize)) {
        if !is_finite_pos(pos, self.is_3d) {
            return;
        }
        match &self.backend {
            GridBackend::Dense {
                origin,
                dims,
                actual_cell,
                offsets,
                items,
            } => {
                if self.boundary == BoundaryMode::Periodic {
                    let cx =
                        (pos[0].rem_euclid(self.box_size[0]) / actual_cell[0]).floor() as isize;
                    let cy =
                        (pos[1].rem_euclid(self.box_size[1]) / actual_cell[1]).floor() as isize;
                    let cz = if self.is_3d {
                        (pos[2].rem_euclid(self.box_size[2]) / actual_cell[2]).floor() as isize
                    } else {
                        0
                    };
                    let cx = cx.clamp(0, dims[0] as isize - 1);
                    let cy = cy.clamp(0, dims[1] as isize - 1);
                    let cz = cz.clamp(0, dims[2] as isize - 1);

                    let rx = periodic_offsets(dims[0]);
                    let ry = periodic_offsets(dims[1]);
                    let rz = if self.is_3d {
                        periodic_offsets(dims[2])
                    } else {
                        &[0][..]
                    };

                    for &dx in rx {
                        let nx = (cx + dx).rem_euclid(dims[0] as isize) as usize;
                        for &dy in ry {
                            let ny = (cy + dy).rem_euclid(dims[1] as isize) as usize;
                            for &dz in rz {
                                let nz = (cz + dz).rem_euclid(dims[2] as isize) as usize;
                                let flat = (nz * dims[1] + ny) * dims[0] + nx;
                                for &idx in &items[offsets[flat]..offsets[flat + 1]] {
                                    visitor(idx);
                                }
                            }
                        }
                    }
                } else {
                    let cx = ((pos[0] - origin[0]) / actual_cell[0]).floor() as isize;
                    let cy = ((pos[1] - origin[1]) / actual_cell[1]).floor() as isize;
                    let cz = if self.is_3d {
                        ((pos[2] - origin[2]) / actual_cell[2]).floor() as isize
                    } else {
                        0
                    };
                    let x0 = cx.saturating_sub(1).max(0) as usize;
                    let x1 = cx.saturating_add(1).min(dims[0] as isize - 1);
                    let y0 = cy.saturating_sub(1).max(0) as usize;
                    let y1 = cy.saturating_add(1).min(dims[1] as isize - 1);
                    let (z0, z1) = if self.is_3d {
                        (
                            cz.saturating_sub(1).max(0) as usize,
                            cz.saturating_add(1).min(dims[2] as isize - 1),
                        )
                    } else {
                        (0, 0)
                    };
                    if x1 < 0 || y1 < 0 || z1 < 0 {
                        return;
                    }
                    let (x1, y1, z1) = (x1 as usize, y1 as usize, z1 as usize);
                    if x0 > x1 || y0 > y1 || z0 > z1 {
                        return;
                    }
                    for nz in z0..=z1 {
                        for ny in y0..=y1 {
                            for nx in x0..=x1 {
                                let flat = (nz * dims[1] + ny) * dims[0] + nx;
                                for &idx in &items[offsets[flat]..offsets[flat + 1]] {
                                    visitor(idx);
                                }
                            }
                        }
                    }
                }
            }
            GridBackend::Hash { buckets } => {
                let (cx, cy, cz) = hash_cell_key(pos, self.cell_size, self.is_3d);
                let z_range = if self.is_3d { -1..=1 } else { 0..=0 };
                for dx in -1..=1 {
                    let Some(nx) = cx.checked_add(dx) else {
                        continue;
                    };
                    for dy in -1..=1 {
                        let Some(ny) = cy.checked_add(dy) else {
                            continue;
                        };
                        for dz in z_range.clone() {
                            let Some(nz) = cz.checked_add(dz) else {
                                continue;
                            };
                            if let Some(list) = buckets.get(&(nx, ny, nz)) {
                                for &idx in list {
                                    visitor(idx);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[inline]
pub(crate) fn is_finite_pos(pos: [f32; 3], is_3d: bool) -> bool {
    pos[0].is_finite() && pos[1].is_finite() && (!is_3d || pos[2].is_finite())
}

#[inline]
pub(crate) fn effective_box_volume(snapshot: &ParticleSnapshot, fallback_vol: f32) -> f32 {
    let w = snapshot.box_size[0];
    let h = snapshot.box_size[1];
    let d = snapshot.box_size[2];
    if w > 0.0 && h > 0.0 && (!snapshot.is_3d || d > 0.0) {
        if snapshot.is_3d {
            w * h * d
        } else {
            w * h
        }
    } else {
        fallback_vol.max(1e-6)
    }
}

fn cap_dims(dims: &mut [usize; 3], is_3d: bool) {
    while dims[0].saturating_mul(dims[1]).saturating_mul(dims[2]) > MAX_DENSE_CELLS {
        if dims[0] >= dims[1] && (!is_3d || dims[0] >= dims[2]) && dims[0] > 1 {
            dims[0] = (dims[0] / 2).max(1);
        } else if (!is_3d || dims[1] >= dims[2]) && dims[1] > 1 {
            dims[1] = (dims[1] / 2).max(1);
        } else if is_3d && dims[2] > 1 {
            dims[2] = (dims[2] / 2).max(1);
        } else {
            break;
        }
    }
}

fn periodic_offsets(n: usize) -> &'static [isize] {
    match n {
        0 | 1 => &[0],
        2 => &[0, 1],
        _ => &[-1, 0, 1],
    }
}

#[inline]
fn periodic_cell(
    pos: [f32; 3],
    box_size: [f32; 3],
    actual_cell: [f32; 3],
    dims: [usize; 3],
    is_3d: bool,
) -> usize {
    let ix = ((pos[0].rem_euclid(box_size[0]) / actual_cell[0]).floor() as usize).min(dims[0] - 1);
    let iy = ((pos[1].rem_euclid(box_size[1]) / actual_cell[1]).floor() as usize).min(dims[1] - 1);
    let iz = if is_3d {
        ((pos[2].rem_euclid(box_size[2]) / actual_cell[2]).floor() as usize).min(dims[2] - 1)
    } else {
        0
    };
    (iz * dims[1] + iy) * dims[0] + ix
}

#[inline]
fn bounded_cell(
    pos: [f32; 3],
    origin: [f32; 3],
    actual_cell: [f32; 3],
    dims: [usize; 3],
    is_3d: bool,
) -> usize {
    let ix = (((pos[0] - origin[0]) / actual_cell[0]).floor().max(0.0) as usize).min(dims[0] - 1);
    let iy = (((pos[1] - origin[1]) / actual_cell[1]).floor().max(0.0) as usize).min(dims[1] - 1);
    let iz = if is_3d {
        (((pos[2] - origin[2]) / actual_cell[2]).floor().max(0.0) as usize).min(dims[2] - 1)
    } else {
        0
    };
    (iz * dims[1] + iy) * dims[0] + ix
}

#[inline]
fn hash_cell_key(pos: [f32; 3], cell_size: f32, is_3d: bool) -> (i32, i32, i32) {
    let cx = (pos[0] / cell_size).floor() as i32;
    let cy = (pos[1] / cell_size).floor() as i32;
    let cz = if is_3d {
        (pos[2] / cell_size).floor() as i32
    } else {
        0
    };
    (cx, cy, cz)
}

fn prefix_sum_offsets(counts: &[usize]) -> Vec<usize> {
    let mut offsets = Vec::with_capacity(counts.len() + 1);
    let mut acc = 0usize;
    offsets.push(0);
    for &c in counts {
        acc += c;
        offsets.push(acc);
    }
    offsets
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot_with_positions(
        positions: Vec<[f32; 3]>,
        is_3d: bool,
        boundary: BoundaryMode,
        box_size: [f32; 3],
    ) -> ParticleSnapshot {
        ParticleSnapshot {
            positions,
            velocities: Vec::new(),
            forces: Vec::new(),
            potential_energies: Vec::new(),
            unwrapped_positions: Vec::new(),
            types: Vec::new(),
            orig_ids: Vec::new(),
            local_counts: Vec::new(),
            cluster_ids: None,
            step: 0,
            sim_time: 0.0,
            box_size,
            is_3d,
            boundary,
            species_names: Vec::new(),
            species_masses: Vec::new(),
            species_radii: Vec::new(),
        }
    }

    fn make_periodic_3d_snapshot(box_size: [f32; 3], pos: [f32; 3]) -> ParticleSnapshot {
        ParticleSnapshot {
            positions: vec![pos],
            velocities: vec![[0.0, 0.0, 0.0]],
            forces: vec![[0.0, 0.0, 0.0]],
            potential_energies: vec![0.0],
            unwrapped_positions: vec![pos],
            types: vec![0],
            orig_ids: vec![0],
            local_counts: vec![0.0],
            cluster_ids: None,
            step: 0,
            sim_time: 0.0,
            box_size,
            is_3d: true,
            boundary: BoundaryMode::Periodic,
            species_names: vec!["A".to_string()],
            species_masses: vec![1.0],
            species_radii: vec![1.0],
        }
    }

    #[test]
    fn periodic_extreme_box_caps_dims_without_overflow() {
        for is_3d in [false, true] {
            let snap = snapshot_with_positions(
                vec![[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]],
                is_3d,
                BoundaryMode::Periodic,
                [1e38, 1e38, 1e38],
            );
            let grid = SpatialGrid::build(&snap, None, 1.0);
            match &grid.backend {
                GridBackend::Dense { dims, .. } => {
                    assert!(dims[0] >= 1 && dims[1] >= 1 && dims[2] >= 1);
                    assert!(dims[0] * dims[1] * dims[2] <= MAX_DENSE_CELLS);
                }
                GridBackend::Hash { .. } => panic!("periodic grid should use dense backend"),
            }
            let mut visited = Vec::new();
            grid.for_each_candidate([0.0, 0.0, 0.0], |idx| visited.push(idx));
            assert!(visited.contains(&0));
        }
    }

    #[test]
    fn non_periodic_saturated_span_falls_back_to_hash() {
        let snap = snapshot_with_positions(
            vec![[-1e38, -1e38, -1e38], [1e38, 1e38, 1e38]],
            true,
            BoundaryMode::SoftWall,
            [100.0, 100.0, 100.0],
        );
        let grid = SpatialGrid::build(&snap, None, 1.0);
        assert!(matches!(grid.backend, GridBackend::Hash { .. }));

        let mut found_min = Vec::new();
        grid.for_each_candidate([-1e38, -1e38, -1e38], |idx| found_min.push(idx));
        assert!(found_min.contains(&0));

        let mut found_max = Vec::new();
        grid.for_each_candidate([1e38, 1e38, 1e38], |idx| found_max.push(idx));
        assert!(found_max.contains(&1));
    }

    #[test]
    fn dense_non_periodic_query_handles_extreme_out_of_bounds_positions() {
        let snap = snapshot_with_positions(
            vec![[0.0, 0.0, 0.0], [2.0, 2.0, 2.0]],
            true,
            BoundaryMode::SoftWall,
            [10.0, 10.0, 10.0],
        );
        let grid = SpatialGrid::build(&snap, None, 1.0);
        assert!(matches!(grid.backend, GridBackend::Dense { .. }));

        let mut visited = Vec::new();
        grid.for_each_candidate([-1e38, -1e38, -1e38], |idx| visited.push(idx));
        grid.for_each_candidate([1e38, 1e38, 1e38], |idx| visited.push(idx));
        assert!(visited.is_empty());
    }

    #[test]
    fn cap_dims_handles_u64_overflow_and_extreme_dimensions() {
        let mut exact_u64_wrap = [4_194_304usize, 4_194_304, 1_048_576];
        cap_dims(&mut exact_u64_wrap, true);
        let prod =
            exact_u64_wrap[0] as u128 * exact_u64_wrap[1] as u128 * exact_u64_wrap[2] as u128;
        assert!(prod >= 1 && prod <= MAX_DENSE_CELLS as u128);

        let mut extreme = [usize::MAX, usize::MAX, usize::MAX];
        cap_dims(&mut extreme, true);
        let prod_ext = extreme[0] as u128 * extreme[1] as u128 * extreme[2] as u128;
        assert!(prod_ext >= 1 && prod_ext <= MAX_DENSE_CELLS as u128);
    }

    #[test]
    fn periodic_spatial_grid_handles_extreme_3d_boxes() {
        for &(box_size, pos) in &[
            (
                [4_194_304.0f32, 4_194_304.0, 1_048_576.0],
                [10.0, 20.0, 30.0],
            ),
            ([1e20f32, 1e20, 1e20], [1e10, 2e10, 3e10]),
        ] {
            let snap = make_periodic_3d_snapshot(box_size, pos);
            let grid = SpatialGrid::build(&snap, None, 1.0);
            match &grid.backend {
                GridBackend::Dense { dims, .. } => {
                    let prod = dims[0] as u128 * dims[1] as u128 * dims[2] as u128;
                    assert!(
                        prod >= 1 && prod <= MAX_DENSE_CELLS as u128,
                        "dense grid dims {dims:?} exceeded MAX_DENSE_CELLS for box {box_size:?}"
                    );
                }
                GridBackend::Hash { .. } => {
                    panic!("periodic spatial grid should use Dense backend");
                }
            }
            let mut found = Vec::new();
            grid.for_each_candidate(pos, |idx| found.push(idx));
            assert!(
                found.contains(&0),
                "expected particle 0 in candidate neighborhood for box {box_size:?}"
            );
        }
    }
}
