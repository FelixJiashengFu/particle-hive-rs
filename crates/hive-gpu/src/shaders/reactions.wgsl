// Chemical reactions: proximity-gated pair reactions (A + B -> C + D) with atomic claims
// plus spontaneous convertTo probabilistic transmutation.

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

struct SpeciesGpu {
    color: vec4<f32>,
    phys: vec4<f32>,
    convert_meta: vec4<i32>,
    convert_params: vec4<f32>,
    gravity_vec: vec4<f32>,
    electric_vec: vec4<f32>,
    magnetic_vec: vec4<f32>,
    vortex_params: vec4<f32>,
    trap_params: vec4<f32>,
};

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

fn pcg_hash(input: u32) -> u32 {
    var state = input * 747796405u + 2891336453u;
    var word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn rand_f32(seed: u32) -> f32 {
    return f32(pcg_hash(seed)) / 4294967296.0;
}

fn wrap_i32(v: i32, n: i32) -> i32 {
    let nu = u32(n);
    if (v < 0) {
        return n - 1 - i32(u32(-(v + 1)) % nu);
    }
    return i32(u32(v) % nu);
}

fn wrap_coord(x: f32, size: f32) -> f32 {
    let s = max(size, 1e-3);
    let w = x - floor(x / s) * s;
    return clamp(w, 0.0, max(s - 1e-6, 0.0));
}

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
    let rxn_count = uniforms.flags.w;
    if (rxn_count == 0u) {
        return;
    }

    let pi = particles_in[id];
    let ti = pi.p_meta.x;
    let is_3d = uniforms.counts.z != 0u;
    let boundary = uniforms.counts.w;
    let nx = max(uniforms.grid_cells.x, 1u);
    let ny = max(uniforms.grid_cells.y, 1u);
    let nz = max(uniforms.grid_cells.z, 1u);
    let bx = max(uniforms.box_size.x, 1e-3);
    let by = max(uniforms.box_size.y, 1e-3);
    let bz = select(1.0, max(uniforms.box_size.z, 1e-3), is_3d);
    let cell_x = bx / f32(nx);
    let cell_y = by / f32(ny);
    let cell_z = bz / f32(nz);

    var px = pi.pos_radius.x;
    var py = pi.pos_radius.y;
    var pz = pi.pos_radius.z;
    if (boundary == 0u) {
        px = wrap_coord(px, bx);
        py = wrap_coord(py, by);
        if (is_3d) {
            pz = wrap_coord(pz, bz);
        }
    }
    let cx = clamp(i32(floor(px / cell_x)), 0, i32(nx) - 1);
    let cy = clamp(i32(floor(py / cell_y)), 0, i32(ny) - 1);
    let cz = select(0, clamp(i32(floor(pz / cell_z)), 0, i32(nz) - 1), is_3d);

    let dx_min = select(-1, 0, boundary == 0u && nx < 3u);
    let dx_max = select(1, i32(nx) - 1, boundary == 0u && nx < 3u);
    let dy_min = select(-1, 0, boundary == 0u && ny < 3u);
    let dy_max = select(1, i32(ny) - 1, boundary == 0u && ny < 3u);
    let dz_min = select(0, select(-1, 0, boundary == 0u && nz < 3u), is_3d);
    let dz_max = select(0, select(1, i32(nz) - 1, boundary == 0u && nz < 3u), is_3d);

    let step_idx = uniforms.modes.z;
    let rng_seed = uniforms.modes.w;
    var salt = 1u;

    for (var dz = dz_min; dz <= dz_max; dz += 1) {
        var ncz = cz + dz;
        if (is_3d) {
            if (boundary == 0u) { ncz = wrap_i32(ncz, i32(nz)); }
            else if (ncz < 0 || ncz >= i32(nz)) { continue; }
        } else {
            ncz = 0;
        }
        for (var dy = dy_min; dy <= dy_max; dy += 1) {
            var ncy = cy + dy;
            if (boundary == 0u) { ncy = wrap_i32(ncy, i32(ny)); }
            else if (ncy < 0 || ncy >= i32(ny)) { continue; }
            for (var dx = dx_min; dx <= dx_max; dx += 1) {
                var ncx = cx + dx;
                if (boundary == 0u) { ncx = wrap_i32(ncx, i32(nx)); }
                else if (ncx < 0 || ncx >= i32(nx)) { continue; }
                let cid = (u32(ncz) * ny + u32(ncy)) * nx + u32(ncx);
                let start = cell_offsets[cid];
                let end = start + cell_counts[cid];
                for (var j = start; j < end; j += 1u) {
                    // Canonical id < j order prevents claim cycles
                    if (j <= id) {
                        continue;
                    }
                    let pj = particles_in[j];
                    let tj = pj.p_meta.x;

                    var dr = pi.pos_radius.xyz - pj.pos_radius.xyz;
                    if (!is_3d) {
                        dr.z = 0.0;
                    }
                    if (boundary == 0u) {
                        dr.x -= round(dr.x / bx) * bx;
                        dr.y -= round(dr.y / by) * by;
                        if (is_3d) {
                            dr.z -= round(dr.z / bz) * bz;
                        }
                    }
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
