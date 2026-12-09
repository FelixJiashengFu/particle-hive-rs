use glam::Vec3;
use rand::Rng;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use rayon::prelude::*;

use crate::config::{
    BoundaryMode, IntegratorMode, RuntimeOverrides, SimulationConfig, ThermostatMode,
    MAX_GRID_CELLS,
};
use crate::gpu_types::{
    AuxParticleGpu, GpuStatsOut, PairInteractionGpu, ParticleGpu, ReactionRuleGpu, SpeciesGpu,
};
use crate::init::init_particles;
use crate::potentials::{
    eval_individual_forces, eval_pairwise_entry, stillinger_weber_three_body_precomputed,
    tersoff_cutoff, wca, SwPrecomputedPair,
};
use crate::state::ParticleSnapshot;

#[inline]
fn hash_u64(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[inline]
fn box_muller_3d(seed_base: u64) -> Vec3 {
    let u1 = (((hash_u64(seed_base) >> 11) as f64) * (1.0 / (1u64 << 53) as f64)).max(1e-12);
    let u2 =
        ((hash_u64(seed_base ^ 0x9e37_79b9_7f4a_7c15) >> 11) as f64) * (1.0 / (1u64 << 53) as f64);
    let u3 = (((hash_u64(seed_base ^ 0x517c_c1b7_2722_0a95) >> 11) as f64)
        * (1.0 / (1u64 << 53) as f64))
        .max(1e-12);
    let u4 =
        ((hash_u64(seed_base ^ 0x243f_6a88_85a3_08d3) >> 11) as f64) * (1.0 / (1u64 << 53) as f64);

    let tau = std::f64::consts::TAU;
    let r1 = (-2.0 * u1.ln()).sqrt();
    let r2 = (-2.0 * u3.ln()).sqrt();
    let g0 = (r1 * (tau * u2).cos()) as f32;
    let g1 = (r1 * (tau * u2).sin()) as f32;
    let g2 = (r2 * (tau * u4).cos()) as f32;
    Vec3::new(g0, g1, g2)
}

/// Minimum particle count to enable parallel spatial grid hashing, counting, and scatter.
/// Below this threshold, serial counting sort avoids thread synchronization overhead.
const PARALLEL_GRID_THRESHOLD: usize = 2048;

/// Upper bound on histogram chunks so `chunk_offsets` stays bounded even at `MAX_GRID_CELLS` (262,144).
const MAX_HISTOGRAM_CHUNKS: usize = 32;

/// Wrapper for a raw mutable pointer into a pre-allocated slice that is written at
/// strictly disjoint indices across Rayon worker threads.
#[derive(Copy, Clone)]
struct SendPtr<T> {
    ptr: *mut T,
    #[cfg(debug_assertions)]
    len: usize,
}

// SAFETY: Callers guarantee each thread writes only to strictly disjoint indices within `0..len`.
unsafe impl<T: Send> Send for SendPtr<T> {}
// SAFETY: Callers guarantee each thread writes only to strictly disjoint indices within `0..len`.
unsafe impl<T: Send> Sync for SendPtr<T> {}

impl<T> SendPtr<T> {
    #[inline]
    fn from_mut_slice(slice: &mut [T]) -> Self {
        Self {
            ptr: slice.as_mut_ptr(),
            #[cfg(debug_assertions)]
            len: slice.len(),
        }
    }

    /// # Safety
    /// Caller must ensure `idx < len` and no other thread concurrently reads or writes `idx`.
    #[inline]
    unsafe fn write(&self, idx: usize, val: T) {
        #[cfg(debug_assertions)]
        debug_assert!(
            idx < self.len,
            "SendPtr::write out of bounds: {idx} >= {}",
            self.len
        );
        // SAFETY: Disjointness and bounds are guaranteed by caller.
        unsafe {
            self.ptr.add(idx).write(val);
        }
    }
}

#[derive(Copy, Clone)]
struct SwNeighbor {
    idx: usize,
    u: Vec3,
    pre: SwPrecomputedPair,
    epsilon: f32,
    lambda: f32,
    cos_theta0: f32,
}

/// Persistent per-chunk Stillinger-Weber workspace reused across steps to avoid
/// per-step heap allocations during single-pass apex scatter.
struct SwChunkScratch {
    forces: Vec<Vec3>,
    pe: Vec<f32>,
    neighbors: Vec<SwNeighbor>,
}

impl SwChunkScratch {
    fn new(n: usize) -> Self {
        Self {
            forces: vec![Vec3::ZERO; n],
            pe: vec![0.0; n],
            neighbors: Vec::with_capacity(32),
        }
    }

    fn ensure_len(&mut self, n: usize) {
        if self.forces.len() != n {
            self.forces.resize(n, Vec3::ZERO);
            self.pe.resize(n, 0.0);
        }
    }
}

/// Persistent spatial grid workspace partitioning sorted particle buffers by grid cell.
struct SpatialGrid {
    grid_size: f32,
    cells: [u32; 3],
    cell_starts: Vec<u32>,
    cell_ends: Vec<u32>,
    /// Compact per-particle cell key (`u32`, safe since `total_cells <= MAX_GRID_CELLS`).
    keys: Vec<u32>,
    /// Per-cell counts / write cursors reused on the serial path.
    counts: Vec<u32>,
    /// Flattened per-chunk histograms / disjoint write offsets (`actual_chunks * total_cells`).
    chunk_offsets: Vec<u32>,
    /// Reusable double buffer for sorted `ParticleGpu` records.
    scratch_particles: Vec<ParticleGpu>,
    /// Reusable double buffer for sorted `AuxParticleGpu` records.
    scratch_aux: Vec<AuxParticleGpu>,
}

impl SpatialGrid {
    fn new() -> Self {
        Self {
            grid_size: 1.0,
            cells: [1, 1, 1],
            cell_starts: Vec::new(),
            cell_ends: Vec::new(),
            keys: Vec::new(),
            counts: Vec::new(),
            chunk_offsets: Vec::new(),
            scratch_particles: Vec::new(),
            scratch_aux: Vec::new(),
        }
    }

    fn rebuild(
        &mut self,
        particles: &mut Vec<ParticleGpu>,
        aux: &mut Vec<AuxParticleGpu>,
        cfg: &SimulationConfig,
    ) {
        self.rebuild_with_threshold(particles, aux, cfg, PARALLEL_GRID_THRESHOLD);
    }

    fn rebuild_with_threshold(
        &mut self,
        particles: &mut Vec<ParticleGpu>,
        aux: &mut Vec<AuxParticleGpu>,
        cfg: &SimulationConfig,
        parallel_threshold: usize,
    ) {
        let (grid_size, cells) = cfg.effective_grid();
        let max_cells = MAX_GRID_CELLS as usize;
        let total_cells = (cells[0] as usize)
            .checked_mul(cells[1] as usize)
            .and_then(|xy| xy.checked_mul(cells[2] as usize))
            .unwrap_or(max_cells)
            .clamp(1, max_cells);
        let n = particles.len();
        let is_3d = cfg.simulation.three_dimensions;
        let is_pbc = cfg.simulation.boundary == BoundaryMode::Periodic;

        self.grid_size = grid_size;
        self.cells = cells;

        if self.cell_starts.len() != total_cells {
            self.cell_starts.resize(total_cells, 0);
            self.cell_ends.resize(total_cells, 0);
            self.counts.resize(total_cells, 0);
        }
        if self.keys.len() != n {
            self.keys.resize(n, 0);
        }
        if self.scratch_particles.len() != n {
            self.scratch_particles.resize(n, ParticleGpu::default());
        }
        if self.scratch_aux.len() != n {
            self.scratch_aux.resize(n, AuxParticleGpu::default());
        }

        if n == 0 {
            self.cell_starts.fill(0);
            self.cell_ends.fill(0);
            return;
        }

        let num_threads = rayon::current_num_threads();
        if n < parallel_threshold || num_threads <= 1 {
            // Serial counting sort reusing persistent buffers.
            self.counts.fill(0);
            for (p, key) in particles.iter().zip(self.keys.iter_mut()) {
                let cid = pos_to_cell_id(p.pos_radius, grid_size, cells, is_3d, is_pbc);
                *key = cid as u32;
                self.counts[cid] += 1;
            }

            let mut offset = 0u32;
            for c in 0..total_cells {
                self.cell_starts[c] = offset;
                offset += self.counts[c];
                self.cell_ends[c] = offset;
                // Reuse `self.counts` in place as write cursors.
                self.counts[c] = self.cell_starts[c];
            }

            for i in 0..n {
                let c = self.keys[i] as usize;
                let dst = self.counts[c] as usize;
                self.counts[c] += 1;
                self.scratch_particles[dst] = particles[i];
                self.scratch_aux[dst] = aux[i];
            }
        } else {
            // Parallel deterministic counting sort across Rayon chunks.
            let num_chunks = num_threads.clamp(2, MAX_HISTOGRAM_CHUNKS).min(n);
            let chunk_size = n.div_ceil(num_chunks);
            let actual_chunks = n.div_ceil(chunk_size);
            let hist_len = actual_chunks * total_cells;
            if self.chunk_offsets.len() != hist_len {
                self.chunk_offsets.resize(hist_len, 0);
            }

            // Phase A: Hash particles to cell keys and build per-chunk histograms in parallel.
            particles
                .par_chunks(chunk_size)
                .zip(self.keys.par_chunks_mut(chunk_size))
                .zip(self.chunk_offsets.par_chunks_mut(total_cells))
                .for_each(|((p_chunk, key_chunk), hist)| {
                    hist.fill(0);
                    for (p, key) in p_chunk.iter().zip(key_chunk.iter_mut()) {
                        let cid = pos_to_cell_id(p.pos_radius, grid_size, cells, is_3d, is_pbc);
                        *key = cid as u32;
                        hist[cid] += 1;
                    }
                });

            // Phase B: Prefix sum across cells and chunks in chunk-index order,
            // preserving the exact deterministic particle order of serial counting sort.
            let mut offset = 0u32;
            for c in 0..total_cells {
                self.cell_starts[c] = offset;
                for chunk in 0..actual_chunks {
                    let idx = chunk * total_cells + c;
                    let cnt = self.chunk_offsets[idx];
                    self.chunk_offsets[idx] = offset;
                    offset += cnt;
                }
                self.cell_ends[c] = offset;
            }

            // Phase C: Scatter particles and aux records into disjoint destination slots in parallel.
            let dst_particles = SendPtr::from_mut_slice(&mut self.scratch_particles);
            let dst_aux = SendPtr::from_mut_slice(&mut self.scratch_aux);
            particles
                .par_chunks(chunk_size)
                .zip(aux.par_chunks(chunk_size))
                .zip(self.keys.par_chunks(chunk_size))
                .zip(self.chunk_offsets.par_chunks_mut(total_cells))
                .for_each(|(((p_chunk, a_chunk), key_chunk), offsets)| {
                    for ((p, a), &key) in p_chunk.iter().zip(a_chunk.iter()).zip(key_chunk.iter()) {
                        let c = key as usize;
                        let dst = offsets[c] as usize;
                        offsets[c] += 1;
                        // SAFETY: Phase B assigns each (chunk, cell) a strictly disjoint range
                        // in `0..n` whose length equals the exact count of `key == c` in this chunk.
                        unsafe {
                            dst_particles.write(dst, *p);
                            dst_aux.write(dst, *a);
                        }
                    }
                });
        }

        std::mem::swap(particles, &mut self.scratch_particles);
        std::mem::swap(aux, &mut self.scratch_aux);
    }

    #[inline]
    fn cell_coords(&self, pos: [f32; 4], is_3d: bool, is_pbc: bool) -> [i32; 3] {
        let cx = (pos[0] / self.grid_size).floor() as i32;
        let cy = (pos[1] / self.grid_size).floor() as i32;
        let cz = if is_3d {
            (pos[2] / self.grid_size).floor() as i32
        } else {
            0
        };
        if is_pbc {
            [
                cx.rem_euclid(self.cells[0] as i32),
                cy.rem_euclid(self.cells[1] as i32),
                if is_3d {
                    cz.rem_euclid(self.cells[2] as i32)
                } else {
                    0
                },
            ]
        } else {
            [
                cx.clamp(0, self.cells[0] as i32 - 1),
                cy.clamp(0, self.cells[1] as i32 - 1),
                if is_3d {
                    cz.clamp(0, self.cells[2] as i32 - 1)
                } else {
                    0
                },
            ]
        }
    }

    #[inline]
    fn linear_cell(&self, cx: i32, cy: i32, cz: i32) -> usize {
        (cx as usize)
            + (cy as usize) * (self.cells[0] as usize)
            + (cz as usize) * (self.cells[0] as usize) * (self.cells[1] as usize)
    }

    #[inline]
    fn neighbor_offsets(&self, axis: usize, is_pbc: bool) -> std::ops::RangeInclusive<i32> {
        let nc = self.cells[axis] as i32;
        if is_pbc {
            if nc == 1 {
                0..=0
            } else if nc == 2 {
                0..=1
            } else {
                -1..=1
            }
        } else {
            -1..=1
        }
    }

    #[inline]
    fn resolve_neighbor_cell(
        &self,
        c: [i32; 3],
        off: [i32; 3],
        is_3d: bool,
        is_pbc: bool,
    ) -> Option<usize> {
        let mut nx = c[0] + off[0];
        let mut ny = c[1] + off[1];
        let mut nz = if is_3d { c[2] + off[2] } else { 0 };
        if is_pbc {
            nx = nx.rem_euclid(self.cells[0] as i32);
            ny = ny.rem_euclid(self.cells[1] as i32);
            if is_3d {
                nz = nz.rem_euclid(self.cells[2] as i32);
            }
        } else {
            if nx < 0 || nx >= self.cells[0] as i32 || ny < 0 || ny >= self.cells[1] as i32 {
                return None;
            }
            if is_3d && (nz < 0 || nz >= self.cells[2] as i32) {
                return None;
            }
        }
        Some(self.linear_cell(nx, ny, nz))
    }
}

#[inline]
fn pos_to_cell_id(
    pos: [f32; 4],
    grid_size: f32,
    cells: [u32; 3],
    is_3d: bool,
    is_pbc: bool,
) -> usize {
    let cx = (pos[0] / grid_size).floor() as i32;
    let cy = (pos[1] / grid_size).floor() as i32;
    let cz = if is_3d {
        (pos[2] / grid_size).floor() as i32
    } else {
        0
    };
    let (ix, iy, iz) = if is_pbc {
        (
            cx.rem_euclid(cells[0] as i32) as usize,
            cy.rem_euclid(cells[1] as i32) as usize,
            if is_3d {
                cz.rem_euclid(cells[2] as i32) as usize
            } else {
                0
            },
        )
    } else {
        (
            cx.clamp(0, cells[0] as i32 - 1) as usize,
            cy.clamp(0, cells[1] as i32 - 1) as usize,
            if is_3d {
                cz.clamp(0, cells[2] as i32 - 1) as usize
            } else {
                0
            },
        )
    };
    ix + iy * (cells[0] as usize) + iz * (cells[0] as usize) * (cells[1] as usize)
}

#[inline]
fn min_image_vec(a: Vec3, b: Vec3, box_arr: [f32; 3], is_3d: bool, is_pbc: bool) -> Vec3 {
    let mut d = a - b;
    if !is_3d {
        d.z = 0.0;
    }
    if is_pbc {
        d.x -= (d.x / box_arr[0]).round() * box_arr[0];
        d.y -= (d.y / box_arr[1]).round() * box_arr[1];
        if is_3d {
            d.z -= (d.z / box_arr[2]).round() * box_arr[2];
        }
    }
    d
}

/// Rayon-parallel CPU molecular dynamics reference simulator.
pub struct CpuSimulation {
    base_config: SimulationConfig,
    effective_config: SimulationConfig,
    overrides: RuntimeOverrides,
    particles: Vec<ParticleGpu>,
    aux: Vec<AuxParticleGpu>,
    grid: SpatialGrid,
    force_scratch: Vec<[f32; 4]>,
    sw_scratch: Vec<SwChunkScratch>,
    species_gpu: Vec<SpeciesGpu>,
    pair_table: Vec<PairInteractionGpu>,
    reactions_gpu: Vec<ReactionRuleGpu>,
    step: u64,
    sim_time: f64,
    seed: u64,
    nose_hoover_xi: f32,
    last_virial: f32,
}

impl CpuSimulation {
    pub fn new(config: &SimulationConfig, seed: u64) -> Self {
        let init = init_particles(config, seed);
        let mut sim = Self {
            base_config: config.clone(),
            effective_config: config.clone(),
            overrides: RuntimeOverrides::default(),
            particles: init.particles,
            aux: init.aux,
            grid: SpatialGrid::new(),
            force_scratch: Vec::new(),
            sw_scratch: Vec::new(),
            species_gpu: config.to_gpu_species(),
            pair_table: config.to_gpu_pair_table(),
            reactions_gpu: config.to_gpu_reactions(),
            step: 0,
            sim_time: 0.0,
            seed,
            nose_hoover_xi: 0.0,
            last_virial: 0.0,
        };
        sim.initialize_forces();
        sim
    }

    pub fn config(&self) -> &SimulationConfig {
        &self.effective_config
    }

    pub fn base_config(&self) -> &SimulationConfig {
        &self.base_config
    }

    pub fn step_count(&self) -> u64 {
        self.step
    }

    pub fn sim_time(&self) -> f64 {
        self.sim_time
    }

    pub fn update_overrides(&mut self, overrides: &RuntimeOverrides) {
        self.overrides = overrides.clone();
        self.effective_config = self.base_config.apply_overrides(overrides);
        self.species_gpu = self.effective_config.to_gpu_species();
        self.pair_table = self.effective_config.to_gpu_pair_table();
        self.reactions_gpu = self.effective_config.to_gpu_reactions();
    }

    pub fn reload_config(&mut self, config: &SimulationConfig, seed: u64) {
        self.base_config = config.clone();
        self.effective_config = config.apply_overrides(&self.overrides);
        self.seed = seed;
        let init = init_particles(&self.effective_config, seed);
        self.particles = init.particles;
        self.aux = init.aux;
        self.species_gpu = self.effective_config.to_gpu_species();
        self.pair_table = self.effective_config.to_gpu_pair_table();
        self.reactions_gpu = self.effective_config.to_gpu_reactions();
        self.step = 0;
        self.sim_time = 0.0;
        self.nose_hoover_xi = 0.0;
        self.last_virial = 0.0;
        if !self.effective_config.has_stillinger_weber() {
            self.sw_scratch.clear();
        }
        self.initialize_forces();
    }

    /// Computes initial `force` and `potential_energy` at t=0 so the very first Verlet half-step is exact.
    fn initialize_forces(&mut self) {
        self.grid
            .rebuild(&mut self.particles, &mut self.aux, &self.effective_config);
        if self.particles.is_empty() {
            self.force_scratch.clear();
            return;
        }
        self.compute_local_counts();
        self.last_virial = self.compute_all_forces();
    }

    pub fn step(&mut self, passes: u32) {
        if self.particles.is_empty() {
            for _ in 0..passes {
                self.step = self.step.saturating_add(1);
                self.sim_time += self.effective_config.simulation.dt as f64;
            }
            return;
        }

        for _ in 0..passes {
            self.single_step();
        }
    }

    fn effective_target_thermostat(&self) -> (f32, f32) {
        let cfg = &self.effective_config;
        let mut target_v2 = cfg.simulation.target_velocity;
        let mut strength = cfg.simulation.target_velocity_strength;
        if self.overrides.sim.target_velocity.is_none() {
            if let Some((av2, astrength, _, _)) = cfg.anneal_target_at_step(self.step) {
                target_v2 = av2;
                if self.overrides.sim.target_velocity_strength.is_none() {
                    strength = astrength;
                }
            }
        }
        (target_v2, strength)
    }

    fn single_step(&mut self) {
        let cfg = &self.effective_config;
        let dt = cfg.simulation.dt;
        let is_3d = cfg.simulation.three_dimensions;
        let boundary = cfg.simulation.boundary;
        let integrator = cfg.simulation.integrator;
        let thermostat = cfg.simulation.thermostat;
        let box_arr = cfg.simulation.size.as_array(is_3d);
        let (target_v2, target_strength) = self.effective_target_thermostat();
        let dof_per_particle = if is_3d { 3.0 } else { 2.0 };
        let target_kt = (target_v2 / dof_per_particle).max(0.0);
        let gamma = cfg.simulation.langevin_gamma.max(0.0);
        let c1 = (-gamma * dt).exp();
        let sigma_ou_unit = ((1.0 - c1 * c1) * target_kt).max(0.0).sqrt();
        let step_num = self.step;
        let seed_num = self.seed;
        let max_vel = cfg.simulation.max_velocity.max(1e-4);

        // Stage 1: Half-step / position integration & boundary enforcement
        self.particles
            .par_iter_mut()
            .zip(self.aux.par_iter_mut())
            .for_each(|(p, a)| {
                let mut pos = Vec3::new(p.pos_radius[0], p.pos_radius[1], p.pos_radius[2]);
                let mut vel = Vec3::new(p.vel_inv_mass[0], p.vel_inv_mass[1], p.vel_inv_mass[2]);
                let inv_mass = p.vel_inv_mass[3];
                let force = Vec3::new(p.force_pot[0], p.force_pot[1], p.force_pot[2]);
                let acc = force * inv_mass;
                let old_pos = pos;

                match integrator {
                    IntegratorMode::VelocityVerlet => {
                        vel += acc * (0.5 * dt);
                        pos += vel * dt;
                    }
                    IntegratorMode::Langevin => {
                        // BAOAB: B (half) -> A (half) -> O -> A (half)
                        vel += acc * (0.5 * dt);
                        pos += vel * (0.5 * dt);
                        let noise = box_muller_3d(hash_u64(
                            seed_num
                                ^ (step_num.wrapping_mul(0x9e37_79b9_7f4a_7c15))
                                ^ (p.meta[1] as u64),
                        ));
                        vel = vel * c1 + noise * (sigma_ou_unit * inv_mass.sqrt());
                        if !is_3d {
                            vel.z = 0.0;
                        }
                        pos += vel * (0.5 * dt);
                    }
                    IntegratorMode::Minimize => {
                        let max_disp = (max_vel * dt).min(cfg.simulation.min_grid_size * 0.25);
                        let disp = (acc * dt).clamp_length_max(max_disp);
                        pos += disp;
                        vel = Vec3::ZERO;
                    }
                }

                if !is_3d {
                    pos.z = 0.0;
                    vel.z = 0.0;
                }

                // Update continuous unwrapped position before applying periodic wrapping
                let mut unwrapped = Vec3::new(
                    a.unwrapped_local[0],
                    a.unwrapped_local[1],
                    a.unwrapped_local[2],
                ) + (pos - old_pos);

                match boundary {
                    BoundaryMode::Periodic => {
                        pos.x = pos.x.rem_euclid(box_arr[0]);
                        pos.y = pos.y.rem_euclid(box_arr[1]);
                        if is_3d {
                            pos.z = pos.z.rem_euclid(box_arr[2]);
                        }
                    }
                    BoundaryMode::SoftWall => {
                        let eps = 1e-3f32;
                        pos.x = pos.x.clamp(eps, (box_arr[0] - eps).max(eps));
                        pos.y = pos.y.clamp(eps, (box_arr[1] - eps).max(eps));
                        if is_3d {
                            pos.z = pos.z.clamp(eps, (box_arr[2] - eps).max(eps));
                        }
                        unwrapped = pos;
                    }
                    BoundaryMode::Reflect => {
                        for axis in 0..3 {
                            if axis == 2 && !is_3d {
                                pos[2] = 0.0;
                                vel[2] = 0.0;
                                continue;
                            }
                            let lim = box_arr[axis];
                            if pos[axis] < 0.0 {
                                pos[axis] = (-pos[axis]).min(lim);
                                vel[axis] = vel[axis].abs();
                            } else if pos[axis] > lim {
                                pos[axis] = (2.0 * lim - pos[axis]).max(0.0);
                                vel[axis] = -vel[axis].abs();
                            }
                        }
                        unwrapped = pos;
                    }
                }

                p.pos_radius[0] = pos.x;
                p.pos_radius[1] = pos.y;
                p.pos_radius[2] = pos.z;
                p.vel_inv_mass[0] = vel.x;
                p.vel_inv_mass[1] = vel.y;
                p.vel_inv_mass[2] = vel.z;
                a.unwrapped_local[0] = unwrapped.x;
                a.unwrapped_local[1] = unwrapped.y;
                a.unwrapped_local[2] = unwrapped.z;
            });

        // Rebuild spatial hash grid after particle positions moved
        self.grid
            .rebuild(&mut self.particles, &mut self.aux, &self.effective_config);
        self.compute_local_counts();
        self.last_virial = self.compute_all_forces();

        // Stage 2: Second velocity half-step, thermostat, and velocity clamp
        let cfg = &self.effective_config;
        let max_v = cfg.simulation.max_velocity.max(1e-4);
        let n_particles = self.particles.len() as f32;

        // First complete B half-step
        self.particles.par_iter_mut().for_each(|p| {
            let mut vel = Vec3::new(p.vel_inv_mass[0], p.vel_inv_mass[1], p.vel_inv_mass[2]);
            let inv_mass = p.vel_inv_mass[3];
            let force = Vec3::new(p.force_pot[0], p.force_pot[1], p.force_pot[2]);
            match integrator {
                IntegratorMode::VelocityVerlet | IntegratorMode::Langevin => {
                    vel += force * (inv_mass * 0.5 * dt);
                }
                IntegratorMode::Minimize => {
                    vel = Vec3::ZERO;
                }
            }
            if !is_3d {
                vel.z = 0.0;
            }
            p.vel_inv_mass[0] = vel.x;
            p.vel_inv_mass[1] = vel.y;
            p.vel_inv_mass[2] = vel.z;
        });

        // Apply thermostat when integrator is not Minimize or BAOAB Langevin
        if integrator == IntegratorMode::VelocityVerlet {
            match thermostat {
                ThermostatMode::None => {}
                ThermostatMode::Berendsen => {
                    if target_strength > 0.0 {
                        let sum_v2: f64 = self
                            .particles
                            .par_iter()
                            .map(|p| {
                                (p.vel_inv_mass[0] * p.vel_inv_mass[0]
                                    + p.vel_inv_mass[1] * p.vel_inv_mass[1]
                                    + p.vel_inv_mass[2] * p.vel_inv_mass[2])
                                    as f64
                            })
                            .sum();
                        let avg_v2 = (sum_v2 as f32) / n_particles.max(1.0);
                        let factor = (1.0
                            + (dt * target_strength) * (target_v2 / avg_v2.max(0.1) - 1.0))
                            .max(0.01)
                            .sqrt();
                        self.particles.par_iter_mut().for_each(|p| {
                            p.vel_inv_mass[0] *= factor;
                            p.vel_inv_mass[1] *= factor;
                            if is_3d {
                                p.vel_inv_mass[2] *= factor;
                            }
                        });
                    }
                }
                ThermostatMode::Langevin => {
                    self.particles.par_iter_mut().for_each(|p| {
                        let inv_mass = p.vel_inv_mass[3];
                        let noise = box_muller_3d(hash_u64(
                            seed_num
                                ^ (step_num.wrapping_mul(0x517c_c1b7_2722_0a95))
                                ^ (p.meta[1] as u64),
                        ));
                        let mut vel =
                            Vec3::new(p.vel_inv_mass[0], p.vel_inv_mass[1], p.vel_inv_mass[2]);
                        vel = vel * c1 + noise * (sigma_ou_unit * inv_mass.sqrt());
                        if !is_3d {
                            vel.z = 0.0;
                        }
                        p.vel_inv_mass[0] = vel.x;
                        p.vel_inv_mass[1] = vel.y;
                        p.vel_inv_mass[2] = vel.z;
                    });
                }
                ThermostatMode::NoseHoover => {
                    let sum_ke: f64 = self
                        .particles
                        .par_iter()
                        .map(|p| {
                            let v2 = (p.vel_inv_mass[0] * p.vel_inv_mass[0]
                                + p.vel_inv_mass[1] * p.vel_inv_mass[1]
                                + p.vel_inv_mass[2] * p.vel_inv_mass[2])
                                as f64;
                            0.5 * v2 / (p.vel_inv_mass[3].max(1e-6) as f64)
                        })
                        .sum();
                    let dof = dof_per_particle * n_particles.max(1.0);
                    let q = (dof * target_kt.max(0.05)) * 10.0;
                    let dxi = (2.0 * (sum_ke as f32) - dof * target_kt) / q.max(1.0);
                    self.nose_hoover_xi = (self.nose_hoover_xi + dt * dxi).clamp(-10.0, 10.0);
                    let scale = (-self.nose_hoover_xi * dt).clamp(-0.5, 0.5).exp();
                    self.particles.par_iter_mut().for_each(|p| {
                        p.vel_inv_mass[0] *= scale;
                        p.vel_inv_mass[1] *= scale;
                        if is_3d {
                            p.vel_inv_mass[2] *= scale;
                        }
                    });
                }
            }
        }

        // Clamp velocity magnitude
        self.particles.par_iter_mut().for_each(|p| {
            let v = Vec3::new(p.vel_inv_mass[0], p.vel_inv_mass[1], p.vel_inv_mass[2]);
            let len2 = v.length_squared();
            if len2 > max_v * max_v {
                let vc = v * (max_v / len2.sqrt());
                p.vel_inv_mass[0] = vc.x;
                p.vel_inv_mass[1] = vc.y;
                p.vel_inv_mass[2] = vc.z;
            }
        });

        self.step = self.step.saturating_add(1);
        self.sim_time += dt as f64;

        // Spontaneous conversions and proximity pair reactions
        let conv_rate = cfg.simulation.conversion_rate;
        if conv_rate > 0 && self.step.is_multiple_of(conv_rate as u64) {
            self.apply_reactions();
        }
    }

    fn compute_local_counts(&mut self) {
        let cfg = &self.effective_config;
        if !cfg.requires_local_count() {
            return;
        }
        let is_3d = cfg.simulation.three_dimensions;
        let is_pbc = cfg.simulation.boundary == BoundaryMode::Periodic;
        let box_arr = cfg.simulation.size.as_array(is_3d);
        let cutoff_r = cfg.simulation.cutoff_r;
        let cutoff_d = cfg.simulation.cutoff_d;
        let particles = &self.particles;
        let grid = &self.grid;

        self.aux.par_iter_mut().enumerate().for_each(|(i, a)| {
            let pos_i = Vec3::new(
                particles[i].pos_radius[0],
                particles[i].pos_radius[1],
                particles[i].pos_radius[2],
            );
            let c = grid.cell_coords(particles[i].pos_radius, is_3d, is_pbc);
            let ox = grid.neighbor_offsets(0, is_pbc);
            let oy = grid.neighbor_offsets(1, is_pbc);
            let oz = if is_3d {
                grid.neighbor_offsets(2, is_pbc)
            } else {
                0..=0
            };
            let mut lc = 0.0f32;
            for dx in ox.clone() {
                for dy in oy.clone() {
                    for dz in oz.clone() {
                        if let Some(nc) = grid.resolve_neighbor_cell(c, [dx, dy, dz], is_3d, is_pbc)
                        {
                            let start = grid.cell_starts[nc] as usize;
                            let end = grid.cell_ends[nc] as usize;
                            for (j, p_j) in particles.iter().enumerate().take(end).skip(start) {
                                if j == i {
                                    continue;
                                }
                                let pos_j = Vec3::new(
                                    p_j.pos_radius[0],
                                    p_j.pos_radius[1],
                                    p_j.pos_radius[2],
                                );
                                let dr = min_image_vec(pos_i, pos_j, box_arr, is_3d, is_pbc);
                                let r2 = dr.length_squared();
                                if r2 < 1e-10 {
                                    continue;
                                }
                                lc += tersoff_cutoff(r2.sqrt(), cutoff_r, cutoff_d).0;
                            }
                        }
                    }
                }
            }
            a.unwrapped_local[3] = lc;
        });
    }

    fn compute_all_forces(&mut self) -> f32 {
        if self.particles.is_empty() {
            return 0.0;
        }

        let cfg = &self.effective_config;
        let is_3d = cfg.simulation.three_dimensions;
        let is_pbc = cfg.simulation.boundary == BoundaryMode::Periodic;
        let is_soft_wall = cfg.simulation.boundary == BoundaryMode::SoftWall;
        let box_arr = cfg.simulation.size.as_array(is_3d);
        let max_force = cfg.simulation.max_force.max(1e-3);
        let wall_sigma = cfg.simulation.wall_sigma;
        let wall_epsilon = cfg.simulation.wall_epsilon;
        let has_sw = cfg.has_stillinger_weber();
        let n_species = self.species_gpu.len();
        let n = self.particles.len();

        let finalize_force = |pos_i: Vec3, mut net_force: Vec3, mut pe_i: f32| -> (Vec3, f32) {
            if is_soft_wall {
                let extra = 0.1f32;
                let (vx0, fx0) = wca(pos_i.x + extra, wall_sigma, wall_epsilon);
                let (vx1, fx1) = wca((box_arr[0] - pos_i.x) + extra, wall_sigma, wall_epsilon);
                net_force.x += fx0 - fx1;
                pe_i += vx0 + vx1;

                let (vy0, fy0) = wca(pos_i.y + extra, wall_sigma, wall_epsilon);
                let (vy1, fy1) = wca((box_arr[1] - pos_i.y) + extra, wall_sigma, wall_epsilon);
                net_force.y += fy0 - fy1;
                pe_i += vy0 + vy1;

                if is_3d {
                    let (vz0, fz0) = wca(pos_i.z + extra, wall_sigma, wall_epsilon);
                    let (vz1, fz1) = wca((box_arr[2] - pos_i.z) + extra, wall_sigma, wall_epsilon);
                    net_force.z += fz0 - fz1;
                    pe_i += vz0 + vz1;
                }
            }

            if !is_3d {
                net_force.z = 0.0;
            }
            let f_len2 = net_force.length_squared();
            if f_len2 > max_force * max_force {
                net_force *= max_force / f_len2.sqrt();
            }
            (net_force, pe_i)
        };

        if !has_sw {
            if self.force_scratch.len() != n {
                self.force_scratch.resize(n, [0.0; 4]);
            }

            let particles = &self.particles;
            let aux = &self.aux;
            let species_gpu = &self.species_gpu;
            let pair_table = &self.pair_table;
            let grid = &self.grid;

            let total_virial: f64 = self
                .force_scratch
                .par_iter_mut()
                .enumerate()
                .map(|(i, force_out)| {
                    let p_i = &particles[i];
                    let pos_i = Vec3::new(p_i.pos_radius[0], p_i.pos_radius[1], p_i.pos_radius[2]);
                    let vel_i = Vec3::new(
                        p_i.vel_inv_mass[0],
                        p_i.vel_inv_mass[1],
                        p_i.vel_inv_mass[2],
                    );
                    let type_i = p_i.meta[0] as usize;
                    let lc_i = aux[i].unwrapped_local[3];

                    let mut net_force = Vec3::ZERO;
                    let mut pe_i = 0.0f32;
                    let mut virial_i = 0.0f32;

                    // Individual forces
                    if let Some(sp) = species_gpu.get(type_i) {
                        let (pe_ind, f_ind) = eval_individual_forces(sp, pos_i, vel_i, is_3d);
                        pe_i += pe_ind;
                        net_force += f_ind;
                    }

                    // Pairwise forces over 3^d neighborhood
                    let c = grid.cell_coords(p_i.pos_radius, is_3d, is_pbc);
                    let ox = grid.neighbor_offsets(0, is_pbc);
                    let oy = grid.neighbor_offsets(1, is_pbc);
                    let oz = if is_3d {
                        grid.neighbor_offsets(2, is_pbc)
                    } else {
                        0..=0
                    };

                    for dx in ox.clone() {
                        for dy in oy.clone() {
                            for dz in oz.clone() {
                                if let Some(nc) =
                                    grid.resolve_neighbor_cell(c, [dx, dy, dz], is_3d, is_pbc)
                                {
                                    let start = grid.cell_starts[nc] as usize;
                                    let end = grid.cell_ends[nc] as usize;
                                    for (j, p_j) in
                                        particles.iter().enumerate().take(end).skip(start)
                                    {
                                        if j == i {
                                            continue;
                                        }
                                        let pos_j = Vec3::new(
                                            p_j.pos_radius[0],
                                            p_j.pos_radius[1],
                                            p_j.pos_radius[2],
                                        );
                                        let dr =
                                            min_image_vec(pos_i, pos_j, box_arr, is_3d, is_pbc);
                                        let r2 = dr.length_squared();
                                        if r2 < 1e-10 {
                                            continue;
                                        }
                                        let r = r2.sqrt();
                                        let type_j = p_j.meta[0] as usize;
                                        let pair_idx = type_i * n_species + type_j;
                                        if let Some(entry) = pair_table.get(pair_idx) {
                                            let (v_pair, f_scalar) =
                                                eval_pairwise_entry(entry, r, lc_i, max_force);
                                            if f_scalar != 0.0 || v_pair != 0.0 {
                                                net_force += (dr / r) * f_scalar;
                                                pe_i += 0.5 * v_pair;
                                                virial_i += 0.5 * r * f_scalar;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    let (net_force, pe_i) = finalize_force(pos_i, net_force, pe_i);
                    *force_out = [net_force.x, net_force.y, net_force.z, pe_i];
                    virial_i as f64
                })
                .sum();

            self.particles
                .par_iter_mut()
                .zip(self.force_scratch.par_iter())
                .for_each(|(p, &force_pot)| {
                    p.force_pot = force_pot;
                });

            return total_virial as f32;
        }

        // Single-pass 3-body Stillinger-Weber with persistent per-chunk workspaces (zero steady-state allocs).
        let num_chunks = rayon::current_num_threads()
            .clamp(1, MAX_HISTOGRAM_CHUNKS)
            .min(n);
        let chunk_size = n.div_ceil(num_chunks);
        let actual_chunks = n.div_ceil(chunk_size);

        while self.sw_scratch.len() < actual_chunks {
            self.sw_scratch.push(SwChunkScratch::new(n));
        }
        for scratch in &mut self.sw_scratch[..actual_chunks] {
            scratch.ensure_len(n);
        }

        let particles = &self.particles;
        let aux = &self.aux;
        let species_gpu = &self.species_gpu;
        let pair_table = &self.pair_table;
        let grid = &self.grid;

        let total_virial: f64 = self.sw_scratch[..actual_chunks]
            .par_iter_mut()
            .enumerate()
            .map(|(chunk_idx, scratch)| {
                scratch.forces.fill(Vec3::ZERO);
                scratch.pe.fill(0.0);
                let mut chunk_virial = 0.0f64;

                let start_i = chunk_idx * chunk_size;
                let end_i = (start_i + chunk_size).min(n);

                for i in start_i..end_i {
                    let p_i = &particles[i];
                    let pos_i = Vec3::new(p_i.pos_radius[0], p_i.pos_radius[1], p_i.pos_radius[2]);
                    let vel_i = Vec3::new(
                        p_i.vel_inv_mass[0],
                        p_i.vel_inv_mass[1],
                        p_i.vel_inv_mass[2],
                    );
                    let type_i = p_i.meta[0] as usize;
                    let lc_i = aux[i].unwrapped_local[3];

                    let mut net_force_i = Vec3::ZERO;
                    let mut pe_i = 0.0f32;
                    let mut virial_i = 0.0f32;

                    // Individual forces
                    if let Some(sp) = species_gpu.get(type_i) {
                        let (pe_ind, f_ind) = eval_individual_forces(sp, pos_i, vel_i, is_3d);
                        pe_i += pe_ind;
                        net_force_i += f_ind;
                    }

                    scratch.neighbors.clear();

                    // Pairwise forces and SW neighbor precomputation over 3^d neighborhood
                    let c = grid.cell_coords(p_i.pos_radius, is_3d, is_pbc);
                    let ox = grid.neighbor_offsets(0, is_pbc);
                    let oy = grid.neighbor_offsets(1, is_pbc);
                    let oz = if is_3d {
                        grid.neighbor_offsets(2, is_pbc)
                    } else {
                        0..=0
                    };

                    for dx in ox.clone() {
                        for dy in oy.clone() {
                            for dz in oz.clone() {
                                if let Some(nc) =
                                    grid.resolve_neighbor_cell(c, [dx, dy, dz], is_3d, is_pbc)
                                {
                                    let start = grid.cell_starts[nc] as usize;
                                    let end = grid.cell_ends[nc] as usize;
                                    for (j, p_j) in
                                        particles.iter().enumerate().take(end).skip(start)
                                    {
                                        if j == i {
                                            continue;
                                        }
                                        let pos_j = Vec3::new(
                                            p_j.pos_radius[0],
                                            p_j.pos_radius[1],
                                            p_j.pos_radius[2],
                                        );
                                        let dr =
                                            min_image_vec(pos_i, pos_j, box_arr, is_3d, is_pbc);
                                        let r2 = dr.length_squared();
                                        if r2 < 1e-10 {
                                            continue;
                                        }
                                        let r = r2.sqrt();
                                        let type_j = p_j.meta[0] as usize;
                                        let pair_idx = type_i * n_species + type_j;
                                        if let Some(entry) = pair_table.get(pair_idx) {
                                            let (v_pair, f_scalar) =
                                                eval_pairwise_entry(entry, r, lc_i, max_force);
                                            if f_scalar != 0.0 || v_pair != 0.0 {
                                                net_force_i += (dr / r) * f_scalar;
                                                pe_i += 0.5 * v_pair;
                                                virial_i += 0.5 * r * f_scalar;
                                            }
                                            if (entry.meta[0]
                                                & crate::gpu_types::PAIR_STILLINGER_WEBER)
                                                != 0
                                            {
                                                let u = -dr;
                                                if let Some(pre) = SwPrecomputedPair::new(
                                                    u,
                                                    r,
                                                    entry.sw_two[1],
                                                    entry.sw_two[2],
                                                    entry.sw_angle[0],
                                                ) {
                                                    scratch.neighbors.push(SwNeighbor {
                                                        idx: j,
                                                        u,
                                                        pre,
                                                        epsilon: entry.sw_two[0],
                                                        lambda: entry.sw_three[3],
                                                        cos_theta0: entry.sw_angle[1],
                                                    });
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Single-pass 3-body Stillinger-Weber: evaluate each physical triplet once at apex i
                    let n_nb = scratch.neighbors.len();
                    for a in 0..n_nb {
                        let na = scratch.neighbors[a];
                        for b in (a + 1)..n_nb {
                            let nb = scratch.neighbors[b];
                            let (v3, f_center, f_arm_a, f_arm_b) =
                                stillinger_weber_three_body_precomputed(
                                    &na.pre,
                                    &nb.pre,
                                    na.epsilon,
                                    na.lambda,
                                    na.cos_theta0,
                                );
                            let pe_share = v3 / 3.0;
                            net_force_i += f_center;
                            pe_i += pe_share;
                            scratch.forces[na.idx] += f_arm_a;
                            scratch.pe[na.idx] += pe_share;
                            scratch.forces[nb.idx] += f_arm_b;
                            scratch.pe[nb.idx] += pe_share;
                            virial_i += na.u.dot(f_arm_a) + nb.u.dot(f_arm_b);
                        }
                    }

                    scratch.forces[i] += net_force_i;
                    scratch.pe[i] += pe_i;
                    chunk_virial += virial_i as f64;
                }

                chunk_virial
            })
            .sum();

        let sw_scratch = &self.sw_scratch[..actual_chunks];
        self.particles
            .par_iter_mut()
            .enumerate()
            .for_each(|(i, p)| {
                let mut net_force = Vec3::ZERO;
                let mut pe_i = 0.0f32;
                for scratch in sw_scratch {
                    net_force += scratch.forces[i];
                    pe_i += scratch.pe[i];
                }
                let pos_i = Vec3::new(p.pos_radius[0], p.pos_radius[1], p.pos_radius[2]);
                let (f, pe) = finalize_force(pos_i, net_force, pe_i);
                p.force_pot = [f.x, f.y, f.z, pe];
            });

        total_virial as f32
    }

    fn apply_reactions(&mut self) {
        let cfg = &self.effective_config;
        let n = self.particles.len();
        let is_3d = cfg.simulation.three_dimensions;
        let is_pbc = cfg.simulation.boundary == BoundaryMode::Periodic;
        let box_arr = cfg.simulation.size.as_array(is_3d);
        let grid = &self.grid;
        let species_gpu = &self.species_gpu;

        // 1. Pair proximity reactions (atomic claim semantics via `claimed`)
        if !self.reactions_gpu.is_empty() {
            let mut claimed = vec![false; n];
            let mut rng = ChaCha8Rng::seed_from_u64(
                self.seed ^ (self.step.wrapping_mul(0x9e37_79b9_7f4a_7c15)),
            );

            for i in 0..n {
                if claimed[i] {
                    continue;
                }
                let p_i = self.particles[i];
                let pos_i = Vec3::new(p_i.pos_radius[0], p_i.pos_radius[1], p_i.pos_radius[2]);
                let vel_i = Vec3::new(
                    p_i.vel_inv_mass[0],
                    p_i.vel_inv_mass[1],
                    p_i.vel_inv_mass[2],
                );
                let ti = p_i.meta[0];
                let c = grid.cell_coords(p_i.pos_radius, is_3d, is_pbc);
                let ox = grid.neighbor_offsets(0, is_pbc);
                let oy = grid.neighbor_offsets(1, is_pbc);
                let oz = if is_3d {
                    grid.neighbor_offsets(2, is_pbc)
                } else {
                    0..=0
                };

                'rxn_search: for dx in ox.clone() {
                    for dy in oy.clone() {
                        for dz in oz.clone() {
                            if let Some(nc) =
                                grid.resolve_neighbor_cell(c, [dx, dy, dz], is_3d, is_pbc)
                            {
                                let start = grid.cell_starts[nc] as usize;
                                let end = grid.cell_ends[nc] as usize;
                                for j in start..end {
                                    if j <= i || claimed[j] {
                                        continue;
                                    }
                                    let p_j = self.particles[j];
                                    let tj = p_j.meta[0];
                                    let pos_j = Vec3::new(
                                        p_j.pos_radius[0],
                                        p_j.pos_radius[1],
                                        p_j.pos_radius[2],
                                    );
                                    let dr = min_image_vec(pos_i, pos_j, box_arr, is_3d, is_pbc);
                                    let r = dr.length();

                                    for rxn in &self.reactions_gpu {
                                        let forward = rxn.types[0] == ti && rxn.types[1] == tj;
                                        let swapped = rxn.types[1] == ti && rxn.types[0] == tj;
                                        if (!forward && !swapped) || r > rxn.params[0] {
                                            continue;
                                        }
                                        if rxn.params[2] > 0.0 {
                                            let vel_j = Vec3::new(
                                                p_j.vel_inv_mass[0],
                                                p_j.vel_inv_mass[1],
                                                p_j.vel_inv_mass[2],
                                            );
                                            let ke_rel = 0.25 * (vel_i - vel_j).length_squared();
                                            if ke_rel < rxn.params[2] {
                                                continue;
                                            }
                                        }
                                        if rng.gen::<f32>() <= rxn.params[1] {
                                            let (new_ti, new_tj) = if forward {
                                                (rxn.types[2], rxn.types[3])
                                            } else {
                                                (rxn.types[3], rxn.types[2])
                                            };
                                            claimed[i] = true;
                                            claimed[j] = true;
                                            set_particle_species(
                                                &mut self.particles,
                                                species_gpu,
                                                i,
                                                new_ti,
                                            );
                                            set_particle_species(
                                                &mut self.particles,
                                                species_gpu,
                                                j,
                                                new_tj,
                                            );
                                            break 'rxn_search;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2. Spontaneous per-species `convertTo`
        let step_num = self.step;
        let seed_num = self.seed;
        for i in 0..n {
            let ti = self.particles[i].meta[0] as usize;
            if let Some(sp) = species_gpu.get(ti) {
                let target = sp.convert_meta[0];
                let chance = sp.convert_params[0];
                if target >= 0 && chance > 0.0 {
                    let h = hash_u64(
                        seed_num
                            ^ (step_num.wrapping_mul(0x243f_6a88_85a3_08d3))
                            ^ (self.particles[i].meta[1] as u64),
                    );
                    let u = ((h >> 11) as f64) * (1.0 / (1u64 << 53) as f64);
                    if (u as f32) < chance {
                        set_particle_species(&mut self.particles, species_gpu, i, target as u32);
                    }
                }
            }
        }
    }

    pub fn stats(&self) -> GpuStatsOut {
        let mut sum_v2 = 0.0f64;
        let mut sum_ke = 0.0f64;
        let mut sum_pe = 0.0f64;
        for p in &self.particles {
            let v2 = (p.vel_inv_mass[0] * p.vel_inv_mass[0]
                + p.vel_inv_mass[1] * p.vel_inv_mass[1]
                + p.vel_inv_mass[2] * p.vel_inv_mass[2]) as f64;
            let inv_m = p.vel_inv_mass[3].max(1e-6) as f64;
            let mass = 1.0 / inv_m;
            sum_v2 += v2;
            sum_ke += 0.5 * mass * v2;
            sum_pe += p.force_pot[3] as f64;
        }
        GpuStatsOut {
            sum_v2: sum_v2 as f32,
            sum_ke: sum_ke as f32,
            sum_pe: sum_pe as f32,
            sum_virial: self.last_virial,
        }
    }

    pub fn snapshot(&self) -> ParticleSnapshot {
        let cfg = &self.effective_config;
        let is_3d = cfg.simulation.three_dimensions;
        let box_size = cfg.simulation.size.as_array(is_3d);
        let n = self.particles.len();
        let mut positions = Vec::with_capacity(n);
        let mut velocities = Vec::with_capacity(n);
        let mut forces = Vec::with_capacity(n);
        let mut potential_energies = Vec::with_capacity(n);
        let mut unwrapped_positions = Vec::with_capacity(n);
        let mut types = Vec::with_capacity(n);
        let mut orig_ids = Vec::with_capacity(n);
        let mut local_counts = Vec::with_capacity(n);
        let mut cluster_ids = Vec::with_capacity(n);
        let mut any_cluster = false;

        for (p, a) in self.particles.iter().zip(self.aux.iter()) {
            positions.push([p.pos_radius[0], p.pos_radius[1], p.pos_radius[2]]);
            velocities.push([p.vel_inv_mass[0], p.vel_inv_mass[1], p.vel_inv_mass[2]]);
            forces.push([p.force_pot[0], p.force_pot[1], p.force_pot[2]]);
            potential_energies.push(p.force_pot[3]);
            unwrapped_positions.push([
                a.unwrapped_local[0],
                a.unwrapped_local[1],
                a.unwrapped_local[2],
            ]);
            types.push(p.meta[0]);
            orig_ids.push(p.meta[1]);
            local_counts.push(a.unwrapped_local[3]);
            if p.meta[2] != u32::MAX {
                any_cluster = true;
            }
            cluster_ids.push(p.meta[2]);
        }

        ParticleSnapshot {
            positions,
            velocities,
            forces,
            potential_energies,
            unwrapped_positions,
            types,
            orig_ids,
            local_counts,
            cluster_ids: if any_cluster { Some(cluster_ids) } else { None },
            step: self.step,
            sim_time: self.sim_time,
            box_size,
            is_3d,
            boundary: cfg.simulation.boundary,
            species_names: cfg.species_names(),
            species_masses: cfg.particles.iter().map(|s| s.def.mass).collect(),
            species_radii: cfg.particles.iter().map(|s| s.def.radius).collect(),
        }
    }
}

#[inline]
fn set_particle_species(
    particles: &mut [ParticleGpu],
    species_gpu: &[SpeciesGpu],
    idx: usize,
    new_type: u32,
) {
    if let Some(sp) = species_gpu.get(new_type as usize) {
        particles[idx].meta[0] = new_type;
        particles[idx].pos_radius[3] = sp.phys[0];
        particles[idx].vel_inv_mass[3] = sp.phys[2];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yaml_compat::parse_yaml_config;

    #[test]
    fn parallel_spatial_grid_matches_serial_order_exactly() {
        for (is_3d, boundary) in [
            (false, "periodic"),
            (false, "reflect"),
            (false, "softWall"),
            (true, "periodic"),
            (true, "reflect"),
            (true, "softWall"),
        ] {
            let yaml = format!(
                r#"
simulation:
  count: 513
  minGridSize: 8.0
  dT: 0.005
  threeDimensions: {is_3d}
  boundary: {boundary}
  size: {{ width: 64, height: 64, depth: 64 }}
particles:
  A: {{ color: "ff0000", radius: 1.0, distribution: 1 }}
interactions: {{}}
"#
            );
            let cfg = parse_yaml_config(&yaml).expect("valid config");
            let init = init_particles(&cfg, 12345);

            let mut p_serial = init.particles.clone();
            let mut a_serial = init.aux.clone();
            let mut grid_serial = SpatialGrid::new();
            grid_serial.rebuild_with_threshold(&mut p_serial, &mut a_serial, &cfg, usize::MAX);

            let mut p_par = init.particles.clone();
            let mut a_par = init.aux.clone();
            let mut grid_par = SpatialGrid::new();
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(4)
                .build()
                .expect("rayon pool");
            pool.install(|| {
                grid_par.rebuild_with_threshold(&mut p_par, &mut a_par, &cfg, 0);
            });

            assert_eq!(grid_serial.cell_starts, grid_par.cell_starts);
            assert_eq!(grid_serial.cell_ends, grid_par.cell_ends);
            assert_eq!(p_serial.len(), p_par.len());
            for (ps, pp) in p_serial.iter().zip(p_par.iter()) {
                assert_eq!(bytemuck::bytes_of(ps), bytemuck::bytes_of(pp));
            }
            for (as_, ap) in a_serial.iter().zip(a_par.iter()) {
                assert_eq!(bytemuck::bytes_of(as_), bytemuck::bytes_of(ap));
            }
        }
    }
}
