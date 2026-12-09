// GPU particle colorizer supporting all 7 coloring modes and 6 scientific colormaps
// with GPU workgroup min/max auto-ranging.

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
    modes: vec4<u32>,        // [color_mode, colormap, show_bonds, show_hidden_sites]
    select_meta: vec4<u32>,  // [selected_orig_id, has_selected, max_bonds, 0]
    range_params: vec4<f32>, // [color_min, color_max, use_manual_range, bond_radius_scale]
    lighting: vec4<f32>,     // [ambient, fog_strength, sphere_scale, cam_distance]
    bg_color: vec4<f32>,
    filter_meta: vec4<u32>,  // [species_lo, species_hi, filter_flags, isolate_cluster_id]
    filter_bounds: vec4<f32>,// [scalar_min, scalar_max, brush_min, brush_max]
    slab_min: vec4<f32>,     // [min_x, min_y, min_z, 0]
    slab_max: vec4<f32>,     // [max_x, max_y, max_z, 0]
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

struct ThermoStateGpu {
    state: vec4<f32>,
    bounds: vec4<f32>, // [min_val, max_val, 0, 0]
};

@group(0) @binding(0) var<uniform> uniforms: SimUniformsGpu;
@group(0) @binding(1) var<uniform> visual: VisualUniformsGpu;
@group(0) @binding(2) var<storage, read> particles: array<ParticleGpu>;
@group(0) @binding(3) var<storage, read> aux: array<AuxParticleGpu>;
@group(0) @binding(4) var<storage, read> species: array<SpeciesGpu>;
@group(0) @binding(5) var<storage, read> order_params: array<f32>;
@group(0) @binding(6) var<storage, read_write> thermo_state: ThermoStateGpu;
@group(0) @binding(7) var<storage, read_write> particle_colors: array<vec4<f32>>;
@group(0) @binding(8) var<storage, read_write> partial_minmax: array<vec2<f32>>;

var<workgroup> smin: array<f32, 256>;
var<workgroup> smax: array<f32, 256>;

fn scalar_metric(id: u32, mode: u32) -> f32 {
    let p = particles[id];
    if (mode == 1u) {
        return length(p.vel_inv_mass.xyz);
    } else if (mode == 2u) {
        return length(p.force_pot.xyz);
    } else if (mode == 3u) {
        return p.force_pot.w;
    } else if (mode == 4u) {
        return aux[id].unwrapped_local.w;
    } else if (mode == 6u) {
        let oid = p.p_meta.y;
        return order_params[oid];
    }
    return 0.0;
}

fn eval_ramp(stops: array<vec3<f32>, 6>, t: f32) -> vec3<f32> {
    let x = clamp(t, 0.0, 1.0) * 5.0;
    let idx = min(u32(floor(x)), 4u);
    let f = x - f32(idx);
    return mix(stops[idx], stops[idx + 1u], f);
}

fn eval_colormap(cmap: u32, t: f32) -> vec3<f32> {
    if (cmap == 0u) {
        let s = array<vec3<f32>, 6>(
            vec3<f32>(0.001, 0.000, 0.014),
            vec3<f32>(0.258, 0.039, 0.406),
            vec3<f32>(0.578, 0.148, 0.404),
            vec3<f32>(0.865, 0.317, 0.226),
            vec3<f32>(0.988, 0.645, 0.039),
            vec3<f32>(0.988, 0.998, 0.645)
        );
        return eval_ramp(s, t);
    } else if (cmap == 1u) {
        let s = array<vec3<f32>, 6>(
            vec3<f32>(0.267, 0.005, 0.329),
            vec3<f32>(0.283, 0.141, 0.458),
            vec3<f32>(0.207, 0.372, 0.553),
            vec3<f32>(0.128, 0.567, 0.551),
            vec3<f32>(0.369, 0.789, 0.383),
            vec3<f32>(0.993, 0.906, 0.144)
        );
        return eval_ramp(s, t);
    } else if (cmap == 2u) {
        let s = array<vec3<f32>, 6>(
            vec3<f32>(0.050, 0.030, 0.528),
            vec3<f32>(0.417, 0.001, 0.658),
            vec3<f32>(0.693, 0.165, 0.565),
            vec3<f32>(0.881, 0.393, 0.383),
            vec3<f32>(0.988, 0.653, 0.211),
            vec3<f32>(0.940, 0.975, 0.131)
        );
        return eval_ramp(s, t);
    } else if (cmap == 3u) {
        let s = array<vec3<f32>, 6>(
            vec3<f32>(0.001, 0.000, 0.014),
            vec3<f32>(0.233, 0.059, 0.438),
            vec3<f32>(0.549, 0.161, 0.506),
            vec3<f32>(0.870, 0.289, 0.407),
            vec3<f32>(0.994, 0.624, 0.427),
            vec3<f32>(0.987, 0.991, 0.749)
        );
        return eval_ramp(s, t);
    } else if (cmap == 4u) {
        let s = array<vec3<f32>, 6>(
            vec3<f32>(0.190, 0.072, 0.232),
            vec3<f32>(0.172, 0.470, 0.937),
            vec3<f32>(0.101, 0.855, 0.641),
            vec3<f32>(0.642, 0.989, 0.235),
            vec3<f32>(0.985, 0.533, 0.114),
            vec3<f32>(0.480, 0.018, 0.010)
        );
        return eval_ramp(s, t);
    } else {
        let s = array<vec3<f32>, 6>(
            vec3<f32>(0.230, 0.299, 0.754),
            vec3<f32>(0.440, 0.573, 0.949),
            vec3<f32>(0.672, 0.780, 0.992),
            vec3<f32>(0.865, 0.865, 0.865),
            vec3<f32>(0.958, 0.604, 0.482),
            vec3<f32>(0.706, 0.016, 0.150)
        );
        return eval_ramp(s, t);
    }
}

@compute @workgroup_size(256, 1, 1)
fn reduce_metric_minmax(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_id) lid_vec: vec3<u32>,
    @builtin(workgroup_id) wg_vec: vec3<u32>,
) {
    let lid = lid_vec.x;
    let id = gid.x;
    let mode = visual.modes.x;

    var lo = 1e30;
    var hi = -1e30;
    if (id < uniforms.counts.x) {
        let v = scalar_metric(id, mode);
        lo = v;
        hi = v;
    }
    smin[lid] = lo;
    smax[lid] = hi;
    workgroupBarrier();

    for (var s = 128u; s > 0u; s = s >> 1u) {
        if (lid < s) {
            smin[lid] = min(smin[lid], smin[lid + s]);
            smax[lid] = max(smax[lid], smax[lid + s]);
        }
        workgroupBarrier();
    }

    if (lid == 0u) {
        partial_minmax[wg_vec.x] = vec2<f32>(smin[0], smax[0]);
    }
}

@compute @workgroup_size(256, 1, 1)
fn finalize_metric_minmax(@builtin(local_invocation_id) lid_vec: vec3<u32>) {
    let lid = lid_vec.x;
    let n = uniforms.counts.x;
    let num_partials = select(1u, (n + 255u) / 256u, n > 0u);
    var lo = 1e30;
    var hi = -1e30;
    if (n > 0u) {
        for (var i = lid; i < num_partials; i += 256u) {
            let p = partial_minmax[i];
            lo = min(lo, p.x);
            hi = max(hi, p.y);
        }
    } else {
        lo = 0.0;
        hi = 1.0;
    }
    smin[lid] = lo;
    smax[lid] = hi;
    workgroupBarrier();

    for (var s = 128u; s > 0u; s = s >> 1u) {
        if (lid < s) {
            smin[lid] = min(smin[lid], smin[lid + s]);
            smax[lid] = max(smax[lid], smax[lid + s]);
        }
        workgroupBarrier();
    }

    if (lid == 0u) {
        thermo_state.bounds = vec4<f32>(smin[0], smax[0], 0.0, 0.0);
    }
}

fn species_visible(tid: u32) -> bool {
    if (tid >= 64u) {
        return true;
    }
    if (tid < 32u) {
        return ((visual.filter_meta.x >> tid) & 1u) != 0u;
    }
    return ((visual.filter_meta.y >> (tid - 32u)) & 1u) != 0u;
}

fn in_slab(pos: vec3<f32>) -> bool {
    let mask = (visual.filter_meta.z >> 4u) & 7u;
    if ((mask & 1u) != 0u && (pos.x < visual.slab_min.x || pos.x > visual.slab_max.x)) {
        return false;
    }
    if ((mask & 2u) != 0u && (pos.y < visual.slab_min.y || pos.y > visual.slab_max.y)) {
        return false;
    }
    if ((mask & 4u) != 0u && (pos.z < visual.slab_min.z || pos.z > visual.slab_max.z)) {
        return false;
    }
    return true;
}

fn cluster_visible(cid: u32) -> bool {
    let flags = visual.filter_meta.z;
    if (((flags >> 2u) & 1u) != 0u && cid == 0xFFFFFFFFu) {
        return false;
    }
    if (((flags >> 3u) & 1u) != 0u && cid != visual.filter_meta.w) {
        return false;
    }
    return true;
}

fn matches_plot_brush(p: ParticleGpu) -> bool {
    let bmode = (visual.filter_meta.z >> 8u) & 15u;
    let bmin = visual.filter_bounds.z;
    let bmax = visual.filter_bounds.w;
    if (bmode == 1u) {
        let spd = length(p.vel_inv_mass.xyz);
        return spd >= bmin && spd <= bmax;
    } else if (bmode == 2u) {
        let cid = p.p_meta.z;
        if (cid == 0xFFFFFFFFu || bmin > bmax) {
            return false;
        }
        let cid_f = f32(cid);
        return cid_f >= bmin && cid_f <= bmax;
    } else if (bmode == 3u) {
        return p.pos_radius.x >= bmin && p.pos_radius.x <= bmax;
    } else if (bmode == 4u) {
        return p.pos_radius.y >= bmin && p.pos_radius.y <= bmax;
    } else if (bmode == 5u) {
        return p.pos_radius.z >= bmin && p.pos_radius.z <= bmax;
    }
    return false;
}

@compute @workgroup_size(64, 1, 1)
fn write_colors(@builtin(global_invocation_id) gid: vec3<u32>) {
    let id = gid.x;
    if (id >= uniforms.counts.x) {
        return;
    }
    let p = particles[id];
    let mode = visual.modes.x;
    let cmap = visual.modes.y;
    let show_hidden = visual.modes.w != 0u;

    if (!species_visible(p.p_meta.x) || !in_slab(p.pos_radius.xyz) || !cluster_visible(p.p_meta.z)) {
        particle_colors[id] = vec4<f32>(0.0, 0.0, 0.0, 0.0);
        return;
    }

    var col = vec4<f32>(1.0, 1.0, 1.0, 1.0);
    var should_dim = false;

    if (p.pos_radius.w <= 0.0 && show_hidden) {
        col = vec4<f32>(0.25, 0.85, 1.0, 0.45);
    } else if (mode == 0u) {
        let tid = p.p_meta.x;
        if (tid < uniforms.counts.y) {
            col = species[tid].color;
        }
    } else if (mode == 5u) {
        let cid = p.p_meta.z;
        if (cid == 0xFFFFFFFFu) {
            col = vec4<f32>(0.28, 0.32, 0.38, 0.80);
        } else {
            let t = fract(f32(cid + 1u) * 0.61803398875);
            col = vec4<f32>(eval_colormap(cmap, t), 1.0);
        }
    } else {
        var min_v = thermo_state.bounds.x;
        var max_v = thermo_state.bounds.y;
        if (mode == 6u && visual.range_params.z < 0.5 && min_v >= 0.0 && max_v <= 1.0) {
            min_v = 0.0;
            max_v = 1.0;
        }
        if (visual.range_params.z >= 0.5) {
            min_v = visual.range_params.x;
            max_v = visual.range_params.y;
        }
        let span = max(max_v - min_v, 1e-5);
        let val = scalar_metric(id, mode);
        let scalar_mode = visual.filter_meta.z & 3u;
        if (scalar_mode != 0u && (val < visual.filter_bounds.x || val > visual.filter_bounds.y)) {
            if (scalar_mode == 1u) {
                particle_colors[id] = vec4<f32>(0.0, 0.0, 0.0, 0.0);
                return;
            } else if (scalar_mode == 2u) {
                should_dim = true;
            }
        }
        let t = clamp((val - min_v) / span, 0.0, 1.0);
        col = vec4<f32>(eval_colormap(cmap, t), 1.0);
    }

    let bmode = (visual.filter_meta.z >> 8u) & 15u;
    if (bmode != 0u && !matches_plot_brush(p)) {
        should_dim = true;
    }

    if (should_dim) {
        let luma = dot(col.rgb, vec3<f32>(0.299, 0.587, 0.114));
        col = vec4<f32>(mix(vec3<f32>(luma), col.rgb, 0.22) * 0.28, col.a);
    }

    particle_colors[id] = col;
}
