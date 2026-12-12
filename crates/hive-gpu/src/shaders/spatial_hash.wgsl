// Spatial hash grid binning and scatter-sort into contiguous cell-ordered double buffers.

// #include "common/sim_types.wgsl"
// #include "common/grid_neighbors.wgsl"

@group(0) @binding(0) var<uniform> uniforms: SimUniformsGpu;
@group(0) @binding(1) var<storage, read> particles_src: array<ParticleGpu>;
@group(0) @binding(2) var<storage, read> aux_src: array<AuxParticleGpu>;
@group(0) @binding(3) var<storage, read_write> cell_counts: array<atomic<u32>>;
@group(0) @binding(4) var<storage, read> cell_offsets: array<u32>;
@group(0) @binding(5) var<storage, read_write> cell_cursor: array<atomic<u32>>;
@group(0) @binding(6) var<storage, read_write> particles_dst: array<ParticleGpu>;
@group(0) @binding(7) var<storage, read_write> aux_dst: array<AuxParticleGpu>;

fn cell_index_for_pos(pos: vec3<f32>) -> u32 {
    let cells = max(uniforms.grid_cells.xyz, vec3<u32>(1u));
    let coord = grid_cell_coord(pos, cells, uniforms.box_size.xyz, uniforms.counts.w, uniforms.counts.z != 0u);
    return grid_cell_id(coord, cells);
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
