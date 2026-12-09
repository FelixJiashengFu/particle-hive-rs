// Dynamic GPU bond extraction over 3^d spatial-hash cells with atomic indirect draw args.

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

struct VisualUniformsGpu {
    modes: vec4<u32>,
    select_meta: vec4<u32>,
    range_params: vec4<f32>,
    lighting: vec4<f32>,
    bg_color: vec4<f32>,
};

struct ParticleGpu {
    pos_radius: vec4<f32>,
    vel_inv_mass: vec4<f32>,
    force_pot: vec4<f32>,
    p_meta: vec4<u32>,
};

struct PairInteractionGpu {
    p_meta: vec4<u32>,
    lj_wca: vec4<f32>,
    morse: vec4<f32>,
    tersoff_a: vec4<f32>,
    tersoff_b: vec4<f32>,
    yukawa_harm: vec4<f32>,
    harm_gauss: vec4<f32>,
    mie_gauss: vec4<f32>,
    buckingham: vec4<f32>,
    sw_two: vec4<f32>,
    sw_three: vec4<f32>,
    sw_angle: vec4<f32>,
    bond_params: vec4<f32>,
    bond_color: vec4<f32>,
};

struct BondInstanceGpu {
    pos_a_rad: vec4<f32>,
    pos_b_style: vec4<f32>,
    color: vec4<f32>,
};

struct DrawIndirectArgsAtomic {
    vertex_count: u32,
    instance_count: atomic<u32>,
    first_vertex: u32,
    first_instance: u32,
};

@group(0) @binding(0) var<uniform> uniforms: SimUniformsGpu;
@group(0) @binding(1) var<uniform> visual: VisualUniformsGpu;
@group(0) @binding(2) var<storage, read> particles: array<ParticleGpu>;
@group(0) @binding(3) var<storage, read> pair_table: array<PairInteractionGpu>;
@group(0) @binding(4) var<storage, read> cell_offsets: array<u32>;
@group(0) @binding(5) var<storage, read> cell_counts: array<u32>;
@group(0) @binding(6) var<storage, read_write> bond_instances: array<BondInstanceGpu>;
@group(0) @binding(7) var<storage, read_write> bond_indirect: DrawIndirectArgsAtomic;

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

@compute @workgroup_size(1, 1, 1)
fn reset_bond_indirect() {
    bond_indirect.vertex_count = 72u; // 12-sided cylinder (12 * 6 vertices)
    atomicStore(&bond_indirect.instance_count, 0u);
    bond_indirect.first_vertex = 0u;
    bond_indirect.first_instance = 0u;
}

@compute @workgroup_size(64, 1, 1)
fn extract_bonds(@builtin(global_invocation_id) gid: vec3<u32>) {
    let id = gid.x;
    if (id >= uniforms.counts.x) {
        return;
    }
    if (visual.modes.z == 0u) {
        return;
    }

    let pi = particles[id];
    let is_3d = uniforms.counts.z != 0u;
    let boundary = uniforms.counts.w;
    let num_species = max(uniforms.counts.y, 1u);
    let nx = max(uniforms.grid_cells.x, 1u);
    let ny = max(uniforms.grid_cells.y, 1u);
    let nz = max(uniforms.grid_cells.z, 1u);
    let bx = max(uniforms.box_size.x, 1e-3);
    let by = max(uniforms.box_size.y, 1e-3);
    let bz = select(1.0, max(uniforms.box_size.z, 1e-3), is_3d);
    let cell_x = bx / f32(nx);
    let cell_y = by / f32(ny);
    let cell_z = bz / f32(nz);
    let max_bonds = visual.select_meta.z;
    let rad_scale = max(visual.range_params.w, 0.1);

    let pos_i = pi.pos_radius.xyz;
    let type_i = pi.p_meta.x;
    var px = pos_i.x;
    var py = pos_i.y;
    var pz = pos_i.z;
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
                    if (j <= id) {
                        continue;
                    }
                    let pj = particles[j];
                    let entry = pair_table[type_i * num_species + pj.p_meta.x];
                    if (entry.p_meta.z == 0u) {
                        continue;
                    }
                    let cutoff = entry.bond_params.x;
                    if (cutoff <= 0.0) {
                        continue;
                    }
                    // Use raw world delta so bonds spanning periodic wrap edges are omitted cleanly
                    var d = pj.pos_radius.xyz - pos_i;
                    if (!is_3d) {
                        d.z = 0.0;
                    }
                    let d2 = dot(d, d);
                    if (d2 < 1e-10 || d2 > cutoff * cutoff) {
                        continue;
                    }
                    let slot = atomicAdd(&bond_indirect.instance_count, 1u);
                    if (slot < max_bonds) {
                        var b_pos_a = pos_i;
                        var b_pos_b = pj.pos_radius.xyz;
                        if (!is_3d) {
                            b_pos_a.z = 0.0;
                            b_pos_b.z = 0.0;
                        }
                        bond_instances[slot] = BondInstanceGpu(
                            vec4<f32>(b_pos_a, entry.bond_params.y * rad_scale),
                            vec4<f32>(b_pos_b, bitcast<f32>(entry.p_meta.y)),
                            entry.bond_color
                        );
                    }
                }
            }
        }
    }
}

@compute @workgroup_size(1, 1, 1)
fn clamp_bond_indirect() {
    let max_bonds = visual.select_meta.z;
    let cnt = atomicLoad(&bond_indirect.instance_count);
    if (cnt > max_bonds) {
        atomicStore(&bond_indirect.instance_count, max_bonds);
    }
}
