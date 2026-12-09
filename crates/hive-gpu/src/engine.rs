use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, TryRecvError};
use std::sync::Arc;

use anyhow::{bail, Context};
use hive_core::{
    init_particles, AuxParticleGpu, GpuStatsOut, IntegratorMode, PairInteractionGpu, ParticleGpu,
    ParticleSnapshot, ReactionRuleGpu, RuntimeOverrides, SimUniformsGpu, SimulationConfig,
    SpeciesGpu, ThermostatMode,
};
use pollster::block_on;

use crate::compute::{ComputePipelines, GpuBuffers, BATCH_UNIFORM_SLOTS, STATS_READBACK_SLOTS};
use crate::limits::GpuLimitsValidator;
use crate::types::{
    BrushState, ColorMode, ThermoStateGpu, VisualOptions, VisualUniformsGpu, MAX_GPU_BONDS,
};

static NEXT_SIM_ID: AtomicU64 = AtomicU64::new(1);

/// Internal abstraction over a mapped readback buffer so RAII unmapping can be shared
/// across `wgpu::Buffer` call sites and unit-tested against simulated `get_mapped_range()` errors.
pub(crate) trait ReadbackBufferOps {
    fn read_mapped_range<T>(&self, f: impl FnOnce(&[u8]) -> anyhow::Result<T>)
        -> anyhow::Result<T>;
    fn unmap_buffer(&self);
}

impl ReadbackBufferOps for wgpu::Buffer {
    fn read_mapped_range<T>(
        &self,
        f: impl FnOnce(&[u8]) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let view = self
            .slice(..)
            .get_mapped_range()
            .context("Failed to map GPU readback buffer range")?;
        f(&view)
    }

    fn unmap_buffer(&self) {
        self.unmap();
    }
}

/// RAII guard that guarantees `unmap()` is invoked on every exit path once a readback buffer
/// has been mapped, including `get_mapped_range()` failures or early `?` returns.
pub(crate) struct MappedBufferGuard<'a, B: ReadbackBufferOps + ?Sized> {
    buffer: &'a B,
}

impl<'a, B: ReadbackBufferOps + ?Sized> MappedBufferGuard<'a, B> {
    pub(crate) fn new(buffer: &'a B) -> Self {
        Self { buffer }
    }

    pub(crate) fn read<T>(&self, f: impl FnOnce(&[u8]) -> anyhow::Result<T>) -> anyhow::Result<T> {
        self.buffer.read_mapped_range(f)
    }
}

impl<B: ReadbackBufferOps + ?Sized> Drop for MappedBufferGuard<'_, B> {
    fn drop(&mut self) {
        self.buffer.unmap_buffer();
    }
}

fn decode_mapped_stats<B: ReadbackBufferOps + ?Sized>(buffer: &B) -> anyhow::Result<GpuStatsOut> {
    let guard = MappedBufferGuard::new(buffer);
    let sz = std::mem::size_of::<GpuStatsOut>();
    guard.read(|data| {
        if data.len() < sz {
            bail!(
                "GPU stats readback buffer truncated: got {} bytes, expected at least {sz}",
                data.len()
            );
        }
        Ok(*bytemuck::from_bytes(&data[..sz]))
    })
}

enum StatsRingSlot {
    Idle,
    Pending {
        rx: mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
        step: u64,
    },
}

struct PendingSnapshotReadback {
    particles_staging: wgpu::Buffer,
    aux_staging: wgpu::Buffer,
    particles_rx: mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    aux_rx: mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    particles_ready: bool,
    aux_ready: bool,
    step_count: u64,
    sim_time: f64,
    buffer_generation: u64,
}

/// High-throughput WebGPU/wgpu particle molecular dynamics simulation engine.
pub struct GpuSimulation {
    id: u64,
    buffer_generation: u64,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    adapter_name: String,

    base_config: SimulationConfig,
    effective_config: SimulationConfig,
    overrides: RuntimeOverrides,
    brush: BrushState,

    pipelines: ComputePipelines,
    pub(crate) buffers: GpuBuffers,
    stats_ring_states: [StatsRingSlot; STATS_READBACK_SLOTS],
    stats_ring_next: usize,
    pending_snapshot: Option<PendingSnapshotReadback>,

    particle_count: u32,
    next_orig_id: u32,
    has_convert_to: bool,
    step_count: u64,
    sim_time: f64,
    rng_seed: u32,
    grid_dirty: bool,
    local_count_fresh: bool,
}

impl GpuSimulation {
    /// Creates a `GpuSimulation` sharing an existing `wgpu::Device` and `wgpu::Queue` (e.g. from `eframe`).
    pub fn new_with_device(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        config: &SimulationConfig,
        seed: u64,
    ) -> anyhow::Result<Self> {
        let mut pipelines = ComputePipelines::new(&device)?;
        let effective_config = config.clone();
        let (_, grid_cells) = effective_config.effective_grid();
        let total_cells = grid_cells[0]
            .saturating_mul(grid_cells[1])
            .saturating_mul(grid_cells[2]);

        let species_data = effective_config.to_gpu_species();
        let pair_data = effective_config.to_gpu_pair_table();
        let rxn_data = effective_config.to_gpu_reactions();

        let validator = GpuLimitsValidator::from_device(&device);
        validator.validate_simulation_workload(
            effective_config.simulation.count as usize,
            species_data.len(),
            rxn_data.len(),
            total_cells,
        )?;

        let init = init_particles(&effective_config, seed);
        let particle_count =
            u32::try_from(init.particles.len()).context("Particle count exceeds u32::MAX")?;

        let buffers = GpuBuffers::allocate(
            &device,
            &queue,
            &mut pipelines,
            init.particles.len(),
            species_data.len(),
            rxn_data.len(),
            total_cells,
        )?;

        let has_convert_to = effective_config
            .particles
            .iter()
            .any(|p| p.def.convert_to.is_some());

        let mut sim = Self {
            id: NEXT_SIM_ID.fetch_add(1, Ordering::Relaxed),
            buffer_generation: 1,
            device,
            queue,
            adapter_name: "shared-wgpu-device".to_string(),
            base_config: config.clone(),
            effective_config,
            overrides: RuntimeOverrides::default(),
            brush: BrushState::default(),
            pipelines,
            buffers,
            stats_ring_states: [StatsRingSlot::Idle, StatsRingSlot::Idle],
            stats_ring_next: 0,
            pending_snapshot: None,
            particle_count,
            next_orig_id: particle_count,
            has_convert_to,
            step_count: 0,
            sim_time: 0.0,
            rng_seed: (seed as u32) ^ ((seed >> 32) as u32) ^ 0x9e3779b9,
            grid_dirty: true,
            local_count_fresh: false,
        };

        sim.upload_initial_buffers(
            &init.particles,
            &init.aux,
            &species_data,
            &pair_data,
            &rxn_data,
        );
        sim.initialize_forces();
        Ok(sim)
    }

    /// Creates a standalone headless `GpuSimulation` selecting the best high-performance GPU adapter.
    pub fn new_headless(config: &SimulationConfig, seed: u64) -> anyhow::Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .context("No suitable GPU adapter found for hive-gpu")?;

        let adapter_name = adapter.get_info().name;
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("hive_gpu_headless_device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            experimental_features: Default::default(),
            memory_hints: Default::default(),
            trace: Default::default(),
        }))
        .context("Failed to create headless wgpu device")?;

        let mut sim = Self::new_with_device(Arc::new(device), Arc::new(queue), config, seed)?;
        sim.adapter_name = adapter_name;
        Ok(sim)
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn buffer_generation(&self) -> u64 {
        self.buffer_generation
    }

    pub fn device(&self) -> &Arc<wgpu::Device> {
        &self.device
    }

    pub fn queue(&self) -> &Arc<wgpu::Queue> {
        &self.queue
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    pub fn config(&self) -> &SimulationConfig {
        &self.effective_config
    }

    pub fn base_config(&self) -> &SimulationConfig {
        &self.base_config
    }

    pub fn step_count(&self) -> u64 {
        self.step_count
    }

    pub fn sim_time(&self) -> f64 {
        self.sim_time
    }

    pub fn particle_count(&self) -> u32 {
        self.particle_count
    }

    fn upload_initial_buffers(
        &self,
        particles: &[ParticleGpu],
        aux: &[AuxParticleGpu],
        species: &[SpeciesGpu],
        pair_table: &[PairInteractionGpu],
        reactions: &[ReactionRuleGpu],
    ) {
        if !particles.is_empty() {
            self.queue.write_buffer(
                &self.buffers.particles_a,
                0,
                bytemuck::cast_slice(particles),
            );
            self.queue
                .write_buffer(&self.buffers.aux_a, 0, bytemuck::cast_slice(aux));
        }
        if !species.is_empty() {
            self.queue
                .write_buffer(&self.buffers.species, 0, bytemuck::cast_slice(species));
        }
        if !pair_table.is_empty() {
            self.queue.write_buffer(
                &self.buffers.pair_table,
                0,
                bytemuck::cast_slice(pair_table),
            );
        }
        if !reactions.is_empty() {
            self.queue
                .write_buffer(&self.buffers.reactions, 0, bytemuck::cast_slice(reactions));
        }
        self.queue.write_buffer(
            &self.buffers.thermo_state,
            0,
            bytemuck::bytes_of(&ThermoStateGpu::default()),
        );
        self.queue.write_buffer(
            &self.buffers.stats_out,
            0,
            bytemuck::bytes_of(&GpuStatsOut::default()),
        );
        let u0 = self.build_step_uniforms(0);
        self.queue
            .write_buffer(&self.buffers.uniform_static, 0, bytemuck::bytes_of(&u0));
        self.queue
            .write_buffer(&self.buffers.uniform_ring, 0, bytemuck::bytes_of(&u0));
    }

    fn build_step_uniforms(&self, step_idx: u64) -> SimUniformsGpu {
        let mut u = self
            .effective_config
            .to_gpu_uniforms(step_idx, self.rng_seed);
        u.counts[0] = self.particle_count;
        if let Some((v2, strength, _, _)) = self.effective_config.anneal_target_at_step(step_idx) {
            let v2_overridden = self.overrides.sim.target_velocity.is_some()
                || self
                    .overrides
                    .params
                    .contains_key("simulation.targetVelocity");
            let str_overridden = self.overrides.sim.target_velocity_strength.is_some()
                || self
                    .overrides
                    .params
                    .contains_key("simulation.targetVelocityStrength");
            if !v2_overridden {
                u.thermo_params[0] = v2;
            }
            if !str_overridden {
                u.thermo_params[1] = strength;
            }
        }
        u.flags[0] = self.brush.mode.as_u32();
        u.brush_pos = [
            self.brush.position[0],
            self.brush.position[1],
            self.brush.position[2],
            self.brush.radius,
        ];
        u.brush_dir = [
            self.brush.direction[0],
            self.brush.direction[1],
            self.brush.direction[2],
            self.brush.strength,
        ];
        u
    }

    fn encode_spatial_hash(&self, encoder: &mut wgpu::CommandEncoder, dyn_offset: u32) {
        let validator = GpuLimitsValidator::from_device(&self.device);
        let cell_wg = match validator.validate_dispatch_1d(
            "spatial_hash_cells",
            self.buffers.total_cells,
            64,
        ) {
            Ok(wg) => wg,
            Err(e) => {
                log::error!("Skipping spatial hash dispatch: {e}");
                return;
            }
        };
        let part_wg =
            match validator.validate_dispatch_1d("spatial_hash_particles", self.particle_count, 64)
            {
                Ok(wg) => wg,
                Err(e) => {
                    log::error!("Skipping spatial hash particle dispatch: {e}");
                    return;
                }
            };
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("spatial_hash_count"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.pipelines.zero_cells);
            cpass.set_bind_group(0, &self.buffers.bg_spatial_hash, &[dyn_offset]);
            cpass.dispatch_workgroups(cell_wg, 1, 1);

            if self.particle_count > 0 {
                cpass.set_pipeline(&self.pipelines.count_cells);
                cpass.dispatch_workgroups(part_wg, 1, 1);
            }
        }

        if let Err(e) = self
            .pipelines
            .prefix_sum
            .encode(encoder, &self.buffers.prefix_sum_dispatch)
        {
            log::error!("Skipping prefix sum dispatch: {e}");
            return;
        }

        if self.particle_count > 0 {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("spatial_hash_scatter"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.pipelines.scatter_particles);
            cpass.set_bind_group(0, &self.buffers.bg_spatial_hash, &[dyn_offset]);
            cpass.dispatch_workgroups(part_wg, 1, 1);
        }
    }

    fn encode_reduce_stats(&self, encoder: &mut wgpu::CommandEncoder, dyn_offset: u32) {
        let validator = GpuLimitsValidator::from_device(&self.device);
        let wg_256 = match validator.validate_dispatch_1d("reduce_stats", self.particle_count, 256)
        {
            Ok(wg) => wg,
            Err(e) => {
                log::error!("Skipping reduce_stats dispatch: {e}");
                return;
            }
        };
        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("reduce_stats"),
            timestamp_writes: None,
        });
        cpass.set_pipeline(&self.pipelines.reduce_particles);
        cpass.set_bind_group(0, &self.buffers.bg_reduce, &[dyn_offset]);
        cpass.dispatch_workgroups(wg_256, 1, 1);

        cpass.set_pipeline(&self.pipelines.reduce_partials);
        cpass.dispatch_workgroups(1, 1, 1);
    }

    fn initialize_forces(&mut self) {
        if self.particle_count == 0 {
            self.queue.write_buffer(
                &self.buffers.stats_out,
                0,
                bytemuck::bytes_of(&GpuStatsOut::default()),
            );
            self.grid_dirty = false;
            return;
        }
        let u0 = self.build_step_uniforms(self.step_count);
        self.queue
            .write_buffer(&self.buffers.uniform_ring, 0, bytemuck::bytes_of(&u0));
        self.queue
            .write_buffer(&self.buffers.uniform_static, 0, bytemuck::bytes_of(&u0));

        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.encode_spatial_hash(&mut encoder, 0);

        let validator = GpuLimitsValidator::from_device(&self.device);
        let part_wg = match validator.validate_dispatch_1d("init_forces", self.particle_count, 64) {
            Ok(wg) => wg,
            Err(e) => {
                log::error!("Skipping init_forces dispatch: {e}");
                return;
            }
        };
        let need_local = self.effective_config.requires_local_count();
        if need_local {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("init_local_count"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.pipelines.local_count);
            cpass.set_bind_group(0, &self.buffers.bg_local_count, &[0]);
            cpass.dispatch_workgroups(part_wg, 1, 1);
        }

        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("init_forces"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.pipelines.compute_forces_only);
            cpass.set_bind_group(0, &self.buffers.bg_forces, &[0]);
            cpass.dispatch_workgroups(part_wg, 1, 1);
        }

        let p_bytes = (self.particle_count as u64) * (std::mem::size_of::<ParticleGpu>() as u64);
        let a_bytes = (self.particle_count as u64) * (std::mem::size_of::<AuxParticleGpu>() as u64);
        let _ = p_bytes;
        encoder.copy_buffer_to_buffer(&self.buffers.aux_b, 0, &self.buffers.aux_a, 0, a_bytes);
        self.encode_reduce_stats(&mut encoder, 0);

        self.queue.submit(Some(encoder.finish()));
        self.grid_dirty = false;
        self.local_count_fresh = need_local;
    }

    /// Advances the simulation by `passes` physics timesteps on the GPU.
    pub fn step(&mut self, passes: u32) {
        if passes == 0 {
            return;
        }
        let dt = self.effective_config.simulation.dt as f64;
        if self.particle_count == 0 {
            self.step_count = self.step_count.saturating_add(passes as u64);
            self.sim_time += dt * (passes as f64);
            return;
        }

        let validator = GpuLimitsValidator::from_device(&self.device);
        let part_wg =
            match validator.validate_dispatch_1d("step_particles", self.particle_count, 64) {
                Ok(wg) => wg,
                Err(e) => {
                    log::error!("Skipping step dispatch: {e}");
                    return;
                }
            };
        let p_bytes = (self.particle_count as u64) * (std::mem::size_of::<ParticleGpu>() as u64);
        let a_bytes = (self.particle_count as u64) * (std::mem::size_of::<AuxParticleGpu>() as u64);

        let need_local = self.effective_config.requires_local_count();
        let integrator = self.effective_config.simulation.integrator;
        let thermostat = self.effective_config.simulation.thermostat;
        let need_thermostat = integrator == IntegratorMode::VelocityVerlet
            && matches!(
                thermostat,
                ThermostatMode::Berendsen | ThermostatMode::NoseHoover | ThermostatMode::Langevin
            );
        let conv_rate = self.effective_config.simulation.conversion_rate.max(1) as u64;
        let has_rxns = !self.effective_config.reactions.is_empty();
        let can_mutate_species = has_rxns || self.has_convert_to;

        let stride = self.buffers.uniform_stride as usize;
        let sim_u_sz = std::mem::size_of::<SimUniformsGpu>();
        let mut ring_staging = vec![0u8; BATCH_UNIFORM_SLOTS * stride];

        let mut remaining = passes;
        while remaining > 0 {
            let chunk = remaining.min(BATCH_UNIFORM_SLOTS as u32);
            for i in 0..chunk {
                let u = self.build_step_uniforms(self.step_count + i as u64);
                let off = (i as usize) * stride;
                ring_staging[off..off + sim_u_sz].copy_from_slice(bytemuck::bytes_of(&u));
            }
            self.queue.write_buffer(
                &self.buffers.uniform_ring,
                0,
                &ring_staging[..(chunk as usize) * stride],
            );

            let mut encoder = self.device.create_command_encoder(&Default::default());
            for i in 0..chunk {
                let dyn_off = i * (stride as u32);
                let cur_step = self.step_count + i as u64;

                // 1. Half-step / drift / BAOAB / Minimize
                {
                    let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("verlet_half"),
                        timestamp_writes: None,
                    });
                    cpass.set_pipeline(&self.pipelines.verlet_half);
                    cpass.set_bind_group(0, &self.buffers.bg_verlet, &[dyn_off]);
                    cpass.dispatch_workgroups(part_wg, 1, 1);
                }

                // 2. Spatial hash + multi-level Blelloch prefix sum + scatter
                self.encode_spatial_hash(&mut encoder, dyn_off);

                // 3. Optional local coordination count (Tersoff / SW)
                if need_local {
                    let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("local_count"),
                        timestamp_writes: None,
                    });
                    cpass.set_pipeline(&self.pipelines.local_count);
                    cpass.set_bind_group(0, &self.buffers.bg_local_count, &[dyn_off]);
                    cpass.dispatch_workgroups(part_wg, 1, 1);
                }

                // 4. Pairwise + 3-body + external forces + SoftWall + brush + 2nd half-kick
                {
                    let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("forces_and_step"),
                        timestamp_writes: None,
                    });
                    cpass.set_pipeline(&self.pipelines.compute_forces_and_step);
                    cpass.set_bind_group(0, &self.buffers.bg_forces, &[dyn_off]);
                    cpass.dispatch_workgroups(part_wg, 1, 1);
                }
                encoder.copy_buffer_to_buffer(
                    &self.buffers.aux_b,
                    0,
                    &self.buffers.aux_a,
                    0,
                    a_bytes,
                );

                // 5. GPU tree reduction for [sum_v2, sum_ke, sum_pe, sum_virial]
                self.encode_reduce_stats(&mut encoder, dyn_off);

                // 6. Optional thermostat scaling + post-thermostat stats reduction
                if need_thermostat {
                    {
                        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                            label: Some("thermostat"),
                            timestamp_writes: None,
                        });
                        cpass.set_bind_group(0, &self.buffers.bg_reduce, &[dyn_off]);
                        if matches!(
                            thermostat,
                            ThermostatMode::Berendsen | ThermostatMode::NoseHoover
                        ) {
                            cpass.set_pipeline(&self.pipelines.thermostat_compute_scale);
                            cpass.dispatch_workgroups(1, 1, 1);
                        }
                        cpass.set_pipeline(&self.pipelines.thermostat_apply);
                        cpass.dispatch_workgroups(part_wg, 1, 1);
                    }
                    self.encode_reduce_stats(&mut encoder, dyn_off);
                }

                // 7. Chemical reactions every `conversion_rate` steps
                if can_mutate_species && (cur_step + 1).is_multiple_of(conv_rate) {
                    encoder.copy_buffer_to_buffer(
                        &self.buffers.particles_a,
                        0,
                        &self.buffers.particles_b,
                        0,
                        p_bytes,
                    );
                    let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("reactions"),
                        timestamp_writes: None,
                    });
                    cpass.set_bind_group(0, &self.buffers.bg_reactions, &[dyn_off]);
                    cpass.set_pipeline(&self.pipelines.zero_claims);
                    cpass.dispatch_workgroups(part_wg, 1, 1);
                    if has_rxns {
                        cpass.set_pipeline(&self.pipelines.apply_pair_reactions);
                        cpass.dispatch_workgroups(part_wg, 1, 1);
                    }
                    if self.has_convert_to {
                        cpass.set_pipeline(&self.pipelines.apply_convert_to);
                        cpass.dispatch_workgroups(part_wg, 1, 1);
                    }
                }
            }

            let last_off = ((chunk - 1) as u64) * (stride as u64);
            encoder.copy_buffer_to_buffer(
                &self.buffers.uniform_ring,
                last_off,
                &self.buffers.uniform_static,
                0,
                sim_u_sz as u64,
            );

            self.queue.submit(Some(encoder.finish()));
            self.step_count = self.step_count.saturating_add(chunk as u64);
            self.sim_time += dt * (chunk as f64);
            remaining -= chunk;
        }

        self.grid_dirty = false;
        self.local_count_fresh = need_local;
    }

    pub fn update_overrides(&mut self, overrides: &RuntimeOverrides) {
        self.overrides = overrides.clone();
        self.effective_config = self.base_config.apply_overrides(overrides);

        let species = self.effective_config.to_gpu_species();
        let pair_table = self.effective_config.to_gpu_pair_table();
        let reactions = self.effective_config.to_gpu_reactions();
        let (_, cells) = self.effective_config.effective_grid();
        let total_cells = cells[0].saturating_mul(cells[1]).saturating_mul(cells[2]);

        if total_cells != self.buffers.total_cells {
            if let Err(e) = self.buffers.refresh_prefix_sum_count(
                &self.device,
                &self.queue,
                &mut self.pipelines,
                total_cells,
            ) {
                log::error!("Failed to refresh spatial grid prefix sum count: {e}");
                return;
            }
            self.grid_dirty = true;
        }

        if !species.is_empty() {
            self.queue
                .write_buffer(&self.buffers.species, 0, bytemuck::cast_slice(&species));
        }
        if !pair_table.is_empty() {
            self.queue.write_buffer(
                &self.buffers.pair_table,
                0,
                bytemuck::cast_slice(&pair_table),
            );
        }
        if !reactions.is_empty() {
            self.queue
                .write_buffer(&self.buffers.reactions, 0, bytemuck::cast_slice(&reactions));
        }
        let u = self.build_step_uniforms(self.step_count);
        self.queue
            .write_buffer(&self.buffers.uniform_static, 0, bytemuck::bytes_of(&u));
        self.local_count_fresh = false;
    }

    pub fn set_brush(&mut self, brush: BrushState) {
        self.brush = brush;
        let u = self.build_step_uniforms(self.step_count);
        self.queue
            .write_buffer(&self.buffers.uniform_static, 0, bytemuck::bytes_of(&u));
    }

    /// Cancels or drains any in-flight non-blocking stats or snapshot readback requests
    /// before replacing or reinitializing GPU buffers so stale callbacks never access dropped buffers.
    pub fn cancel_or_drain_readbacks(&mut self) {
        let _ = self.device.poll(wgpu::PollType::Poll);
        for (idx, slot) in self.stats_ring_states.iter_mut().enumerate() {
            if matches!(slot, StatsRingSlot::Pending { .. }) {
                *slot = StatsRingSlot::Idle;
                self.buffers.stats_readback_ring[idx].unmap();
            }
        }
        self.stats_ring_next = 0;

        if let Some(pending) = self.pending_snapshot.take() {
            pending.particles_staging.unmap();
            pending.aux_staging.unmap();
        }
        let _ = self.device.poll(wgpu::PollType::Poll);
    }

    pub fn reload_config(&mut self, config: &SimulationConfig, seed: u64) -> anyhow::Result<()> {
        let effective_config = config.apply_overrides(&self.overrides);
        let species_data = effective_config.to_gpu_species();
        let pair_data = effective_config.to_gpu_pair_table();
        let rxn_data = effective_config.to_gpu_reactions();
        let (_, grid_cells) = effective_config.effective_grid();
        let total_cells = grid_cells[0]
            .saturating_mul(grid_cells[1])
            .saturating_mul(grid_cells[2]);

        // Validate against hardware limits BEFORE CPU particle initialization or mutating state
        // so oversized requests fail fast and preserve the previous valid simulation.
        let validator = GpuLimitsValidator::from_device(&self.device);
        validator.validate_simulation_workload(
            effective_config.simulation.count as usize,
            species_data.len(),
            rxn_data.len(),
            total_cells,
        )?;

        let init = init_particles(&effective_config, seed);
        let particle_count =
            u32::try_from(init.particles.len()).context("Particle count exceeds u32::MAX")?;

        validator.validate_simulation_workload(
            init.particles.len(),
            species_data.len(),
            rxn_data.len(),
            total_cells,
        )?;

        let need_realloc = init.particles.len() > self.buffers.particle_cap
            || species_data.len() > self.buffers.species_cap
            || rxn_data.len() > self.buffers.reaction_cap;

        let new_buffers = if need_realloc {
            Some(GpuBuffers::allocate(
                &self.device,
                &self.queue,
                &mut self.pipelines,
                init.particles.len(),
                species_data.len(),
                rxn_data.len(),
                total_cells,
            )?)
        } else {
            None
        };

        // Drain/cancel in-flight ring readbacks before swapping buffers or resetting state.
        self.cancel_or_drain_readbacks();

        if let Some(buffers) = new_buffers {
            self.buffers = buffers;
            self.buffer_generation = self.buffer_generation.wrapping_add(1);
        } else if total_cells != self.buffers.total_cells {
            self.buffers.refresh_prefix_sum_count(
                &self.device,
                &self.queue,
                &mut self.pipelines,
                total_cells,
            )?;
        }

        self.base_config = config.clone();
        self.effective_config = effective_config;
        self.particle_count = particle_count;
        self.next_orig_id = particle_count;
        self.has_convert_to = self
            .effective_config
            .particles
            .iter()
            .any(|p| p.def.convert_to.is_some());
        self.step_count = 0;
        self.sim_time = 0.0;
        self.rng_seed = (seed as u32) ^ ((seed >> 32) as u32) ^ 0x9e3779b9;

        self.upload_initial_buffers(
            &init.particles,
            &init.aux,
            &species_data,
            &pair_data,
            &rxn_data,
        );
        self.initialize_forces();
        Ok(())
    }

    /// Spawns an additional particle at `pos` with velocity `vel`, returning its assigned `orig_id`.
    pub fn spawn_particle(
        &mut self,
        species_idx: usize,
        pos: [f32; 3],
        vel: [f32; 3],
    ) -> anyhow::Result<u32> {
        let sp_count = self.effective_config.species_count();
        if sp_count == 0 {
            bail!("Cannot spawn particle: configuration defines no species");
        }
        let sid = species_idx.min(sp_count - 1);
        let (def_mass, def_radius) = {
            let def = &self.effective_config.particles[sid].def;
            (def.mass, def.radius)
        };
        let is_3d = self.effective_config.simulation.three_dimensions;
        let mut p_pos = pos;
        let mut p_vel = vel;
        if !is_3d {
            p_pos[2] = 0.0;
            p_vel[2] = 0.0;
        }
        if self.effective_config.simulation.boundary == hive_core::BoundaryMode::Periodic {
            p_pos = self.effective_config.wrap_position(p_pos);
        } else {
            let box_arr = self.effective_config.simulation.size.as_array(is_3d);
            p_pos[0] = p_pos[0].clamp(1e-4, box_arr[0] - 1e-4);
            p_pos[1] = p_pos[1].clamp(1e-4, box_arr[1] - 1e-4);
            if is_3d {
                p_pos[2] = p_pos[2].clamp(1e-4, box_arr[2] - 1e-4);
            }
        }

        let old_count = self.particle_count as usize;
        let new_count = old_count
            .checked_add(1)
            .context("Particle count overflow while spawning")?;
        let new_count_u32 = u32::try_from(new_count).context("Particle count exceeds u32::MAX")?;

        let validator = GpuLimitsValidator::from_device(&self.device);
        validator.validate_dispatch_1d("spawn_particles", new_count_u32, 64)?;

        if new_count > self.buffers.particle_cap {
            let doubled_cap = self.buffers.particle_cap.saturating_mul(2).max(new_count);
            let target_cap = if validator
                .validate_simulation_workload(
                    doubled_cap,
                    self.buffers.species_cap,
                    self.buffers.reaction_cap,
                    self.buffers.total_cells,
                )
                .is_ok()
            {
                doubled_cap
            } else {
                validator.validate_simulation_workload(
                    new_count,
                    self.buffers.species_cap,
                    self.buffers.reaction_cap,
                    self.buffers.total_cells,
                )?;
                new_count
            };

            let snap_particles = self.readback_raw_particles()?;
            let snap_aux = self.readback_raw_aux()?;
            if snap_particles.len() != old_count || snap_aux.len() != old_count {
                bail!(
                    "GPU readback size mismatch during buffer growth (expected {old_count}, got particles={} aux={})",
                    snap_particles.len(),
                    snap_aux.len()
                );
            }

            let new_buffers = GpuBuffers::allocate(
                &self.device,
                &self.queue,
                &mut self.pipelines,
                target_cap,
                self.buffers.species_cap,
                self.buffers.reaction_cap,
                self.buffers.total_cells,
            )?;
            self.cancel_or_drain_readbacks();
            self.buffers = new_buffers;
            self.buffer_generation = self.buffer_generation.wrapping_add(1);
            let species_data = self.effective_config.to_gpu_species();
            let pair_data = self.effective_config.to_gpu_pair_table();
            let rxn_data = self.effective_config.to_gpu_reactions();
            self.upload_initial_buffers(
                &snap_particles,
                &snap_aux,
                &species_data,
                &pair_data,
                &rxn_data,
            );
        }

        let orig_id = self.next_orig_id;
        self.next_orig_id = self.next_orig_id.saturating_add(1);

        let inv_mass = 1.0 / def_mass.max(1e-4);
        let new_p = ParticleGpu {
            pos_radius: [p_pos[0], p_pos[1], p_pos[2], def_radius.max(0.0)],
            vel_inv_mass: [p_vel[0], p_vel[1], p_vel[2], inv_mass],
            force_pot: [0.0, 0.0, 0.0, 0.0],
            meta: [sid as u32, orig_id, u32::MAX, 0],
        };
        let new_a = AuxParticleGpu {
            unwrapped_local: [p_pos[0], p_pos[1], p_pos[2], 0.0],
        };

        let p_offset = GpuLimitsValidator::checked_buffer_bytes(
            old_count as u64,
            std::mem::size_of::<ParticleGpu>() as u64,
            "spawn_particle_offset",
        )?;
        let a_offset = GpuLimitsValidator::checked_buffer_bytes(
            old_count as u64,
            std::mem::size_of::<AuxParticleGpu>() as u64,
            "spawn_aux_offset",
        )?;
        self.queue.write_buffer(
            &self.buffers.particles_a,
            p_offset,
            bytemuck::bytes_of(&new_p),
        );
        self.queue
            .write_buffer(&self.buffers.aux_a, a_offset, bytemuck::bytes_of(&new_a));

        self.particle_count = new_count_u32;
        self.grid_dirty = true;
        self.local_count_fresh = false;
        let u = self.build_step_uniforms(self.step_count);
        self.queue
            .write_buffer(&self.buffers.uniform_static, 0, bytemuck::bytes_of(&u));
        self.queue
            .write_buffer(&self.buffers.uniform_ring, 0, bytemuck::bytes_of(&u));
        Ok(orig_id)
    }

    /// Uploads cluster IDs (`-1` = noise/unassigned, `>= 0` = cluster ID) indexed by `orig_id`.
    pub fn upload_clusters(&mut self, cluster_by_orig_id: &[i32]) {
        if self.particle_count == 0 || cluster_by_orig_id.is_empty() {
            return;
        }
        let max_len = self.buffers.particle_cap.min(cluster_by_orig_id.len());
        self.queue.write_buffer(
            &self.buffers.cluster_upload,
            0,
            bytemuck::cast_slice(&cluster_by_orig_id[..max_len]),
        );

        let u = self.build_step_uniforms(self.step_count);
        self.queue
            .write_buffer(&self.buffers.uniform_ring, 0, bytemuck::bytes_of(&u));

        let validator = GpuLimitsValidator::from_device(&self.device);
        let part_wg =
            match validator.validate_dispatch_1d("apply_clusters", self.particle_count, 64) {
                Ok(wg) => wg,
                Err(e) => {
                    log::error!("Skipping apply_clusters dispatch: {e}");
                    return;
                }
            };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("apply_clusters"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.pipelines.apply_clusters);
            cpass.set_bind_group(0, &self.buffers.bg_verlet, &[0]);
            cpass.dispatch_workgroups(part_wg, 1, 1);
        }
        self.queue.submit(Some(encoder.finish()));
    }

    /// Uploads per-particle order parameters (`psi4`/`psi6`/`q4`/`q6`) indexed by `orig_id`.
    pub fn upload_order_params(&mut self, order_by_orig_id: &[f32]) {
        if order_by_orig_id.is_empty() {
            return;
        }
        let max_len = self.buffers.particle_cap.min(order_by_orig_id.len());
        self.queue.write_buffer(
            &self.buffers.order_params,
            0,
            bytemuck::cast_slice(&order_by_orig_id[..max_len]),
        );
    }

    /// Submits a non-blocking stats copy into an idle slot of the double-buffered readback ring.
    pub fn submit_stats_readback(&mut self) {
        if self.particle_count == 0 {
            return;
        }
        let mut chosen = None;
        for offset in 0..STATS_READBACK_SLOTS {
            let idx = (self.stats_ring_next + offset) % STATS_READBACK_SLOTS;
            if matches!(self.stats_ring_states[idx], StatsRingSlot::Idle) {
                chosen = Some(idx);
                break;
            }
        }
        let Some(idx) = chosen else {
            return;
        };

        let sz = std::mem::size_of::<GpuStatsOut>() as u64;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(
            &self.buffers.stats_out,
            0,
            &self.buffers.stats_readback_ring[idx],
            0,
            sz,
        );
        self.queue.submit(Some(encoder.finish()));

        let (tx, rx) = mpsc::channel();
        self.buffers.stats_readback_ring[idx].slice(..).map_async(
            wgpu::MapMode::Read,
            move |res| {
                let _ = tx.send(res);
            },
        );
        self.stats_ring_states[idx] = StatsRingSlot::Pending {
            rx,
            step: self.step_count,
        };
        self.stats_ring_next = (idx + 1) % STATS_READBACK_SLOTS;
    }

    /// Polls the double-buffered stats readback ring without blocking (`wgpu::PollType::Poll`).
    /// Returns the newest completed `GpuStatsOut`, or `Ok(None)` if still in flight.
    pub fn poll_stats_readback(&mut self) -> anyhow::Result<Option<GpuStatsOut>> {
        if self.particle_count == 0 {
            return Ok(Some(GpuStatsOut::default()));
        }
        let _ = self.device.poll(wgpu::PollType::Poll);

        let mut newest: Option<(u64, GpuStatsOut)> = None;
        let mut first_err: Option<anyhow::Error> = None;

        for idx in 0..STATS_READBACK_SLOTS {
            enum SlotOutcome {
                StillPending,
                Mapped(u64),
                Failed(anyhow::Error),
            }

            let outcome = match &self.stats_ring_states[idx] {
                StatsRingSlot::Idle => continue,
                StatsRingSlot::Pending { rx, step } => match rx.try_recv() {
                    Ok(Ok(())) => SlotOutcome::Mapped(*step),
                    Ok(Err(e)) => SlotOutcome::Failed(
                        anyhow::Error::new(e)
                            .context("Failed to map GPU stats readback ring buffer"),
                    ),
                    Err(TryRecvError::Disconnected) => SlotOutcome::Failed(anyhow::anyhow!(
                        "GPU stats readback ring callback channel closed"
                    )),
                    Err(TryRecvError::Empty) => SlotOutcome::StillPending,
                },
            };

            match outcome {
                SlotOutcome::StillPending => {}
                SlotOutcome::Mapped(step) => {
                    self.stats_ring_states[idx] = StatsRingSlot::Idle;
                    match decode_mapped_stats(&self.buffers.stats_readback_ring[idx]) {
                        Ok(stats) => {
                            if newest.is_none_or(|(best_step, _)| step >= best_step) {
                                newest = Some((step, stats));
                            }
                        }
                        Err(err) => {
                            if first_err.is_none() {
                                first_err = Some(err);
                            }
                        }
                    }
                }
                SlotOutcome::Failed(err) => {
                    self.stats_ring_states[idx] = StatsRingSlot::Idle;
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }

        if let Some((_, stats)) = newest {
            Ok(Some(stats))
        } else if let Some(err) = first_err {
            Err(err)
        } else {
            Ok(None)
        }
    }

    /// Reads back current GPU reduction statistics `[sum_v2, sum_ke, sum_pe, sum_virial]`
    /// synchronously. Always unmaps the staging buffer via RAII guard, including on mapping errors.
    pub fn readback_stats(&self) -> anyhow::Result<GpuStatsOut> {
        if self.particle_count == 0 {
            return Ok(GpuStatsOut::default());
        }
        let sz = std::mem::size_of::<GpuStatsOut>() as u64;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(
            &self.buffers.stats_out,
            0,
            &self.buffers.stats_readback_sync,
            0,
            sz,
        );
        self.queue.submit(Some(encoder.finish()));

        let slice = self.buffers.stats_readback_sync.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .context("GPU stats readback channel closed")?
            .context("Failed to map GPU stats readback buffer")?;

        decode_mapped_stats(&self.buffers.stats_readback_sync)
    }

    /// Copies the first `bytes` of `source` back to the CPU synchronously using an RAII unmap guard.
    fn read_buffer<T: bytemuck::Pod>(
        &self,
        source: &wgpu::Buffer,
        bytes: u64,
        label: &'static str,
    ) -> anyhow::Result<Vec<T>> {
        let validator = GpuLimitsValidator::from_device(&self.device);
        validator.validate_staging_buffer(label, bytes)?;

        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(source, 0, &staging, 0, bytes);
        self.queue.submit(Some(encoder.finish()));

        let slice = staging.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .with_context(|| format!("GPU readback `{label}` channel closed"))?
            .with_context(|| format!("GPU readback `{label}` failed to map"))?;

        let guard = MappedBufferGuard::new(&staging);
        guard.read(|data| Ok(bytemuck::cast_slice::<u8, T>(data).to_vec()))
    }

    fn readback_raw_particles(&self) -> anyhow::Result<Vec<ParticleGpu>> {
        let n = self.particle_count as usize;
        if n == 0 {
            return Ok(Vec::new());
        }
        let bytes = GpuLimitsValidator::checked_buffer_bytes(
            n as u64,
            std::mem::size_of::<ParticleGpu>() as u64,
            "particles_readback",
        )?;
        self.read_buffer(&self.buffers.particles_a, bytes, "particles_readback")
    }

    fn readback_raw_aux(&self) -> anyhow::Result<Vec<AuxParticleGpu>> {
        let n = self.particle_count as usize;
        if n == 0 {
            return Ok(Vec::new());
        }
        let bytes = GpuLimitsValidator::checked_buffer_bytes(
            n as u64,
            std::mem::size_of::<AuxParticleGpu>() as u64,
            "aux_readback",
        )?;
        self.read_buffer(&self.buffers.aux_a, bytes, "aux_readback")
    }

    /// Returns whether a non-blocking snapshot readback is currently in flight.
    pub fn has_pending_snapshot(&self) -> bool {
        self.pending_snapshot.is_some()
    }

    /// Initiates a non-blocking snapshot readback into staging buffers.
    /// Returns `Ok(true)` if a new readback was submitted, or `Ok(false)` if one is already in flight
    /// or there are no particles.
    pub fn request_snapshot_readback(&mut self) -> anyhow::Result<bool> {
        if self.pending_snapshot.is_some() || self.particle_count == 0 {
            return Ok(false);
        }
        let n = self.particle_count as u64;
        let p_bytes = GpuLimitsValidator::checked_buffer_bytes(
            n,
            std::mem::size_of::<ParticleGpu>() as u64,
            "snapshot_particles_staging",
        )?;
        let a_bytes = GpuLimitsValidator::checked_buffer_bytes(
            n,
            std::mem::size_of::<AuxParticleGpu>() as u64,
            "snapshot_aux_staging",
        )?;
        let validator = GpuLimitsValidator::from_device(&self.device);
        validator.validate_staging_buffer("snapshot_particles_staging", p_bytes)?;
        validator.validate_staging_buffer("snapshot_aux_staging", a_bytes)?;

        let particles_staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("snapshot_particles_staging"),
            size: p_bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let aux_staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("snapshot_aux_staging"),
            size: a_bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.buffers.particles_a, 0, &particles_staging, 0, p_bytes);
        encoder.copy_buffer_to_buffer(&self.buffers.aux_a, 0, &aux_staging, 0, a_bytes);
        self.queue.submit(Some(encoder.finish()));

        let (p_tx, particles_rx) = mpsc::channel();
        particles_staging
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |res| {
                let _ = p_tx.send(res);
            });
        let (a_tx, aux_rx) = mpsc::channel();
        aux_staging
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |res| {
                let _ = a_tx.send(res);
            });

        self.pending_snapshot = Some(PendingSnapshotReadback {
            particles_staging,
            aux_staging,
            particles_rx,
            aux_rx,
            particles_ready: false,
            aux_ready: false,
            step_count: self.step_count,
            sim_time: self.sim_time,
            buffer_generation: self.buffer_generation,
        });
        Ok(true)
    }

    /// Polls an in-flight non-blocking snapshot readback via `wgpu::PollType::Poll`.
    /// Returns `Ok(Some(snapshot))` when ready, `Ok(None)` while still pending, or `Err` on failure.
    pub fn poll_snapshot_readback(&mut self) -> anyhow::Result<Option<ParticleSnapshot>> {
        if self.pending_snapshot.is_none() {
            return Ok(None);
        }
        let _ = self.device.poll(wgpu::PollType::Poll);

        let mut failed: Option<anyhow::Error> = None;
        if let Some(pending) = self.pending_snapshot.as_mut() {
            if !pending.particles_ready {
                match pending.particles_rx.try_recv() {
                    Ok(Ok(())) => pending.particles_ready = true,
                    Ok(Err(e)) => {
                        failed = Some(
                            anyhow::Error::new(e)
                                .context("Failed to map non-blocking particle snapshot buffer"),
                        );
                    }
                    Err(TryRecvError::Disconnected) => {
                        failed = Some(anyhow::anyhow!(
                            "Non-blocking particle snapshot channel closed"
                        ));
                    }
                    Err(TryRecvError::Empty) => {}
                }
            }
            if failed.is_none() && !pending.aux_ready {
                match pending.aux_rx.try_recv() {
                    Ok(Ok(())) => pending.aux_ready = true,
                    Ok(Err(e)) => {
                        failed = Some(
                            anyhow::Error::new(e)
                                .context("Failed to map non-blocking aux snapshot buffer"),
                        );
                    }
                    Err(TryRecvError::Disconnected) => {
                        failed = Some(anyhow::anyhow!("Non-blocking aux snapshot channel closed"));
                    }
                    Err(TryRecvError::Empty) => {}
                }
            }
        }

        if let Some(err) = failed {
            if let Some(pending) = self.pending_snapshot.take() {
                pending.particles_staging.unmap();
                pending.aux_staging.unmap();
            }
            return Err(err);
        }

        let both_ready = self
            .pending_snapshot
            .as_ref()
            .is_some_and(|p| p.particles_ready && p.aux_ready);
        if !both_ready {
            return Ok(None);
        }

        let pending = self.pending_snapshot.take().unwrap();
        let p_guard = MappedBufferGuard::new(&pending.particles_staging);
        let a_guard = MappedBufferGuard::new(&pending.aux_staging);

        if pending.buffer_generation != self.buffer_generation {
            return Ok(None);
        }

        let raw_p =
            p_guard.read(|data| Ok(bytemuck::cast_slice::<u8, ParticleGpu>(data).to_vec()))?;
        let raw_a =
            a_guard.read(|data| Ok(bytemuck::cast_slice::<u8, AuxParticleGpu>(data).to_vec()))?;
        drop(a_guard);
        drop(p_guard);

        Ok(Some(self.build_snapshot_from_raw(
            raw_p,
            raw_a,
            pending.step_count,
            pending.sim_time,
        )))
    }

    fn build_snapshot_from_raw(
        &self,
        raw_p: Vec<ParticleGpu>,
        raw_a: Vec<AuxParticleGpu>,
        step_count: u64,
        sim_time: f64,
    ) -> ParticleSnapshot {
        let cfg = &self.effective_config;
        let is_3d = cfg.simulation.three_dimensions;
        let box_size = cfg.simulation.size.as_array(is_3d);
        let n = raw_p.len();

        let mut pairs: Vec<(ParticleGpu, AuxParticleGpu)> = raw_p.into_iter().zip(raw_a).collect();
        pairs.sort_by_key(|(p, _)| p.meta[1]);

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

        for (p, a) in pairs {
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
            step: step_count,
            sim_time,
            box_size,
            is_3d,
            boundary: cfg.simulation.boundary,
            species_names: cfg.species_names(),
            species_masses: cfg.particles.iter().map(|s| s.def.mass).collect(),
            species_radii: cfg.particles.iter().map(|s| s.def.radius).collect(),
        }
    }

    /// Reads back the complete particle state from GPU into a CPU `ParticleSnapshot`,
    /// ordered canonically by `orig_id` when contiguous.
    pub fn readback_snapshot(&self) -> ParticleSnapshot {
        let raw_p = match self.readback_raw_particles() {
            Ok(v) => v,
            Err(e) => {
                log::error!("GPU particle snapshot readback failed: {e}");
                Vec::new()
            }
        };
        let raw_a = match self.readback_raw_aux() {
            Ok(v) => v,
            Err(e) => {
                log::error!("GPU aux snapshot readback failed: {e}");
                Vec::new()
            }
        };
        self.build_snapshot_from_raw(raw_p, raw_a, self.step_count, self.sim_time)
    }

    pub(crate) fn encode_color_and_bonds(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        visual: &VisualOptions,
        cam_distance: f32,
    ) {
        let u = self.build_step_uniforms(self.step_count);
        self.queue
            .write_buffer(&self.buffers.uniform_static, 0, bytemuck::bytes_of(&u));
        self.queue
            .write_buffer(&self.buffers.uniform_ring, 0, bytemuck::bytes_of(&u));

        let use_manual = visual.color_range_min.is_some() && visual.color_range_max.is_some();
        let vis_u = VisualUniformsGpu {
            modes: [
                visual.color_mode.as_u32(),
                visual.colormap.as_u32(),
                u32::from(visual.show_bonds),
                u32::from(visual.show_hidden_sites),
            ],
            select_meta: [
                visual.selected_orig_id.unwrap_or(u32::MAX),
                u32::from(visual.selected_orig_id.is_some()),
                MAX_GPU_BONDS,
                0,
            ],
            range_params: [
                visual.color_range_min.unwrap_or(0.0),
                visual.color_range_max.unwrap_or(1.0),
                if use_manual { 1.0 } else { 0.0 },
                visual.bond_radius_scale.max(0.1),
            ],
            lighting: [
                visual.ambient,
                visual.fog_strength,
                visual.sphere_scale.max(0.05),
                cam_distance.max(1.0),
            ],
            bg_color: visual.background_color,
        };
        self.queue
            .write_buffer(&self.buffers.visual_uniforms, 0, bytemuck::bytes_of(&vis_u));

        if self.particle_count == 0 {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("reset_bonds_empty"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.pipelines.reset_bond_indirect);
            cpass.set_bind_group(0, &self.buffers.bg_bonds, &[]);
            cpass.dispatch_workgroups(1, 1, 1);
            return;
        }

        let validator = GpuLimitsValidator::from_device(&self.device);
        let part_wg =
            match validator.validate_dispatch_1d("color_and_bonds", self.particle_count, 64) {
                Ok(wg) => wg,
                Err(e) => {
                    log::error!("Skipping color_and_bonds dispatch: {e}");
                    return;
                }
            };
        let p_bytes = (self.particle_count as u64) * (std::mem::size_of::<ParticleGpu>() as u64);
        let a_bytes = (self.particle_count as u64) * (std::mem::size_of::<AuxParticleGpu>() as u64);

        // Ensure spatial hash is fresh (e.g., after spawn_particle while paused)
        if self.grid_dirty {
            self.encode_spatial_hash(encoder, 0);
            encoder.copy_buffer_to_buffer(
                &self.buffers.particles_b,
                0,
                &self.buffers.particles_a,
                0,
                p_bytes,
            );
            encoder.copy_buffer_to_buffer(&self.buffers.aux_b, 0, &self.buffers.aux_a, 0, a_bytes);
            self.grid_dirty = false;
        }

        // Dispatch local_count if Neighbors coloring is active and not yet freshly computed
        if visual.color_mode == ColorMode::Neighbors && !self.local_count_fresh {
            encoder.copy_buffer_to_buffer(
                &self.buffers.particles_a,
                0,
                &self.buffers.particles_b,
                0,
                p_bytes,
            );
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("neighbors_local_count"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.pipelines.local_count);
            cpass.set_bind_group(0, &self.buffers.bg_local_count, &[0]);
            cpass.dispatch_workgroups(part_wg, 1, 1);
            drop(cpass);
            encoder.copy_buffer_to_buffer(&self.buffers.aux_b, 0, &self.buffers.aux_a, 0, a_bytes);
            self.local_count_fresh = true;
        }

        // Compute particle colors (with GPU auto min/max reduction for scalar modes)
        let needs_minmax = matches!(
            visual.color_mode,
            ColorMode::Speed
                | ColorMode::Force
                | ColorMode::PotentialEnergy
                | ColorMode::Neighbors
                | ColorMode::OrderParam
        ) && !use_manual;

        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("color_particles"),
                timestamp_writes: None,
            });
            cpass.set_bind_group(0, &self.buffers.bg_color, &[]);
            if needs_minmax {
                if let Ok(wg_256) =
                    validator.validate_dispatch_1d("reduce_metric_minmax", self.particle_count, 256)
                {
                    cpass.set_pipeline(&self.pipelines.reduce_metric_minmax);
                    cpass.dispatch_workgroups(wg_256, 1, 1);

                    cpass.set_pipeline(&self.pipelines.finalize_metric_minmax);
                    cpass.dispatch_workgroups(1, 1, 1);
                }
            }
            cpass.set_pipeline(&self.pipelines.write_colors);
            cpass.dispatch_workgroups(part_wg, 1, 1);
        }

        // Extract dynamic GPU bonds
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("extract_bonds"),
                timestamp_writes: None,
            });
            cpass.set_bind_group(0, &self.buffers.bg_bonds, &[]);
            cpass.set_pipeline(&self.pipelines.reset_bond_indirect);
            cpass.dispatch_workgroups(1, 1, 1);

            if visual.show_bonds && !self.effective_config.bond_rules.is_empty() {
                cpass.set_pipeline(&self.pipelines.extract_bonds);
                cpass.dispatch_workgroups(part_wg, 1, 1);

                cpass.set_pipeline(&self.pipelines.clamp_bond_indirect);
                cpass.dispatch_workgroups(1, 1, 1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    struct MockMappedBuffer {
        bytes: Result<Vec<u8>, &'static str>,
        unmap_count: Cell<usize>,
    }

    impl ReadbackBufferOps for MockMappedBuffer {
        fn read_mapped_range<T>(
            &self,
            f: impl FnOnce(&[u8]) -> anyhow::Result<T>,
        ) -> anyhow::Result<T> {
            match &self.bytes {
                Ok(buf) => f(buf),
                Err(msg) => bail!("{msg}"),
            }
        }

        fn unmap_buffer(&self) {
            self.unmap_count.set(self.unmap_count.get() + 1);
        }
    }

    #[test]
    fn decode_mapped_stats_unmaps_and_errors_on_get_mapped_range_failure() {
        let mock = MockMappedBuffer {
            bytes: Err("simulated get_mapped_range failure"),
            unmap_count: Cell::new(0),
        };
        let err = decode_mapped_stats(&mock)
            .expect_err("simulated get_mapped_range() error must return Err, not zeroed stats");
        assert!(
            err.to_string()
                .contains("simulated get_mapped_range failure"),
            "unexpected error: {err}"
        );
        assert_eq!(
            mock.unmap_count.get(),
            1,
            "RAII guard must unmap the buffer even when get_mapped_range() fails"
        );
    }

    #[test]
    fn decode_mapped_stats_unmaps_on_success_and_truncated_data() {
        let expected = GpuStatsOut {
            sum_v2: 12.5,
            sum_ke: 6.25,
            sum_pe: -3.5,
            sum_virial: 4.0,
        };
        let ok_mock = MockMappedBuffer {
            bytes: Ok(bytemuck::bytes_of(&expected).to_vec()),
            unmap_count: Cell::new(0),
        };
        let decoded = decode_mapped_stats(&ok_mock).expect("valid mapped stats");
        assert_eq!(decoded.sum_v2, expected.sum_v2);
        assert_eq!(decoded.sum_ke, expected.sum_ke);
        assert_eq!(decoded.sum_pe, expected.sum_pe);
        assert_eq!(decoded.sum_virial, expected.sum_virial);
        assert_eq!(ok_mock.unmap_count.get(), 1);

        let short_mock = MockMappedBuffer {
            bytes: Ok(vec![0u8; 4]),
            unmap_count: Cell::new(0),
        };
        assert!(decode_mapped_stats(&short_mock).is_err());
        assert_eq!(short_mock.unmap_count.get(), 1);
    }
}
