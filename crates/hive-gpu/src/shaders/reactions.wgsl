// Chemical reactions: proximity-gated pair reactions (A + B -> C + D) with atomic claims
// plus spontaneous convertTo probabilistic transmutation.

// #include "common/sim_types.wgsl"
// #include "common_physics.wgsl"
// #include "common/grid_neighbors.wgsl"

struct ReactionRuleGpu {
    types: vec4<u32>,  // [reactant_a, reactant_b, product_a, product_b]
    params: vec4<f32>, // [cutoff, probability, energy_barrier, 0.0]
};

@group(0) @binding(0) var<uniform> uniforms: SimUniformsGpu;
@group(0) @binding(1) var<storage, read> particles_in: array<ParticleGpu>;
@group(0) @binding(2) var<storage, read_write> particles_out: array<ParticleGpu>;
@group(0) @binding(3) var<storage, read> species: array<SpeciesGpu>;
@group(0) @binding(4) var<storage, read> reactions: array<ReactionRuleGpu>;
@group(0) @binding(5) var<storage, read> cell_offsets: array<u32>;
@group(0) @binding(6) var<storage, read> cell_counts: array<u32>;
@group(0) @binding(7) var<storage, read_write> claims: array<atomic<u32>>;

@compute @workgroup_size(64, 1, 1)
fn zero_claims(@builtin(global_invocation_id) gid: vec3<u32>) {
    let id = gid.x;
    if (id >= uniforms.counts.x) {
        return;
    }
    atomicStore(&claims[id], 0u);
}

@compute @workgroup_size(64, 1, 1)
fn apply_pair_reactions(@builtin(global_invocation_id) gid: vec3<u32>) {
    let id = gid.x;
    if (id >= uniforms.counts.x) {
        return;
    }
    let rxn_count = min(uniforms.flags.w, arrayLength(&reactions));
    if (rxn_count == 0u) {
        return;
    }

    let pi = particles_in[id];
    let ti = pi.p_meta.x;
    let is_3d = uniforms.counts.z != 0u;
    let boundary = uniforms.counts.w;
    let grid_cells = vec3<u32>(
        max(uniforms.grid_cells.x, 1u),
        max(uniforms.grid_cells.y, 1u),
        max(uniforms.grid_cells.z, 1u),
    );
    let g = max(uniforms.box_size.w, 1e-3);

    let cell = grid_cell_coord(pi.pos_radius.xyz, grid_cells, g, is_3d);
    let nr = grid_neighbor_range(grid_cells, boundary, is_3d);

    let step_idx = uniforms.modes.z;
    let rng_seed = uniforms.modes.w;
    var salt = 1u;

    for (var dz = nr.min_off.z; dz <= nr.max_off.z; dz += 1) {
        let ncz = select(0, grid_resolve_axis(cell.z + dz, grid_cells.z, boundary), is_3d);
        if (ncz < 0) { continue; }
        for (var dy = nr.min_off.y; dy <= nr.max_off.y; dy += 1) {
            let ncy = grid_resolve_axis(cell.y + dy, grid_cells.y, boundary);
            if (ncy < 0) { continue; }
            for (var dx = nr.min_off.x; dx <= nr.max_off.x; dx += 1) {
                let ncx = grid_resolve_axis(cell.x + dx, grid_cells.x, boundary);
                if (ncx < 0) { continue; }
                let cid = grid_cell_id(vec3<i32>(ncx, ncy, ncz), grid_cells);
                let start = cell_offsets[cid];
                let end = start + cell_counts[cid];
                for (var j = start; j < end; j += 1u) {
                    // Canonical id < j order prevents claim cycles
                    if (j <= id) {
                        continue;
                    }
                    let pj = particles_in[j];
                    let tj = pj.p_meta.x;

                    let dr = min_image_delta(pi.pos_radius.xyz, pj.pos_radius.xyz, uniforms.box_size.xyz, boundary, is_3d);
                    let d2 = dot(dr, dr);

                    for (var r_idx = 0u; r_idx < rxn_count; r_idx += 1u) {
                        let rxn = reactions[r_idx];
                        let ra = rxn.types.x;
                        let rb = rxn.types.y;
                        var prod_i = 0u;
                        var prod_j = 0u;
                        var matched = false;
                        if (ti == ra && tj == rb) {
                            prod_i = rxn.types.z;
                            prod_j = rxn.types.w;
                            matched = true;
                        } else if (ti == rb && tj == ra) {
                            prod_i = rxn.types.w;
                            prod_j = rxn.types.z;
                            matched = true;
                        }
                        if (!matched) {
                            continue;
                        }
                        let cutoff = rxn.params.x;
                        if (d2 > cutoff * cutoff) {
                            continue;
                        }
                        // Optional kinetic energy barrier check
                        let barrier = rxn.params.z;
                        if (barrier > 0.0) {
                            let dv = pi.vel_inv_mass.xyz - pj.vel_inv_mass.xyz;
                            let ke_rel = 0.25 * dot(dv, dv);
                            if (ke_rel < barrier) {
                                continue;
                            }
                        }

                        salt += 1u;
                        let u = rand_f32(pi.p_meta.y ^ (pj.p_meta.y * 1664525u) ^ (step_idx * 747796405u) ^ rng_seed ^ salt);
                        if (u > rxn.params.y) {
                            continue;
                        }

                        let c_i = atomicCompareExchangeWeak(&claims[id], 0u, 1u);
                        if (!c_i.exchanged) {
                            return;
                        }
                        let c_j = atomicCompareExchangeWeak(&claims[j], 0u, 1u);
                        if (!c_j.exchanged) {
                            atomicStore(&claims[id], 0u);
                            continue;
                        }

                        // Both claimed exclusively: mutate types, radii, inv_mass
                        let sp_i = species[prod_i];
                        let sp_j = species[prod_j];
                        var out_i = pi;
                        out_i.p_meta.x = prod_i;
                        out_i.pos_radius.w = sp_i.phys.x;
                        out_i.vel_inv_mass.w = sp_i.phys.z;
                        particles_out[id] = out_i;

                        var out_j = pj;
                        out_j.p_meta.x = prod_j;
                        out_j.pos_radius.w = sp_j.phys.x;
                        out_j.vel_inv_mass.w = sp_j.phys.z;
                        particles_out[j] = out_j;
                        return;
                    }
                }
            }
        }
    }
}

@compute @workgroup_size(64, 1, 1)
fn apply_convert_to(@builtin(global_invocation_id) gid: vec3<u32>) {
    let id = gid.x;
    if (id >= uniforms.counts.x) {
        return;
    }
    if (atomicLoad(&claims[id]) != 0u) {
        return;
    }
    var p = particles_out[id];
    let tid = p.p_meta.x;
    if (tid >= uniforms.counts.y) {
        return;
    }
    let sp = species[tid];
    let conv_target = sp.convert_meta.x;
    if (conv_target < 0) {
        return;
    }
    let target_u = u32(conv_target);
    if (target_u >= uniforms.counts.y) {
        return;
    }
    let chance = sp.convert_params.x;
    if (chance <= 0.0) {
        return;
    }
    let u = rand_f32(p.p_meta.y ^ (uniforms.modes.z * 2654435761u) ^ uniforms.modes.w ^ 0x6c078965u);
    if (u <= chance) {
        let sp_new = species[target_u];
        p.p_meta.x = target_u;
        p.pos_radius.w = sp_new.phys.x;
        p.vel_inv_mass.w = sp_new.phys.z;
        particles_out[id] = p;
    }
}
