// Fullscreen triangle blit from offscreen texture to egui / swapchain render pass.

// #include "common/color_space.wgsl"

@group(0) @binding(0) var offscreen_tex: texture_2d<f32>;
@group(0) @binding(1) var offscreen_samp: sampler;
@group(0) @binding(2) var<uniform> blit_params: vec4<f32>; // x = target_is_srgb

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var out: VsOut;
    let x = select(-1.0, 3.0, vid == 1u);
    let y = select(-1.0, 3.0, vid == 2u);
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, 1.0 - (y + 1.0) * 0.5);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let texel = textureSample(offscreen_tex, offscreen_samp, in.uv);
    if (blit_params.x > 0.5) {
        return vec4<f32>(srgb_to_linear(texel.rgb), texel.a);
    }
    return texel;
}
