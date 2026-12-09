// Targeted single-particle lookup by persistent `orig_id` (`p_meta.y`).
// Writes one `(ParticleGpu, AuxParticleGpu)` record plus status metadata into a
// 96-byte output buffer so live inspection avoids copying all N particles.

struct PickParamsGpu {
    target_orig_id: u32,
    particle_count: u32,
    _pad0: u32,
    _pad1: u32,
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

struct PickedParticleGpu {
    particle: ParticleGpu,
    aux: AuxParticleGpu,
    status: vec4<u32>,
};

@group(0) @binding(0) var<uniform> params: PickParamsGpu;
@group(0) @binding(1) var<storage, read> particles: array<ParticleGpu>;
@group(0) @binding(2) var<storage, read> aux: array<AuxParticleGpu>;
@group(0) @binding(3) var<storage, read_write> out_picked: PickedParticleGpu;

@compute @workgroup_size(1, 1, 1)
fn reset_picked() {
    out_picked.status = vec4<u32>(0u, params.target_orig_id, 0u, 0u);
}

@compute @workgroup_size(64, 1, 1)
fn find_particle(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= params.particle_count) {
        return;
    }
    let p = particles[idx];
    if (p.p_meta.y == params.target_orig_id) {
        out_picked.particle = p;
        out_picked.aux = aux[idx];
        out_picked.status = vec4<u32>(1u, p.p_meta.y, idx, 0u);
    }
}
