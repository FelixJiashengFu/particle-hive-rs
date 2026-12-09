// View-space analytic ray-sphere impostor shader with exact perspective frag_depth
// and Blinn-Phong + Fresnel + hemisphere AO + atmospheric fog shading.

struct CameraUniformsGpu {
    view: mat4x4<f32>,
    proj: mat4x4<f32>,
    view_proj: mat4x4<f32>,
    inv_proj: mat4x4<f32>,
    cam_pos: vec4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
    cam_forward: vec4<f32>,
    viewport: vec4<f32>,
};

struct VisualUniformsGpu {
    modes: vec4<u32>,
    select_meta: vec4<u32>,
    range_params: vec4<f32>,
    lighting: vec4<f32>,
    bg_color: vec4<f32>,
    filter_meta: vec4<u32>,
    filter_bounds: vec4<f32>,
    slab_min: vec4<f32>,
    slab_max: vec4<f32>,
};

struct ParticleGpu {
    pos_radius: vec4<f32>,
    vel_inv_mass: vec4<f32>,
    force_pot: vec4<f32>,
    p_meta: vec4<u32>,
};

@group(0) @binding(0) var<uniform> camera: CameraUniformsGpu;
@group(0) @binding(1) var<uniform> visual: VisualUniformsGpu;
@group(0) @binding(2) var<storage, read> particles: array<ParticleGpu>;
@group(0) @binding(3) var<storage, read> particle_colors: array<vec4<f32>>;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) ray_pos_view: vec3<f32>,
    @location(1) center_view: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) radius: f32,
    @location(4) selected: f32,
};

struct FsOut {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow(max((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(0.0)), vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let low = clamped * 12.92;
    let high = 1.055 * pow(clamped, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(high, low, clamped <= vec3<f32>(0.0031308));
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

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    @builtin(instance_index) iid: u32,
) -> VsOut {
    var out: VsOut;
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, 1.0)
    );
    let corner = corners[vid];

    let p = particles[iid];
    let col = particle_colors[iid];
    let scale = max(visual.lighting.z, 0.05);
    let show_hidden = visual.modes.w != 0u;
    let r_raw = p.pos_radius.w;

    // Cull particles hidden by species mask, slab bounds, cluster filters, or scalar-hide pass.
    if (col.a <= 0.0
        || !species_visible(p.p_meta.x)
        || !in_slab(p.pos_radius.xyz)
        || !cluster_visible(p.p_meta.z))
    {
        out.clip_pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        out.radius = -1.0;
        return out;
    }

    var r = r_raw * scale;
    var final_col = col;
    if (r_raw <= 0.0) {
        if (!show_hidden) {
            out.clip_pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
            out.radius = -1.0;
            return out;
        }
        r = 0.35 * scale;
        final_col = vec4<f32>(0.25, 0.85, 1.0, 0.45);
    }

    let center_view = (camera.view * vec4<f32>(p.pos_radius.xyz, 1.0)).xyz;
    let near = camera.viewport.z;
    if (center_view.z - r > -near) {
        out.clip_pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        out.radius = -1.0;
        return out;
    }

    let is_selected = visual.select_meta.y != 0u && p.p_meta.y == visual.select_meta.x;
    let is_brushed = matches_plot_brush(p);
    // The selected particle's quad also covers its halo ring (drawn here on the GPU).
    let expand = r * select(1.45, 1.95, is_selected);
    let z_quad = min(center_view.z, -near - 0.02);
    let pos_view = vec3<f32>(center_view.xy + corner * expand, z_quad);

    out.clip_pos = camera.proj * vec4<f32>(pos_view, 1.0);
    out.ray_pos_view = pos_view;
    out.center_view = center_view;
    out.color = final_col;
    out.radius = r;
    // 2.0 = clicked selection (cyan rim + halo ring), 1.0 = plot-brushed (cyan rim), 0.0 = normal
    out.selected = select(select(0.0, 1.0, is_brushed), 2.0, is_selected);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> FsOut {
    if (in.radius <= 0.0) {
        discard;
    }

    let is_ortho = camera.cam_pos.w >= 0.5;
    var ray_origin = vec3<f32>(0.0, 0.0, 0.0);
    var ray_dir = vec3<f32>(0.0, 0.0, -1.0);
    if (is_ortho) {
        ray_origin = vec3<f32>(in.ray_pos_view.xy, 0.0);
    } else {
        ray_dir = normalize(in.ray_pos_view);
    }

    let oc = ray_origin - in.center_view;
    let b = dot(oc, ray_dir);
    let c = dot(oc, oc) - in.radius * in.radius;
    let disc = b * b - c;
    let t = -b - sqrt(max(disc, 0.0));
    if (disc < 0.0 || t <= 0.0) {
        if (in.selected < 1.5 || disc >= 0.0) {
            discard;
        }
        // Selection halo: a ring around the sphere's silhouette, at the depth of its centre.
        // The ray passes the centre at distance sqrt(r^2 - disc).
        let d = sqrt(max(in.radius * in.radius - disc, 0.0)) / in.radius;
        let band = smoothstep(1.28, 1.36, d) * (1.0 - smoothstep(1.52, 1.6, d));
        if (band <= 0.01) {
            discard;
        }
        let clip_c = camera.proj * vec4<f32>(in.center_view, 1.0);
        var halo: FsOut;
        halo.color = vec4<f32>(0.25, 0.95, 1.0, 0.95 * band);
        halo.depth = clamp(clip_c.z / clip_c.w, 0.0, 1.0);
        return halo;
    }

    let hit_view = ray_origin + t * ray_dir;
    let n = normalize(hit_view - in.center_view);
    let v = -ray_dir;

    let clip_hit = camera.proj * vec4<f32>(hit_view, 1.0);
    let frag_d = clamp(clip_hit.z / clip_hit.w, 0.0, 1.0);

    let base_lin = srgb_to_linear(in.color.rgb);
    let ambient = clamp(visual.lighting.x, 0.02, 1.0);

    let l1 = normalize(vec3<f32>(0.45, 0.72, 0.55));
    let l2 = normalize(vec3<f32>(-0.65, -0.35, 0.40));
    let ndotl1 = max(dot(n, l1), 0.0);
    let ndotl2 = max(dot(n, l2), 0.0);
    let ao = 0.68 + 0.32 * n.y;

    let h = normalize(l1 + v);
    let spec = pow(max(dot(n, h), 0.0), 48.0) * 0.36;
    let fresnel = pow(1.0 - max(dot(n, v), 0.0), 3.0);

    var lit = base_lin * (ambient * ao + ndotl1 * 0.92 + ndotl2 * 0.28 * vec3<f32>(0.68, 0.80, 1.0))
        + vec3<f32>(1.0, 0.98, 0.95) * spec
        + base_lin * fresnel * 0.18;

    if (in.selected > 0.5) {
        let rim = pow(1.0 - max(dot(n, v), 0.0), 2.0);
        lit += vec3<f32>(0.25, 0.92, 1.0) * (0.25 + 1.15 * rim);
    }

    let cam_dist = max(visual.lighting.w, 1.0);
    let fog_strength = max(visual.lighting.y, 0.0);
    let d_rel = max((-hit_view.z - cam_dist * 0.75) / (cam_dist * 1.5), 0.0);
    let fog = 1.0 - exp(-fog_strength * d_rel * 1.6);
    let bg_lin = srgb_to_linear(visual.bg_color.rgb);
    let final_lin = mix(lit, bg_lin, clamp(fog, 0.0, 0.85));

    var out: FsOut;
    out.color = vec4<f32>(linear_to_srgb(final_lin), in.color.a);
    out.depth = frag_d;
    return out;
}
