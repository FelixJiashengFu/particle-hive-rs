// Workgroup tree reduction for [sum_v2, sum_ke, sum_pe, sum_virial] + GPU thermostat scaling.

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

struct ThermoStateGpu {
    state: vec4<f32>,  // [nose_hoover_xi, scale, last_target_v2, 0.0]
    bounds: vec4<f32>, // [metric_min, metric_max, 0.0, 0.0]
};

@group(0) @binding(0) var<uniform> uniforms: SimUniformsGpu;
@group(0) @binding(1) var<storage, read_write> particles: array<ParticleGpu>;
@group(0) @binding(2) var<storage, read> virial_in: array<f32>;
@group(0) @binding(3) var<storage, read_write> partial_stats: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> stats_out: vec4<f32>;
@group(0) @binding(5) var<storage, read_write> thermo_state: ThermoStateGpu;

var<workgroup> sdata: array<vec4<f32>, 256>;

@compute @workgroup_size(256, 1, 1)
fn reduce_particles(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_id) lid_vec: vec3<u32>,
    @builtin(workgroup_id) wg_vec: vec3<u32>,
) {
    let lid = lid_vec.x;
    let id = gid.x;
    var val = vec4<f32>(0.0, 0.0, 0.0, 0.0);

    if (id < uniforms.counts.x) {
        let p = particles[id];
        let v = p.vel_inv_mass.xyz;
        let v2 = dot(v, v);
        let inv_m = max(p.vel_inv_mass.w, 1e-6);
        let mass = 1.0 / inv_m;
        let ke = 0.5 * mass * v2;
        let pe = p.force_pot.w;
        let vir = virial_in[id];
        val = vec4<f32>(v2, ke, pe, vir);
    }

    sdata[lid] = val;
    workgroupBarrier();

    for (var s = 128u; s > 0u; s = s >> 1u) {
        if (lid < s) {
            sdata[lid] += sdata[lid + s];
        }
        workgroupBarrier();
    }

    if (lid == 0u) {
        partial_stats[wg_vec.x] = sdata[0];
    }
}

@compute @workgroup_size(256, 1, 1)
fn reduce_partials(@builtin(local_invocation_id) lid_vec: vec3<u32>) {
    let lid = lid_vec.x;
    let n = uniforms.counts.x;
    let num_partials = select(1u, (n + 255u) / 256u, n > 0u);

    var acc = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    if (n > 0u) {
        for (var i = lid; i < num_partials; i += 256u) {
            acc += partial_stats[i];
        }
    }

    sdata[lid] = acc;
    workgroupBarrier();

    for (var s = 128u; s > 0u; s = s >> 1u) {
        if (lid < s) {
            sdata[lid] += sdata[lid + s];
        }
        workgroupBarrier();
    }

    if (lid == 0u) {
        stats_out = sdata[0];
    }
}

fn pcg_hash(input: u32) -> u32 {
    var state = input * 747796405u + 2891336453u;
    var word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn rand_f32(seed: u32) -> f32 {
    return f32(pcg_hash(seed)) / 4294967296.0;
}

fn rand_normal2(s0: u32, s1: u32) -> vec2<f32> {
    let u1 = clamp(rand_f32(s0), 1e-6, 0.999999);
    let u2 = rand_f32(s1);
    let r = sqrt(-2.0 * log(u1));
    let ang = 6.28318530718 * u2;
    return vec2<f32>(r * cos(ang), r * sin(ang));
}

@compute @workgroup_size(1, 1, 1)
fn thermostat_compute_scale() {
    let n = max(uniforms.counts.x, 1u);
    let is_3d = uniforms.counts.z != 0u;
    let integrator = uniforms.modes.x;
    let thermostat = uniforms.modes.y;
    let dt = uniforms.step_params.x;
    let target_v2 = max(uniforms.thermo_params.x, 0.0);
    let strength = max(uniforms.thermo_params.y, 0.0);

    var scale = 1.0;
    if (integrator == 0u) {
        if (thermostat == 1u && strength > 0.0) {
            // Berendsen
            let avg_v2 = stats_out.x / f32(n);
            let ratio = target_v2 / max(avg_v2, 0.1);
            scale = sqrt(max(1.0 + dt * strength * (ratio - 1.0), 0.01));
        } else if (thermostat == 3u) {
            // Nose-Hoover
            let d = select(2.0, 3.0, is_3d);
            let kT = max(target_v2 / d, 0.0);
            let dof = d * f32(n);
            let q = max(dof * max(kT, 0.05) * 10.0, 1.0);
            let dxi = (2.0 * stats_out.y - dof * kT) / q;
            let xi = clamp(thermo_state.state.x + dt * dxi, -10.0, 10.0);
            scale = exp(clamp(-xi * dt, -0.5, 0.5));
            thermo_state.state.x = xi;
        }
    }
    thermo_state.state.y = scale;
}

@compute @workgroup_size(64, 1, 1)
fn thermostat_apply(@builtin(global_invocation_id) gid: vec3<u32>) {
    let id = gid.x;
    if (id >= uniforms.counts.x) {
        return;
    }

    let is_3d = uniforms.counts.z != 0u;
    let integrator = uniforms.modes.x;
    let thermostat = uniforms.modes.y;
    let v_max = max(uniforms.step_params.y, 1e-3);
    let dt = uniforms.step_params.x;
    let gamma = max(uniforms.step_params.w, 0.0);
    let target_v2 = max(uniforms.thermo_params.x, 0.0);

    var p = particles[id];
    var vel = p.vel_inv_mass.xyz;

    if (integrator == 0u && (thermostat == 1u || thermostat == 3u)) {
        vel *= thermo_state.state.y;
    } else if (integrator == 0u && thermostat == 2u) {
        // Langevin thermostat under Velocity Verlet
        let dim = select(2.0, 3.0, is_3d);
        let kT = max(target_v2 / dim, 0.0);
        let c1 = exp(-clamp(gamma * dt, 0.0, 40.0));
        let sigma_v = sqrt(max((1.0 - c1 * c1) * kT * p.vel_inv_mass.w, 0.0));
        let orig_id = p.p_meta.y;
        let step_idx = uniforms.modes.z;
        let rng_seed = uniforms.modes.w;
        let mix0 = pcg_hash(orig_id ^ (step_idx * 747796405u) ^ rng_seed ^ 0x517cc1b7u);
        let mix1 = pcg_hash(mix0 ^ 0x9e3779b9u);
        let mix2 = pcg_hash(mix1 ^ 0x85ebca6bu);
        let mix3 = pcg_hash(mix2 ^ 0xc2b2ae35u);
        let g01 = rand_normal2(mix0, mix1);
        let g23 = rand_normal2(mix2, mix3);
        let noise = vec3<f32>(g01.x, g01.y, select(0.0, g23.x, is_3d));
        vel = c1 * vel + sigma_v * noise;
    }

    if (!is_3d) {
        vel.z = 0.0;
    }
    let vl = length(vel);
    if (vl > v_max) {
        vel *= (v_max / vl);
    }
    p.vel_inv_mass = vec4<f32>(vel, p.vel_inv_mass.w);
    particles[id] = p;
}
