// Smooth coordination number (local_count) computed over 3^d neighbor cells (MIC-aware).
// Dispatched when Tersoff, Stillinger-Weber, or Neighbors coloring is active.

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
@group(0) @binding(1) var<storage, read> particles: array<ParticleGpu>;
@group(0) @binding(2) var<storage, read_write> aux: array<AuxParticleGpu>;
@group(0) @binding(3) var<storage, read> cell_offsets: array<u32>;
@group(0) @binding(4) var<storage, read> cell_counts: array<u32>;

fn tersoff_fc(r: f32, cutoff_r: f32, cutoff_d: f32) -> f32 {
    let d = max(cutoff_d, 1e-5);
    let lower = cutoff_r - d;
    let upper = cutoff_r + d;
    if (r <= lower) {
        return 1.0;
    } else if (r >= upper) {
        return 0.0;
    } else {
        let arg = 1.57079632679 * (r - cutoff_r) / d;
        return 0.5 - 0.5 * sin(arg);
    }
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
fn compute_local_count(@builtin(global_invocation_id) gid: vec3<u32>) {
    let id = gid.x;
    if (id >= uniforms.counts.x) {
        return;
    }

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

    let cutoff_r = uniforms.wall_cutoff.z;
    let cutoff_d = uniforms.wall_cutoff.w;

    let pos_i = particles[id].pos_radius.xyz;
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

    var count_acc = 0.0;

    for (var dz = dz_min; dz <= dz_max; dz += 1) {
        var ncz = cz + dz;
        if (is_3d) {
            if (boundary == 0u) {
                ncz = wrap_i32(ncz, i32(nz));
            } else if (ncz < 0 || ncz >= i32(nz)) {
                continue;
            }
        } else {
            ncz = 0;
        }
        for (var dy = dy_min; dy <= dy_max; dy += 1) {
            var ncy = cy + dy;
            if (boundary == 0u) {
                ncy = wrap_i32(ncy, i32(ny));
            } else if (ncy < 0 || ncy >= i32(ny)) {
                continue;
            }
            for (var dx = dx_min; dx <= dx_max; dx += 1) {
                var ncx = cx + dx;
                if (boundary == 0u) {
                    ncx = wrap_i32(ncx, i32(nx));
                } else if (ncx < 0 || ncx >= i32(nx)) {
                    continue;
                }
                let cid = (u32(ncz) * ny + u32(ncy)) * nx + u32(ncx);
                let start = cell_offsets[cid];
                let cnt = cell_counts[cid];
                let end = start + cnt;
                for (var j = start; j < end; j += 1u) {
                    if (j == id) {
                        continue;
                    }
                    var dr = pos_i - particles[j].pos_radius.xyz;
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
                    if (d2 < 1e-10) {
                        continue;
                    }
                    let r = sqrt(d2);
                    count_acc += tersoff_fc(r, cutoff_r, cutoff_d);
                }
            }
        }
    }

    aux[id].unwrapped_local.w = count_acc;
}
