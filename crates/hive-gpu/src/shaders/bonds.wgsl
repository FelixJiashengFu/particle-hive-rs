// Instanced 3D cylindrical bond shader supporting Solid, Dashed, and Glow styles.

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

struct BondInstanceGpu {
    pos_a_rad: vec4<f32>,
    pos_b_style: vec4<f32>,
    color: vec4<f32>,
};

@group(0) @binding(0) var<uniform> camera: CameraUniformsGpu;
@group(0) @binding(1) var<uniform> visual: VisualUniformsGpu;
@group(0) @binding(2) var<storage, read> bonds: array<BondInstanceGpu>;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) pos_view: vec3<f32>,
    @location(1) normal_view: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) t_along: f32,
    @location(4) @interpolate(flat) style: u32,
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

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    @builtin(instance_index) iid: u32,
) -> VsOut {
    var out: VsOut;
    let bond = bonds[iid];
    let pa = bond.pos_a_rad.xyz;
    let pb = bond.pos_b_style.xyz;
    let r = max(bond.pos_a_rad.w, 0.02);
    let style = bitcast<u32>(bond.pos_b_style.w);

    let diff = pb - pa;
    let len = length(diff);
    if (len < 1e-5) {
        out.clip_pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return out;
    }
    let axis = diff / len;
    var ref_up = vec3<f32>(0.0, 1.0, 0.0);
    if (abs(axis.y) > 0.9) {
        ref_up = vec3<f32>(1.0, 0.0, 0.0);
    }
    let tang = normalize(cross(ref_up, axis));
    let bitang = cross(axis, tang);

    let seg = vid / 6u;
    let sub = vid % 6u;
    // Triangle quad corners for cylinder side segment: (s_offset, t_along)
    let st_table = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0)
    );
    let st = st_table[sub];
    let tau_over_12 = 0.5235987756;
    let angle = (f32(seg) + st.x) * tau_over_12;
    let n_world = tang * cos(angle) + bitang * sin(angle);
    let pos_world = mix(pa, pb, st.y) + n_world * r;

    let pos_view = (camera.view * vec4<f32>(pos_world, 1.0)).xyz;
    let normal_view = normalize((camera.view * vec4<f32>(n_world, 0.0)).xyz);

    out.clip_pos = camera.proj * vec4<f32>(pos_view, 1.0);
    out.pos_view = pos_view;
    out.normal_view = normal_view;
    out.color = bond.color;
    out.t_along = st.y;
    out.style = style;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if (in.style == 1u) {
        // Dashed hydrogen / weak bond
        let phase = fract(in.t_along * 5.0);
        if (phase > 0.55) {
            discard;
        }
    }

    let n = normalize(in.normal_view);
    let is_ortho = camera.cam_pos.w >= 0.5;
    let v = select(normalize(-in.pos_view), vec3<f32>(0.0, 0.0, 1.0), is_ortho);

    let base_lin = srgb_to_linear(in.color.rgb);
    let ambient = clamp(visual.lighting.x, 0.02, 1.0);
    let l1 = normalize(vec3<f32>(0.45, 0.72, 0.55));
    let ndotl = max(dot(n, l1), 0.0);
    let h = normalize(l1 + v);
    let spec = pow(max(dot(n, h), 0.0), 32.0) * 0.28;

    var lit = base_lin * (ambient + ndotl * 0.85) + vec3<f32>(1.0) * spec;
    var alpha = in.color.a;
    if (in.style == 2u) {
        // Glow style
        let core = pow(abs(dot(n, v)), 0.75);
        lit = base_lin * (0.9 + 0.8 * core);
        alpha = in.color.a * (0.45 + 0.55 * core);
    }

    let cam_dist = max(visual.lighting.w, 1.0);
    let fog_strength = max(visual.lighting.y, 0.0);
    let d_rel = max((-in.pos_view.z - cam_dist * 0.75) / (cam_dist * 1.5), 0.0);
    let fog = 1.0 - exp(-fog_strength * d_rel * 1.6);
    let bg_lin = srgb_to_linear(visual.bg_color.rgb);
    let final_lin = mix(lit, bg_lin, clamp(fog, 0.0, 0.85));

    return vec4<f32>(linear_to_srgb(final_lin), alpha);
}
