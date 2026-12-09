// Mip chain for the liquid glass backdrop: each level is a soft half-size copy of the one above
// it (a dual-filter downsample: the centre weighted four times, plus four bilinear corner taps one
// source texel away), so frost of any width reads a mip about as wide as its taps are apart.

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let x = select(-1.0, 3.0, vid == 1u);
    let y = select(-1.0, 3.0, vid == 2u);
    var out: VsOut;
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, 1.0 - (y + 1.0) * 0.5);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(src_tex, 0));
    let o = vec2<f32>(1.0) / max(dims, vec2<f32>(1.0));
    var sum = textureSampleLevel(src_tex, src_samp, in.uv, 0.0) * 4.0;
    sum = sum + textureSampleLevel(src_tex, src_samp, in.uv - o, 0.0);
    sum = sum + textureSampleLevel(src_tex, src_samp, in.uv + o, 0.0);
    sum = sum + textureSampleLevel(src_tex, src_samp, in.uv + vec2<f32>(o.x, -o.y), 0.0);
    sum = sum + textureSampleLevel(src_tex, src_samp, in.uv - vec2<f32>(o.x, -o.y), 0.0);
    return sum / 8.0;
}
