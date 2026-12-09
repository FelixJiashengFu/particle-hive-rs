// Spatial hash grid binning and scatter-sort into contiguous cell-ordered double buffers.

struct SimUniformsGpu {
    grid_cells: vec4<u32>,
    counts: vec4<u32>,
    modes: vec4<u32>,
    flags: vec4<u32>,
    box_size: vec4<f32>,
    step_params: vec4<f32>,
    thermo_params: vec4<f32>,
    wall_cutoff: vec4<f32>,
    brush_pos: vec4<f32>,
    brush_dir: vec4<f32>,
    global_gravity: vec4<f32>,
    global_efield: vec4<f32>,
    global_bfield: vec4<f32>,
    global_vortex: vec4<f32>,
    global_trap: vec4<f32>,
};

struct ParticleGpu {
    pos_radius: vec4<f32>,
    vel_inv_mass: vec4<f32>,
    force_pot: vec4<f32>,
    p_meta: vec4<u32>,
};

struct AuxParticleGpu {
    unwrapped_local: vec4<f32>,
};

@group(0) @binding(0) var<uniform> uniforms: SimUniformsGpu;
@group(0) @binding(1) var<storage, read> particles_src: array<ParticleGpu>;
@group(0) @binding(2) var<storage, read> aux_src: array<AuxParticleGpu>;
@group(0) @binding(3) var<storage, read_write> cell_counts: array<atomic<u32>>;
@group(0) @binding(4) var<storage, read> cell_offsets: array<u32>;
@group(0) @binding(5) var<storage, read_write> cell_cursor: array<atomic<u32>>;
@group(0) @binding(6) var<storage, read_write> particles_dst: array<ParticleGpu>;
@group(0) @binding(7) var<storage, read_write> aux_dst: array<AuxParticleGpu>;

fn wrap_coord(x: f32, size: f32) -> f32 {
    let s = max(size, 1e-3);
    let w = x - floor(x / s) * s;
    return clamp(w, 0.0, max(s - 1e-6, 0.0));
}

fn cell_index_for_pos(pos: vec3<f32>) -> u32 {
    let nx = max(uniforms.grid_cells.x, 1u);
    let ny = max(uniforms.grid_cells.y, 1u);
    let nz = max(uniforms.grid_cells.z, 1u);
    let is_3d = uniforms.counts.z != 0u;
    let boundary = uniforms.counts.w;
    let bx = max(uniforms.box_size.x, 1e-3);
    let by = max(uniforms.box_size.y, 1e-3);
    let bz = select(1.0, max(uniforms.box_size.z, 1e-3), is_3d);
    let cell_x = bx / f32(nx);
    let cell_y = by / f32(ny);
    let cell_z = bz / f32(nz);

    var px = pos.x;
    var py = pos.y;
    var pz = pos.z;
    if (boundary == 0u) {
        px = wrap_coord(px, bx);
        py = wrap_coord(py, by);
        if (is_3d) {
            pz = wrap_coord(pz, bz);
        }
    }

    let cx = clamp(i32(floor(px / cell_x)), 0, i32(nx) - 1);
    let cy = clamp(i32(floor(py / cell_y)), 0, i32(ny) - 1);
    var cz = 0;
    if (is_3d) {
        cz = clamp(i32(floor(pz / cell_z)), 0, i32(nz) - 1);
    }
    return (u32(cz) * ny + u32(cy)) * nx + u32(cx);
}

@compute @workgroup_size(64, 1, 1)
fn zero_cells(@builtin(global_invocation_id) gid: vec3<u32>) {
    let cid = gid.x;
    if (cid >= uniforms.grid_cells.w) {
        return;
    }
    atomicStore(&cell_counts[cid], 0u);
    atomicStore(&cell_cursor[cid], 0u);
}

@compute @workgroup_size(64, 1, 1)
fn count_cells(@builtin(global_invocation_id) gid: vec3<u32>) {
    let id = gid.x;
    if (id >= uniforms.counts.x) {
        return;
    }
    let pos = particles_src[id].pos_radius.xyz;
    let cid = cell_index_for_pos(pos);
    atomicAdd(&cell_counts[cid], 1u);
}

@compute @workgroup_size(64, 1, 1)
fn scatter_particles(@builtin(global_invocation_id) gid: vec3<u32>) {
    let id = gid.x;
    if (id >= uniforms.counts.x) {
        return;
    }
    let p = particles_src[id];
    let a = aux_src[id];
    let cid = cell_index_for_pos(p.pos_radius.xyz);
    let local_idx = atomicAdd(&cell_cursor[cid], 1u);
    let dst_idx = cell_offsets[cid] + local_idx;
    if (dst_idx < uniforms.counts.x) {
        particles_dst[dst_idx] = p;
        aux_dst[dst_idx] = a;
    }
}
