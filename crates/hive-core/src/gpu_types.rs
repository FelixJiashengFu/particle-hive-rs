use bytemuck::{Pod, Zeroable};

// Bitflags for `PairInteractionGpu::meta[0]`
pub const PAIR_LENNARD_JONES: u32 = 1 << 0;
pub const PAIR_MORSE: u32 = 1 << 1;
pub const PAIR_TERSOFF_SIMPLE: u32 = 1 << 2;
pub const PAIR_YUKAWA: u32 = 1 << 3;
pub const PAIR_WCA: u32 = 1 << 4;
pub const PAIR_BUCKINGHAM: u32 = 1 << 5;
pub const PAIR_HARMONIC: u32 = 1 << 6;
pub const PAIR_MIE: u32 = 1 << 7;
pub const PAIR_GAUSSIAN: u32 = 1 << 8;
pub const PAIR_STILLINGER_WEBER: u32 = 1 << 9;

// Bitflags for `SpeciesGpu::convert_meta[1]` and `SimUniformsGpu` global individual flags
pub const INDIV_GRAVITY: u32 = 1 << 0;
pub const INDIV_ELECTRIC: u32 = 1 << 1;
pub const INDIV_MAGNETIC: u32 = 1 << 2;
pub const INDIV_VORTEX: u32 = 1 << 3;
pub const INDIV_HARMONIC_TRAP: u32 = 1 << 4;

/// 64-byte primary particle state shared between CPU and WGSL compute/render shaders.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct ParticleGpu {
    /// `[x, y, z, radius]`
    pub pos_radius: [f32; 4],
    /// `[vx, vy, vz, inv_mass]`
    pub vel_inv_mass: [f32; 4],
    /// `[fx, fy, fz, potential_energy]`
    pub force_pot: [f32; 4],
    /// `[type_id, orig_id, cluster_id (u32::MAX = unassigned), flags]`
    pub meta: [u32; 4],
}

impl ParticleGpu {
    pub fn type_id(&self) -> u32 {
        self.meta[0]
    }

    pub fn orig_id(&self) -> u32 {
        self.meta[1]
    }

    pub fn cluster_id(&self) -> Option<u32> {
        let c = self.meta[2];
        if c == u32::MAX {
            None
        } else {
            Some(c)
        }
    }
}

/// 16-byte auxiliary per-particle state: unwrapped position for MSD and local coordination count.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct AuxParticleGpu {
    /// `[unwrapped_x, unwrapped_y, unwrapped_z, local_count]`
    pub unwrapped_local: [f32; 4],
}

/// 144-byte per-species properties and individual force parameters (all 16-byte aligned).
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct SpeciesGpu {
    pub color: [f32; 4],
    /// `[radius, mass, inv_mass, charge]`
    pub phys: [f32; 4],
    /// `[convert_to_type (-1 = none), indiv_flags, 0, 0]`
    pub convert_meta: [i32; 4],
    /// `[convert_chance, 0.0, 0.0, 0.0]`
    pub convert_params: [f32; 4],
    /// `[gx, gy, gz, vortex_inward_pull]`
    pub gravity_vec: [f32; 4],
    /// `[ex, ey, ez, 0.0]`
    pub electric_vec: [f32; 4],
    /// `[bx, by, bz, 0.0]`
    pub magnetic_vec: [f32; 4],
    /// `[cx, cy, cz, vortex_strength]`
    pub vortex_params: [f32; 4],
    /// `[tx, ty, tz, trap_k]`
    pub trap_params: [f32; 4],
}

/// 224-byte pairwise + Stillinger-Weber + bond visualization entry for `(type_a * N + type_b)`.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct PairInteractionGpu {
    /// `[flags, bond_style (0=Solid,1=Dashed,2=Glow), has_bond (0/1), 0]`
    pub meta: [u32; 4],
    /// `[lj_sigma, lj_epsilon, wca_sigma, wca_epsilon]`
    pub lj_wca: [f32; 4],
    /// `[morse_de, morse_a, morse_re, 0.0]`
    pub morse: [f32; 4],
    /// `[tersoff_A, tersoff_B, tersoff_lambda1, tersoff_lambda2]`
    pub tersoff_a: [f32; 4],
    /// `[tersoff_beta, tersoff_n, tersoff_cutoff_r, tersoff_cutoff_d]`
    pub tersoff_b: [f32; 4],
    /// `[yukawa_strength, yukawa_kappa, yukawa_cutoff, harmonic_k]`
    pub yukawa_harm: [f32; 4],
    /// `[harmonic_r0, harmonic_cutoff, gauss_a, gauss_sigma]`
    pub harm_gauss: [f32; 4],
    /// `[mie_sigma, mie_epsilon, mie_n, mie_m]`
    pub mie_gauss: [f32; 4],
    /// `[buck_a, buck_b, buck_c, gauss_r0]`
    pub buckingham: [f32; 4],
    /// `[sw_epsilon, sw_sigma, sw_a_cut, sw_big_a]`
    pub sw_two: [f32; 4],
    /// `[sw_big_b, sw_p, sw_q, sw_lambda]`
    pub sw_three: [f32; 4],
    /// `[sw_gamma, sw_cos_theta0, buck_r_min, 0.0]`
    pub sw_angle: [f32; 4],
    /// `[bond_cutoff, bond_radius, 0.0, 0.0]`
    pub bond_params: [f32; 4],
    /// `[r, g, b, a]`
    pub bond_color: [f32; 4],
}

/// 240-byte simulation uniform struct (every member is a 16-byte `[u32; 4]` or `[f32; 4]`).
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct SimUniformsGpu {
    /// `[nx, ny, nz, total_cells]`
    pub grid_cells: [u32; 4],
    /// `[particle_count, species_count, is_3d (0/1), boundary_mode (0=Periodic,1=SoftWall,2=Reflect)]`
    pub counts: [u32; 4],
    /// `[integrator_mode (0=Verlet,1=Langevin,2=Minimize), thermostat_mode (0=None,1=Berendsen,2=Langevin,3=NoseHoover), step_index, rng_seed]`
    pub modes: [u32; 4],
    /// `[brush_mode (0=Off,1=Attract,2=Repel,3=Vortex,4=Heat,5=Freeze), sw_enabled (0/1), local_count_needed (0/1), reaction_count]`
    pub flags: [u32; 4],
    /// `[width, height, depth (0 in 2D), min_cell_size]` (shaders derive per-axis cell widths as `box_size.xyz / grid_cells.xyz`)
    pub box_size: [f32; 4],
    /// `[dt, max_velocity, max_force, langevin_gamma]`
    pub step_params: [f32; 4],
    /// `[target_v2, target_strength, nose_hoover_xi, nose_hoover_q]`
    pub thermo_params: [f32; 4],
    /// `[wall_sigma, wall_epsilon, cutoff_r, cutoff_d]`
    pub wall_cutoff: [f32; 4],
    /// `[brush_x, brush_y, brush_z, brush_radius]`
    pub brush_pos: [f32; 4],
    /// `[brush_dx, brush_dy, brush_dz, brush_strength]`
    pub brush_dir: [f32; 4],
    /// `[gx, gy, gz, f32::from_bits(global_indiv_flags)]`
    pub global_gravity: [f32; 4],
    /// `[ex, ey, ez, global_vortex_inward]`
    pub global_efield: [f32; 4],
    /// `[bx, by, bz, 0.0]`
    pub global_bfield: [f32; 4],
    /// `[vx, vy, vz, global_vortex_strength]`
    pub global_vortex: [f32; 4],
    /// `[tx, ty, tz, global_trap_k]`
    pub global_trap: [f32; 4],
}

/// 16-byte GPU reduction output: `[sum_v2, sum_ke, sum_pe, sum_virial]`.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct GpuStatsOut {
    pub sum_v2: f32,
    pub sum_ke: f32,
    pub sum_pe: f32,
    pub sum_virial: f32,
}

/// 32-byte proximity pair reaction rule.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct ReactionRuleGpu {
    /// `[reactant_a, reactant_b, product_a, product_b]`
    pub types: [u32; 4],
    /// `[cutoff, probability, energy_barrier, 0.0]`
    pub params: [f32; 4],
}
