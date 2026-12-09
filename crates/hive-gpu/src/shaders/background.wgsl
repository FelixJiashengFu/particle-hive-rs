// Scene backdrop: a vertical gradient with a soft radial glow, drawn first into the offscreen
// target with depth testing off. Values are sRGB-encoded like the rest of the offscreen image.
// A one-step ordered dither keeps 8-bit gradients free of banding.

struct BackgroundUniforms {
    top: vec4<f32>,    // rgb, gradient flag
    bottom: vec4<f32>, // rgb, 1
    glow: vec4<f32>,   // rgb, strength
    params: vec4<f32>, // aspect, glow centre x, glow centre y, glow radius (uv)
};

@group(0) @binding(0) var<uniform> bg: BackgroundUniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let x = select(-1.0, 3.0, vid == 1u);
    let y = select(-1.0, 3.0, vid == 2u);
    var out: VsOut;
    out.pos = vec4<f32>(x, y, 1.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, 1.0 - (y + 1.0) * 0.5);
    return out;
}

fn bayer4(p: vec2<u32>) -> f32 {
    var m = array<f32, 16>(
        0.0, 8.0, 2.0, 10.0,
        12.0, 4.0, 14.0, 6.0,
        3.0, 11.0, 1.0, 9.0,
        15.0, 7.0, 13.0, 5.0,
    );
    return m[(p.y % 4u) * 4u + (p.x % 4u)] / 16.0 - 0.47;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if (bg.top.w < 0.5) {
        return vec4<f32>(bg.bottom.rgb, 1.0);
    }
    let t = smoothstep(0.0, 1.0, in.uv.y);
    var col = mix(bg.top.rgb, bg.bottom.rgb, t);
    let d = (in.uv - bg.params.yz) * vec2<f32>(max(bg.params.x, 1e-3), 1.0);
    let r = max(bg.params.w, 1e-3);
    col = col + bg.glow.rgb * bg.glow.w * exp(-dot(d, d) / (r * r));
    col = col + vec3<f32>(bayer4(vec2<u32>(in.pos.xy)) / 255.0);
    return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
