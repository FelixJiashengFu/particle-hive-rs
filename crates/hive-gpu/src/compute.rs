use std::num::NonZeroU64;

use bytemuck::{Pod, Zeroable};
use hive_core::{
    AuxParticleGpu, GpuStatsOut, PairInteractionGpu, ParticleGpu, ReactionRuleGpu, SimUniformsGpu,
    SpeciesGpu, MAX_GRID_CELLS, MAX_PARTICLE_COUNT, MAX_SPECIES_COUNT,
};
use wgpu::util::DeviceExt;

use crate::prefix_sum::{PrefixSumDispatch, PrefixSumPipeline};
use crate::readback::{PickParamsGpu, PickedParticleGpu};
use crate::types::{
    BondInstanceGpu, DrawIndirectArgsGpu, ThermoStateGpu, VisualUniformsGpu, MAX_GPU_BONDS,
};

pub const BATCH_UNIFORM_SLOTS: usize = 64;

/// Shared WGSL header containing numeric guard constants and 32-bit PCG / Box-Muller RNG helpers.
pub const COMMON_PHYSICS_WGSL: &str = include_str!("shaders/common_physics.wgsl");

/// Shaders that depend on `COMMON_PHYSICS_WGSL` being prepended at load time.
pub const COMPOSED_PHYSICS_SHADERS: &[&str] = &[
    "verlet_half.wgsl",
    "local_count.wgsl",
    "forces_and_step.wgsl",
    "reduce_stats.wgsl",
    "reactions.wgsl",
    "extract_bonds.wgsl",
];

/// Composes a compute shader source with `COMMON_PHYSICS_WGSL` when required.
pub fn compose_compute_shader(file_name: &str, body: &str) -> String {
    if COMPOSED_PHYSICS_SHADERS.contains(&file_name) {
        let mut out = String::with_capacity(COMMON_PHYSICS_WGSL.len() + 1 + body.len());
        out.push_str(COMMON_PHYSICS_WGSL);
        out.push('\n');
        out.push_str(body);
        out
    } else {
        body.to_string()
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct PadSimUniform(pub SimUniformsGpu, pub [u32; 24]);

fn bgl_uniform(binding: u32, dynamic: bool, min_size: Option<u64>) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: dynamic,
            min_binding_size: min_size.and_then(NonZeroU64::new),
        },
        count: None,
    }
}

fn bgl_storage(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn make_compute_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry: &str,
) -> wgpu::ComputePipeline {
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    })
}

pub struct ComputePipelines {
    pub prefix_sum: PrefixSumPipeline,
    pub zero_cells: wgpu::ComputePipeline,
    pub count_cells: wgpu::ComputePipeline,
    pub scatter_particles: wgpu::ComputePipeline,
    pub verlet_half: wgpu::ComputePipeline,
    pub apply_clusters: wgpu::ComputePipeline,
    pub local_count: wgpu::ComputePipeline,
    pub compute_forces_only: wgpu::ComputePipeline,
    pub compute_forces_and_step: wgpu::ComputePipeline,
    pub reduce_particles: wgpu::ComputePipeline,
    pub reduce_partials: wgpu::ComputePipeline,
    pub thermostat_compute_scale: wgpu::ComputePipeline,
    pub thermostat_apply: wgpu::ComputePipeline,
    pub zero_claims: wgpu::ComputePipeline,
    pub apply_pair_reactions: wgpu::ComputePipeline,
    pub apply_convert_to: wgpu::ComputePipeline,
    pub reduce_metric_minmax: wgpu::ComputePipeline,
    pub finalize_metric_minmax: wgpu::ComputePipeline,
    pub write_colors: wgpu::ComputePipeline,
    pub reset_bond_indirect: wgpu::ComputePipeline,
    pub extract_bonds: wgpu::ComputePipeline,
    pub clamp_bond_indirect: wgpu::ComputePipeline,
    pub reset_picked: wgpu::ComputePipeline,
    pub find_particle: wgpu::ComputePipeline,

    pub bgl_spatial_hash: wgpu::BindGroupLayout,
    pub bgl_verlet: wgpu::BindGroupLayout,
    pub bgl_local_count: wgpu::BindGroupLayout,
    pub bgl_forces: wgpu::BindGroupLayout,
    pub bgl_reduce: wgpu::BindGroupLayout,
    pub bgl_reactions: wgpu::BindGroupLayout,
    pub bgl_color: wgpu::BindGroupLayout,
    pub bgl_bonds: wgpu::BindGroupLayout,
    pub bgl_pick: wgpu::BindGroupLayout,
}

impl ComputePipelines {
    pub fn new(device: &wgpu::Device) -> Self {
        let prefix_sum = PrefixSumPipeline::new(device, MAX_GRID_CELLS);
        let sim_sz = Some(std::mem::size_of::<SimUniformsGpu>() as u64);
        let vis_sz = Some(std::mem::size_of::<VisualUniformsGpu>() as u64);

        let sh_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("spatial_hash_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/spatial_hash.wgsl").into()),
        });
        let vh_src =
            compose_compute_shader("verlet_half.wgsl", include_str!("shaders/verlet_half.wgsl"));
        let vh_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("verlet_half_wgsl"),
            source: wgpu::ShaderSource::Wgsl(vh_src.into()),
        });
        let lc_src =
            compose_compute_shader("local_count.wgsl", include_str!("shaders/local_count.wgsl"));
        let lc_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("local_count_wgsl"),
            source: wgpu::ShaderSource::Wgsl(lc_src.into()),
        });
        let fs_src = compose_compute_shader(
            "forces_and_step.wgsl",
            include_str!("shaders/forces_and_step.wgsl"),
        );
        let fs_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("forces_and_step_wgsl"),
            source: wgpu::ShaderSource::Wgsl(fs_src.into()),
        });
        let rd_src = compose_compute_shader(
            "reduce_stats.wgsl",
            include_str!("shaders/reduce_stats.wgsl"),
        );
        let rd_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("reduce_stats_wgsl"),
            source: wgpu::ShaderSource::Wgsl(rd_src.into()),
        });
        let rx_src =
            compose_compute_shader("reactions.wgsl", include_str!("shaders/reactions.wgsl"));
        let rx_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("reactions_wgsl"),
            source: wgpu::ShaderSource::Wgsl(rx_src.into()),
        });
        let cb_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("color_and_bonds_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/color_and_bonds.wgsl").into()),
        });
        let eb_src = compose_compute_shader(
            "extract_bonds.wgsl",
            include_str!("shaders/extract_bonds.wgsl"),
        );
        let eb_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("extract_bonds_wgsl"),
            source: wgpu::ShaderSource::Wgsl(eb_src.into()),
        });
        let pk_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pick_particle_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/pick_particle.wgsl").into()),
        });

        let bgl_spatial_hash = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_spatial_hash"),
            entries: &[
                bgl_uniform(0, true, sim_sz),
                bgl_storage(1, true),
                bgl_storage(2, true),
                bgl_storage(3, false),
                bgl_storage(4, true),
                bgl_storage(5, false),
                bgl_storage(6, false),
                bgl_storage(7, false),
            ],
        });
        let pl_sh = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_spatial_hash"),
            bind_group_layouts: &[Some(&bgl_spatial_hash)],
            immediate_size: 0,
        });

        let bgl_verlet = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_verlet"),
            entries: &[
                bgl_uniform(0, true, sim_sz),
                bgl_storage(1, false),
                bgl_storage(2, false),
                bgl_storage(3, true),
            ],
        });
        let pl_vh = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_verlet"),
            bind_group_layouts: &[Some(&bgl_verlet)],
            immediate_size: 0,
        });

        let bgl_local_count = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_local_count"),
            entries: &[
                bgl_uniform(0, true, sim_sz),
                bgl_storage(1, true),
                bgl_storage(2, false),
                bgl_storage(3, true),
                bgl_storage(4, true),
            ],
        });
        let pl_lc = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_local_count"),
            bind_group_layouts: &[Some(&bgl_local_count)],
            immediate_size: 0,
        });

        let bgl_forces = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_forces"),
            entries: &[
                bgl_uniform(0, true, sim_sz),
                bgl_storage(1, true),
                bgl_storage(2, true),
                bgl_storage(3, false),
                bgl_storage(4, true),
                bgl_storage(5, true),
                bgl_storage(6, true),
                bgl_storage(7, true),
                bgl_storage(8, false),
            ],
        });
        let pl_fs = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_forces"),
            bind_group_layouts: &[Some(&bgl_forces)],
            immediate_size: 0,
        });

        let bgl_reduce = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_reduce"),
            entries: &[
                bgl_uniform(0, true, sim_sz),
                bgl_storage(1, false),
                bgl_storage(2, true),
                bgl_storage(3, false),
                bgl_storage(4, false),
                bgl_storage(5, false),
            ],
        });
        let pl_rd = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_reduce"),
            bind_group_layouts: &[Some(&bgl_reduce)],
            immediate_size: 0,
        });

        let bgl_reactions = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_reactions"),
            entries: &[
                bgl_uniform(0, true, sim_sz),
                bgl_storage(1, true),
                bgl_storage(2, false),
                bgl_storage(3, true),
                bgl_storage(4, true),
                bgl_storage(5, true),
                bgl_storage(6, true),
                bgl_storage(7, false),
            ],
        });
        let pl_rx = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_reactions"),
            bind_group_layouts: &[Some(&bgl_reactions)],
            immediate_size: 0,
        });

        let bgl_color = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_color"),
            entries: &[
                bgl_uniform(0, false, sim_sz),
                bgl_uniform(1, false, vis_sz),
                bgl_storage(2, true),
                bgl_storage(3, true),
                bgl_storage(4, true),
                bgl_storage(5, true),
                bgl_storage(6, false),
                bgl_storage(7, false),
                bgl_storage(8, false),
            ],
        });
        let pl_cb = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_color"),
            bind_group_layouts: &[Some(&bgl_color)],
            immediate_size: 0,
        });

        let bgl_bonds = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_bonds"),
            entries: &[
                bgl_uniform(0, false, sim_sz),
                bgl_uniform(1, false, vis_sz),
                bgl_storage(2, true),
                bgl_storage(3, true),
                bgl_storage(4, true),
                bgl_storage(5, true),
                bgl_storage(6, false),
                bgl_storage(7, false),
            ],
        });
        let pl_eb = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_bonds"),
            bind_group_layouts: &[Some(&bgl_bonds)],
            immediate_size: 0,
        });

        let pick_sz = Some(std::mem::size_of::<PickParamsGpu>() as u64);
        let bgl_pick = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_pick"),
            entries: &[
                bgl_uniform(0, false, pick_sz),
                bgl_storage(1, true),
                bgl_storage(2, true),
                bgl_storage(3, false),
            ],
        });
        let pl_pk = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_pick"),
            bind_group_layouts: &[Some(&bgl_pick)],
            immediate_size: 0,
        });

        Self {
            prefix_sum,
            zero_cells: make_compute_pipeline(device, "zero_cells", &pl_sh, &sh_mod, "zero_cells"),
            count_cells: make_compute_pipeline(
                device,
                "count_cells",
                &pl_sh,
                &sh_mod,
                "count_cells",
            ),
            scatter_particles: make_compute_pipeline(
                device,
                "scatter_particles",
                &pl_sh,
                &sh_mod,
                "scatter_particles",
            ),
            verlet_half: make_compute_pipeline(
                device,
                "verlet_half",
                &pl_vh,
                &vh_mod,
                "verlet_half",
            ),
            apply_clusters: make_compute_pipeline(
                device,
                "apply_clusters",
                &pl_vh,
                &vh_mod,
                "apply_clusters",
            ),
            local_count: make_compute_pipeline(
                device,
                "compute_local_count",
                &pl_lc,
                &lc_mod,
                "compute_local_count",
            ),
            compute_forces_only: make_compute_pipeline(
                device,
                "compute_forces_only",
                &pl_fs,
                &fs_mod,
                "compute_forces_only",
            ),
            compute_forces_and_step: make_compute_pipeline(
                device,
                "compute_forces_and_step",
                &pl_fs,
                &fs_mod,
                "compute_forces_and_step",
            ),
            reduce_particles: make_compute_pipeline(
                device,
                "reduce_particles",
                &pl_rd,
                &rd_mod,
                "reduce_particles",
            ),
            reduce_partials: make_compute_pipeline(
                device,
                "reduce_partials",
                &pl_rd,
                &rd_mod,
                "reduce_partials",
            ),
            thermostat_compute_scale: make_compute_pipeline(
                device,
                "thermostat_compute_scale",
                &pl_rd,
                &rd_mod,
                "thermostat_compute_scale",
            ),
            thermostat_apply: make_compute_pipeline(
                device,
                "thermostat_apply",
                &pl_rd,
                &rd_mod,
                "thermostat_apply",
            ),
            zero_claims: make_compute_pipeline(
                device,
                "zero_claims",
                &pl_rx,
                &rx_mod,
                "zero_claims",
            ),
            apply_pair_reactions: make_compute_pipeline(
                device,
                "apply_pair_reactions",
                &pl_rx,
                &rx_mod,
                "apply_pair_reactions",
            ),
            apply_convert_to: make_compute_pipeline(
                device,
                "apply_convert_to",
                &pl_rx,
                &rx_mod,
                "apply_convert_to",
            ),
            reduce_metric_minmax: make_compute_pipeline(
                device,
                "reduce_metric_minmax",
                &pl_cb,
                &cb_mod,
                "reduce_metric_minmax",
            ),
            finalize_metric_minmax: make_compute_pipeline(
                device,
                "finalize_metric_minmax",
                &pl_cb,
                &cb_mod,
                "finalize_metric_minmax",
            ),
            write_colors: make_compute_pipeline(
                device,
                "write_colors",
                &pl_cb,
                &cb_mod,
                "write_colors",
            ),
            reset_bond_indirect: make_compute_pipeline(
                device,
                "reset_bond_indirect",
                &pl_eb,
                &eb_mod,
                "reset_bond_indirect",
            ),
            extract_bonds: make_compute_pipeline(
                device,
                "extract_bonds",
                &pl_eb,
                &eb_mod,
                "extract_bonds",
            ),
            clamp_bond_indirect: make_compute_pipeline(
                device,
                "clamp_bond_indirect",
                &pl_eb,
                &eb_mod,
                "clamp_bond_indirect",
            ),
            reset_picked: make_compute_pipeline(
                device,
                "reset_picked",
                &pl_pk,
                &pk_mod,
                "reset_picked",
            ),
            find_particle: make_compute_pipeline(
                device,
                "find_particle",
                &pl_pk,
                &pk_mod,
                "find_particle",
            ),
            bgl_spatial_hash,
            bgl_verlet,
            bgl_local_count,
            bgl_forces,
            bgl_reduce,
            bgl_reactions,
            bgl_color,
            bgl_bonds,
            bgl_pick,
        }
    }
}

pub struct GpuBuffers {
    pub particle_cap: usize,
    pub species_cap: usize,
    pub reaction_cap: usize,
    pub total_cells: u32,
    pub uniform_stride: u64,

    pub uniform_ring: wgpu::Buffer,
    pub uniform_static: wgpu::Buffer,
    pub visual_uniforms: wgpu::Buffer,

    pub particles_a: wgpu::Buffer,
    pub particles_b: wgpu::Buffer,
    pub aux_a: wgpu::Buffer,
    pub aux_b: wgpu::Buffer,
    pub particle_colors: wgpu::Buffer,
    pub order_params: wgpu::Buffer,
    pub cluster_upload: wgpu::Buffer,
    pub virial: wgpu::Buffer,

    pub cell_counts: wgpu::Buffer,
    pub cell_offsets: wgpu::Buffer,
    pub cell_cursor: wgpu::Buffer,

    pub species: wgpu::Buffer,
    pub pair_table: wgpu::Buffer,
    pub reactions: wgpu::Buffer,
    pub reaction_claims: wgpu::Buffer,

    pub partial_stats: wgpu::Buffer,
    pub partial_minmax: wgpu::Buffer,
    pub stats_out: wgpu::Buffer,
    pub stats_readback: wgpu::Buffer,
    pub thermo_state: wgpu::Buffer,

    pub bond_instances: wgpu::Buffer,
    pub bond_indirect: wgpu::Buffer,

    pub pick_params: wgpu::Buffer,
    pub picked_out: wgpu::Buffer,

    pub bg_spatial_hash: wgpu::BindGroup,
    pub bg_verlet: wgpu::BindGroup,
    pub bg_local_count: wgpu::BindGroup,
    pub bg_forces: wgpu::BindGroup,
    pub bg_reduce: wgpu::BindGroup,
    pub bg_reactions: wgpu::BindGroup,
    pub bg_color: wgpu::BindGroup,
    pub bg_bonds: wgpu::BindGroup,
    pub bg_pick: wgpu::BindGroup,
    pub prefix_sum_dispatch: PrefixSumDispatch,
}

impl GpuBuffers {
    pub fn allocate(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipelines: &mut ComputePipelines,
        particle_count: usize,
        species_count: usize,
        reaction_count: usize,
        total_cells: u32,
    ) -> anyhow::Result<Self> {
        if particle_count > MAX_PARTICLE_COUNT as usize {
            anyhow::bail!(
                "GPU particle count ({particle_count}) exceeds the maximum allowed particle count ({MAX_PARTICLE_COUNT})."
            );
        }
        if species_count > MAX_SPECIES_COUNT {
            anyhow::bail!(
                "GPU species count ({species_count}) exceeds the maximum allowed species count ({MAX_SPECIES_COUNT})."
            );
        }

        let particle_cap = particle_count.max(64);
        let species_cap = species_count.max(1);
        let reaction_cap = reaction_count.max(1);
        let cell_cap = total_cells.clamp(1, MAX_GRID_CELLS);

        let limits = device.limits();
        let max_buf = limits.max_buffer_size;
        let max_storage = limits.max_storage_buffer_binding_size;
        let max_allowed = max_buf.min(max_storage);

        let checked_bytes = |count: usize, elem_size: usize, label: &str| -> anyhow::Result<u64> {
            let bytes = (count as u64)
                .checked_mul(elem_size as u64)
                .ok_or_else(|| anyhow::anyhow!("GPU buffer `{label}` byte size overflow."))?;
            if bytes > max_allowed {
                anyhow::bail!(
                    "GPU buffer `{label}` requires {bytes} bytes, exceeding device limit ({max_allowed} bytes)."
                );
            }
            Ok(bytes)
        };

        let p_bytes = checked_bytes(
            particle_cap,
            std::mem::size_of::<ParticleGpu>(),
            "particles",
        )?;
        let a_bytes = checked_bytes(particle_cap, std::mem::size_of::<AuxParticleGpu>(), "aux")?;
        let c_bytes = checked_bytes(
            particle_cap,
            std::mem::size_of::<[f32; 4]>(),
            "particle_colors",
        )?;
        let f_bytes = checked_bytes(particle_cap, 4, "particle_scalars")?;
        let num_wg_256 = (particle_cap.div_ceil(256).max(1)) as u64;
        let partial_stats_bytes = num_wg_256
            .checked_mul(16)
            .ok_or_else(|| anyhow::anyhow!("GPU buffer `partial_stats` byte size overflow."))?;
        let partial_minmax_bytes = num_wg_256
            .checked_mul(8)
            .ok_or_else(|| anyhow::anyhow!("GPU buffer `partial_minmax` byte size overflow."))?;
        let species_bytes = checked_bytes(
            species_cap,
            std::mem::size_of::<SpeciesGpu>(),
            "species_buf",
        )?;
        let pair_entries = species_cap.checked_mul(species_cap).ok_or_else(|| {
            anyhow::anyhow!("GPU pair table entry count overflow for {species_cap} species.")
        })?;
        let pair_table_bytes = checked_bytes(
            pair_entries,
            std::mem::size_of::<PairInteractionGpu>(),
            "pair_table_buf",
        )?;
        let reaction_bytes = checked_bytes(
            reaction_cap,
            std::mem::size_of::<ReactionRuleGpu>(),
            "reactions_buf",
        )?;

        let align = (limits.min_uniform_buffer_offset_alignment as u64).max(256);
        let sim_u_sz = std::mem::size_of::<SimUniformsGpu>() as u64;
        let uniform_stride = align.max(sim_u_sz.div_ceil(align) * align);

        let uniform_ring = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sim_uniform_ring"),
            size: uniform_stride * (BATCH_UNIFORM_SLOTS as u64),
            usage: wgpu::BufferUsages::UNIFORM
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });

        let uniform_static = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sim_uniform_static"),
            contents: bytemuck::bytes_of(&SimUniformsGpu::default()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let visual_uniforms = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("visual_uniforms"),
            contents: bytemuck::bytes_of(&VisualUniformsGpu::default()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let mk_rw = |label: &str, size: u64, copy_src: bool| {
            let mut usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
            if copy_src {
                usage |= wgpu::BufferUsages::COPY_SRC;
            }
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size.max(64),
                usage,
                mapped_at_creation: false,
            })
        };

        let particles_a = mk_rw("particles_a", p_bytes, true);
        let particles_b = mk_rw("particles_b", p_bytes, true);
        let aux_a = mk_rw("aux_a", a_bytes, true);
        let aux_b = mk_rw("aux_b", a_bytes, true);
        let particle_colors = mk_rw("particle_colors", c_bytes, false);
        let order_params = mk_rw("order_params", f_bytes, false);
        let cluster_upload = mk_rw("cluster_upload", f_bytes, false);
        let virial = mk_rw("virial", f_bytes, false);

        let grid_bytes = (MAX_GRID_CELLS as u64) * 4;
        let cell_counts = mk_rw("cell_counts", grid_bytes, true);
        let cell_offsets = mk_rw("cell_offsets", grid_bytes, true);
        let cell_cursor = mk_rw("cell_cursor", grid_bytes, false);

        let species = mk_rw("species_buf", species_bytes, false);
        let pair_table = mk_rw("pair_table_buf", pair_table_bytes, false);
        let reactions = mk_rw("reactions_buf", reaction_bytes, false);
        let reaction_claims = mk_rw("reaction_claims", f_bytes, false);

        let partial_stats = mk_rw("partial_stats", partial_stats_bytes, false);
        let partial_minmax = mk_rw("partial_minmax", partial_minmax_bytes, false);
        let stats_out = mk_rw("stats_out", std::mem::size_of::<GpuStatsOut>() as u64, true);
        let stats_readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("stats_readback"),
            size: std::mem::size_of::<GpuStatsOut>() as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let thermo_state = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("thermo_state"),
            contents: bytemuck::bytes_of(&ThermoStateGpu::default()),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });

        let bond_instances = mk_rw(
            "bond_instances",
            (MAX_GPU_BONDS as u64) * (std::mem::size_of::<BondInstanceGpu>() as u64),
            false,
        );
        let bond_indirect = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("bond_indirect"),
            contents: bytemuck::bytes_of(&DrawIndirectArgsGpu {
                vertex_count: 72,
                instance_count: 0,
                first_vertex: 0,
                first_instance: 0,
            }),
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::COPY_DST,
        });

        let pick_params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("pick_params"),
            contents: bytemuck::bytes_of(&PickParamsGpu::default()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let picked_out = mk_rw(
            "picked_out",
            std::mem::size_of::<PickedParticleGpu>() as u64,
            true,
        );

        let dyn_ring_binding = wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &uniform_ring,
            offset: 0,
            size: NonZeroU64::new(sim_u_sz),
        });

        let bg_spatial_hash = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_spatial_hash"),
            layout: &pipelines.bgl_spatial_hash,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: dyn_ring_binding.clone(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: particles_a.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: aux_a.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: cell_counts.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: cell_offsets.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: cell_cursor.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: particles_b.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: aux_b.as_entire_binding(),
                },
            ],
        });

        let bg_verlet = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_verlet"),
            layout: &pipelines.bgl_verlet,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: dyn_ring_binding.clone(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: particles_a.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: aux_a.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: cluster_upload.as_entire_binding(),
                },
            ],
        });

        let bg_local_count = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_local_count"),
            layout: &pipelines.bgl_local_count,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: dyn_ring_binding.clone(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: particles_b.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: aux_b.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: cell_offsets.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: cell_counts.as_entire_binding(),
                },
            ],
        });

        let bg_forces = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_forces"),
            layout: &pipelines.bgl_forces,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: dyn_ring_binding.clone(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: particles_b.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: aux_b.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: particles_a.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: cell_offsets.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: cell_counts.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: species.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: pair_table.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: virial.as_entire_binding(),
                },
            ],
        });

        let bg_reduce = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_reduce"),
            layout: &pipelines.bgl_reduce,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: dyn_ring_binding.clone(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: particles_a.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: virial.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: partial_stats.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: stats_out.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: thermo_state.as_entire_binding(),
                },
            ],
        });

        let bg_reactions = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_reactions"),
            layout: &pipelines.bgl_reactions,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: dyn_ring_binding,
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: particles_b.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: particles_a.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: species.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: reactions.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: cell_offsets.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: cell_counts.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: reaction_claims.as_entire_binding(),
                },
            ],
        });

        let bg_color = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_color"),
            layout: &pipelines.bgl_color,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_static.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: visual_uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: particles_a.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: aux_a.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: species.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: order_params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: thermo_state.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: particle_colors.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: partial_minmax.as_entire_binding(),
                },
            ],
        });

        let bg_bonds = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_bonds"),
            layout: &pipelines.bgl_bonds,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_static.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: visual_uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: particles_a.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: pair_table.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: cell_offsets.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: cell_counts.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: bond_instances.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: bond_indirect.as_entire_binding(),
                },
            ],
        });

        let bg_pick = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_pick"),
            layout: &pipelines.bgl_pick,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: pick_params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: particles_a.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: aux_a.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: picked_out.as_entire_binding(),
                },
            ],
        });

        let prefix_sum_dispatch = pipelines.prefix_sum.prepare_bind_groups(
            device,
            queue,
            &cell_counts,
            &cell_offsets,
            cell_cap,
        );

        Ok(Self {
            particle_cap,
            species_cap,
            reaction_cap,
            total_cells: cell_cap,
            uniform_stride,
            uniform_ring,
            uniform_static,
            visual_uniforms,
            particles_a,
            particles_b,
            aux_a,
            aux_b,
            particle_colors,
            order_params,
            cluster_upload,
            virial,
            cell_counts,
            cell_offsets,
            cell_cursor,
            species,
            pair_table,
            reactions,
            reaction_claims,
            partial_stats,
            partial_minmax,
            stats_out,
            stats_readback,
            thermo_state,
            bond_instances,
            bond_indirect,
            pick_params,
            picked_out,
            bg_spatial_hash,
            bg_verlet,
            bg_local_count,
            bg_forces,
            bg_reduce,
            bg_reactions,
            bg_color,
            bg_bonds,
            bg_pick,
            prefix_sum_dispatch,
        })
    }

    pub fn refresh_prefix_sum_count(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipelines: &mut ComputePipelines,
        total_cells: u32,
    ) {
        self.total_cells = total_cells.clamp(1, MAX_GRID_CELLS);
        self.prefix_sum_dispatch = pipelines.prefix_sum.prepare_bind_groups(
            device,
            queue,
            &self.cell_counts,
            &self.cell_offsets,
            self.total_cells,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_sim_uniform_preserves_256_byte_alignment() {
        assert_eq!(std::mem::size_of::<SimUniformsGpu>(), 160);
        assert_eq!(std::mem::size_of::<PadSimUniform>(), 256);
    }
}
