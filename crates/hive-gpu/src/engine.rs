use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use anyhow::Context;
use hive_core::{
    init_particles, AuxParticleGpu, GpuStatsOut, IntegratorMode, PairInteractionGpu, ParticleGpu,
    ParticleSnapshot, ReactionRuleGpu, RuntimeOverrides, SimUniformsGpu, SimulationConfig,
    SpeciesGpu, ThermostatMode,
};
use pollster::block_on;

use crate::compute::{ComputePipelines, GpuBuffers, BATCH_UNIFORM_SLOTS};
use crate::readback::map_buffer_read_sync;
use crate::types::{BrushState, ColorMode, ThermoStateGpu, VisualOptions, VisualUniformsGpu};

static NEXT_SIM_ID: AtomicU64 = AtomicU64::new(1);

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
    ring_staging: Vec<u8>,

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
        let mut pipelines = ComputePipelines::new(&device);
        let effective_config = config.clone();
        let init = init_particles(&effective_config, seed);
        let particle_count = init.particles.len() as u32;
        let (_, grid_cells) = effective_config.effective_grid();
        let total_cells = grid_cells[0]
            .saturating_mul(grid_cells[1])
            .saturating_mul(grid_cells[2]);

        let species_data = effective_config.to_gpu_species();
        let pair_data = effective_config.to_gpu_pair_table();
        let rxn_data = effective_config.to_gpu_reactions();

        let buffers = GpuBuffers::allocate(
            &device,
            &queue,
            &mut pipelines,
            init.particles.len(),
            species_data.len(),
            rxn_data.len(),
            total_cells,
        );

        let has_convert_to = effective_config
            .particles
            .iter()
            .any(|p| p.def.convert_to.is_some());
        let ring_staging = vec![0u8; BATCH_UNIFORM_SLOTS * (buffers.uniform_stride as usize)];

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
            ring_staging,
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
        let cell_wg = self.buffers.total_cells.div_ceil(64).max(1);
        let part_wg = self.particle_count.div_ceil(64).max(1);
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

        self.pipelines
            .prefix_sum
            .encode(encoder, &self.buffers.prefix_sum_dispatch);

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
        let wg_256 = self.particle_count.div_ceil(256).max(1);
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

        let part_wg = self.particle_count.div_ceil(64).max(1);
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

        let part_wg = self.particle_count.div_ceil(64).max(1);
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
        let required_len = BATCH_UNIFORM_SLOTS * stride;
        if self.ring_staging.len() != required_len {
            self.ring_staging.resize(required_len, 0);
        }

        let mut remaining = passes;
        while remaining > 0 {
            let chunk = remaining.min(BATCH_UNIFORM_SLOTS as u32);
            for i in 0..chunk {
                let u = self.build_step_uniforms(self.step_count + i as u64);
                let off = (i as usize) * stride;
                self.ring_staging[off..off + sim_u_sz].copy_from_slice(bytemuck::bytes_of(&u));
            }
            self.queue.write_buffer(
                &self.buffers.uniform_ring,
                0,
                &self.ring_staging[..(chunk as usize) * stride],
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
            self.buffers.refresh_prefix_sum_count(
                &self.device,
                &self.queue,
                &mut self.pipelines,
                total_cells,
            );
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

    pub fn reload_config(&mut self, config: &SimulationConfig, seed: u64) {
        self.base_config = config.clone();
        self.effective_config = config.apply_overrides(&self.overrides);
        let init = init_particles(&self.effective_config, seed);
        self.particle_count = init.particles.len() as u32;
        self.next_orig_id = self.particle_count;
        self.has_convert_to = self
            .effective_config
            .particles
            .iter()
            .any(|p| p.def.convert_to.is_some());
        self.step_count = 0;
        self.sim_time = 0.0;
        self.rng_seed = (seed as u32) ^ ((seed >> 32) as u32) ^ 0x9e3779b9;

        let species_data = self.effective_config.to_gpu_species();
        let pair_data = self.effective_config.to_gpu_pair_table();
        let rxn_data = self.effective_config.to_gpu_reactions();
        let (_, grid_cells) = self.effective_config.effective_grid();
        let total_cells = grid_cells[0]
            .saturating_mul(grid_cells[1])
            .saturating_mul(grid_cells[2]);

        let need_realloc = init.particles.len() > self.buffers.particle_cap
            || species_data.len() > self.buffers.species_cap
            || rxn_data.len() > self.buffers.reaction_cap;

        if need_realloc {
            self.buffers = GpuBuffers::allocate(
                &self.device,
                &self.queue,
                &mut self.pipelines,
                init.particles.len(),
                species_data.len(),
                rxn_data.len(),
                total_cells,
            );
            self.buffer_generation = self.buffer_generation.wrapping_add(1);
        } else if total_cells != self.buffers.total_cells {
            self.buffers.refresh_prefix_sum_count(
                &self.device,
                &self.queue,
                &mut self.pipelines,
                total_cells,
            );
        }

        self.upload_initial_buffers(
            &init.particles,
            &init.aux,
            &species_data,
            &pair_data,
            &rxn_data,
        );
        self.initialize_forces();
    }

    /// Spawns an additional particle at `pos` with velocity `vel`, returning its assigned `orig_id`.
    pub fn spawn_particle(&mut self, species_idx: usize, pos: [f32; 3], vel: [f32; 3]) -> u32 {
        let sp_count = self.effective_config.species_count();
        if sp_count == 0 {
            return 0;
        }
        let sid = species_idx.min(sp_count - 1);
        let def = &self.effective_config.particles[sid].def;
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

        let orig_id = self.next_orig_id;
        self.next_orig_id = self.next_orig_id.saturating_add(1);
        let old_count = self.particle_count as usize;
        let new_count = old_count + 1;

        if new_count > self.buffers.particle_cap {
            let (snap_particles, snap_aux) = match (
                self.readback_raw_particles(),
                self.readback_raw_aux(),
            ) {
                (Ok(p), Ok(a)) if p.len() == old_count && a.len() == old_count => (p, a),
                (Err(err), _) | (_, Err(err)) => {
                    log::error!("Failed to read back particles before growing GPU buffer: {err:#}");
                    self.next_orig_id = orig_id;
                    return 0;
                }
                _ => {
                    log::error!(
                            "Particle readback length mismatch before growing GPU buffer (expected {old_count})"
                        );
                    self.next_orig_id = orig_id;
                    return 0;
                }
            };
            let new_cap = (self.buffers.particle_cap * 2).max(new_count);
            self.buffers = GpuBuffers::allocate(
                &self.device,
                &self.queue,
                &mut self.pipelines,
                new_cap,
                self.buffers.species_cap,
                self.buffers.reaction_cap,
                self.buffers.total_cells,
            );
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

        let inv_mass = 1.0 / def.mass.max(1e-4);
        let new_p = ParticleGpu {
            pos_radius: [p_pos[0], p_pos[1], p_pos[2], def.radius.max(0.0)],
            vel_inv_mass: [p_vel[0], p_vel[1], p_vel[2], inv_mass],
            force_pot: [0.0, 0.0, 0.0, 0.0],
            meta: [sid as u32, orig_id, u32::MAX, 0],
        };
        let new_a = AuxParticleGpu {
            unwrapped_local: [p_pos[0], p_pos[1], p_pos[2], 0.0],
        };

        let p_offset = (old_count * std::mem::size_of::<ParticleGpu>()) as u64;
        let a_offset = (old_count * std::mem::size_of::<AuxParticleGpu>()) as u64;
        self.queue.write_buffer(
            &self.buffers.particles_a,
            p_offset,
            bytemuck::bytes_of(&new_p),
        );
        self.queue
            .write_buffer(&self.buffers.aux_a, a_offset, bytemuck::bytes_of(&new_a));

        self.particle_count = new_count as u32;
        self.grid_dirty = true;
        self.local_count_fresh = false;
        let u = self.build_step_uniforms(self.step_count);
        self.queue
            .write_buffer(&self.buffers.uniform_static, 0, bytemuck::bytes_of(&u));
        self.queue
            .write_buffer(&self.buffers.uniform_ring, 0, bytemuck::bytes_of(&u));
        orig_id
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

        let part_wg = self.particle_count.div_ceil(64).max(1);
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

    /// Reads back current GPU reduction statistics `[sum_v2, sum_ke, sum_pe, sum_virial]`.
    pub fn readback_stats(&self) -> anyhow::Result<GpuStatsOut> {
        if self.particle_count == 0 {
            return Ok(GpuStatsOut::default());
        }
        let sz = std::mem::size_of::<GpuStatsOut>() as u64;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(
            &self.buffers.stats_out,
            0,
            &self.buffers.stats_readback,
            0,
            sz,
        );
        self.queue.submit(Some(encoder.finish()));

        map_buffer_read_sync(
            &self.device,
            &self.buffers.stats_readback,
            "stats_readback",
            |data| {
                let bytes = data.get(..sz as usize).with_context(|| {
                    format!(
                        "GPU stats readback truncated: got {} bytes, expected {sz}",
                        data.len()
                    )
                })?;
                Ok(*bytemuck::from_bytes::<GpuStatsOut>(bytes))
            },
        )
        .inspect_err(|err| log::error!("GPU readback `stats_readback` failed: {err:#}"))
    }

    /// Copies the first `bytes` of `source` back to the CPU.
    fn read_buffer<T: bytemuck::Pod>(
        &self,
        source: &wgpu::Buffer,
        bytes: u64,
        label: &str,
    ) -> anyhow::Result<Vec<T>> {
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(source, 0, &staging, 0, bytes);
        self.queue.submit(Some(encoder.finish()));

        map_buffer_read_sync(&self.device, &staging, label, |data| {
            let slice = bytemuck::try_cast_slice::<u8, T>(data)
                .map_err(|err| anyhow::anyhow!("GPU readback `{label}` cast failed: {err}"))?;
            Ok(slice.to_vec())
        })
        .inspect_err(|err| log::error!("GPU readback `{label}` failed: {err:#}"))
    }

    fn readback_raw_particles(&self) -> anyhow::Result<Vec<ParticleGpu>> {
        let n = self.particle_count as usize;
        if n == 0 {
            return Ok(Vec::new());
        }
        let bytes = (n * std::mem::size_of::<ParticleGpu>()) as u64;
        self.read_buffer(&self.buffers.particles_a, bytes, "particles_readback")
    }

    fn readback_raw_aux(&self) -> anyhow::Result<Vec<AuxParticleGpu>> {
        let n = self.particle_count as usize;
        if n == 0 {
            return Ok(Vec::new());
        }
        let bytes = (n * std::mem::size_of::<AuxParticleGpu>()) as u64;
        self.read_buffer(&self.buffers.aux_a, bytes, "aux_readback")
    }

    /// Reads back the complete particle state from GPU into a CPU `ParticleSnapshot`,
    /// ordered canonically by `orig_id` when contiguous.
    pub fn readback_snapshot(&self) -> anyhow::Result<ParticleSnapshot> {
        let cfg = &self.effective_config;
        let is_3d = cfg.simulation.three_dimensions;
        let box_size = cfg.simulation.size.as_array(is_3d);
        let raw_p = self.readback_raw_particles()?;
        let raw_a = self.readback_raw_aux()?;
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

        Ok(ParticleSnapshot {
            positions,
            velocities,
            forces,
            potential_energies,
            unwrapped_positions,
            types,
            orig_ids,
            local_counts,
            cluster_ids: if any_cluster { Some(cluster_ids) } else { None },
            step: self.step_count,
            sim_time: self.sim_time,
            box_size,
            is_3d,
            boundary: cfg.simulation.boundary,
            species_names: cfg.species_names(),
            species_masses: cfg.particles.iter().map(|s| s.def.mass).collect(),
            species_radii: cfg.particles.iter().map(|s| s.def.radius).collect(),
        })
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

        let vis_u = VisualUniformsGpu::from_options(visual, cam_distance);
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

        let part_wg = self.particle_count.div_ceil(64).max(1);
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
        ) && vis_u.range_params[2] == 0.0;

        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("color_particles"),
                timestamp_writes: None,
            });
            cpass.set_bind_group(0, &self.buffers.bg_color, &[]);
            if needs_minmax {
                let wg_256 = self.particle_count.div_ceil(256).max(1);
                cpass.set_pipeline(&self.pipelines.reduce_metric_minmax);
                cpass.dispatch_workgroups(wg_256, 1, 1);

                cpass.set_pipeline(&self.pipelines.finalize_metric_minmax);
                cpass.dispatch_workgroups(1, 1, 1);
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
    use super::*;
    use hive_core::parse_yaml_config;

    fn minimal_config(count: u32) -> SimulationConfig {
        let yaml = format!(
            r#"
simulation:
  count: {count}
  minGridSize: 10.0
  dT: 0.002
  threeDimensions: false
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  size: {{ width: 40, height: 40, depth: 40 }}
particles:
  A: {{ color: "ff5533", radius: 1.0, distribution: 1 }}
interactions:
  lennardJones:
    A-A: {{ sigma: 2.0, epsilon: 1.0 }}
"#
        );
        parse_yaml_config(&yaml).expect("valid yaml")
    }

    fn try_headless_sim(cfg: &SimulationConfig, seed: u64) -> Option<GpuSimulation> {
        match GpuSimulation::new_headless(cfg, seed) {
            Ok(sim) => Some(sim),
            Err(err) => {
                eprintln!("Skipping engine GPU test: {err:#}");
                None
            }
        }
    }

    #[test]
    fn ring_staging_is_reused_across_steps() {
        let cfg = minimal_config(16);
        let Some(mut sim) = try_headless_sim(&cfg, 7) else {
            return;
        };
        let initial_ptr = sim.ring_staging.as_ptr();
        let initial_cap = sim.ring_staging.capacity();
        let initial_len = sim.ring_staging.len();
        assert_eq!(
            initial_len,
            BATCH_UNIFORM_SLOTS * (sim.buffers.uniform_stride as usize)
        );

        sim.step(1);
        assert_eq!(sim.ring_staging.as_ptr(), initial_ptr);
        assert_eq!(sim.ring_staging.capacity(), initial_cap);
        assert_eq!(sim.ring_staging.len(), initial_len);

        sim.step(BATCH_UNIFORM_SLOTS as u32 + 3);
        assert_eq!(sim.ring_staging.as_ptr(), initial_ptr);
        assert_eq!(sim.ring_staging.capacity(), initial_cap);
        assert_eq!(sim.ring_staging.len(), initial_len);
    }

    #[test]
    fn zero_particle_readbacks_return_ok_empty() {
        let cfg = minimal_config(0);
        let Some(sim) = try_headless_sim(&cfg, 1) else {
            return;
        };
        let stats = sim.readback_stats().expect("zero-particle stats");
        assert_eq!(stats.sum_ke, 0.0);
        assert_eq!(stats.sum_pe, 0.0);
        assert_eq!(stats.sum_virial, 0.0);

        let snap = sim.readback_snapshot().expect("zero-particle snapshot");
        assert!(snap.is_empty());
    }

    #[test]
    fn readbacks_propagate_errors_after_device_destroy() {
        let cfg = minimal_config(8);
        let Some(sim) = try_headless_sim(&cfg, 2) else {
            return;
        };
        let scope = sim.device().push_error_scope(wgpu::ErrorFilter::Validation);
        sim.device().destroy();

        let stats_err = sim
            .readback_stats()
            .expect_err("stats readback after device destroy must fail");
        assert!(
            stats_err.to_string().contains("stats_readback"),
            "unexpected stats error: {stats_err:#}"
        );

        let snap_err = sim
            .readback_snapshot()
            .expect_err("snapshot readback after device destroy must fail");
        assert!(
            snap_err.to_string().contains("particles_readback"),
            "unexpected snapshot error: {snap_err:#}"
        );
        let _ = block_on(scope.pop());
    }
}
