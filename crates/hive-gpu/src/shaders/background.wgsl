// Scene backdrop, drawn first into the offscreen target with depth testing off: one flat colour,
// a vertical gradient of two or three stops with a soft radial glow, and optionally a procedural
// texture or atmosphere (the reading backgrounds of Yejian PDF: linen, paper grain, marble, wood,
// terrazzo, charcoal, starry sky, candlelight, rain on a window, tundra, sunset, blank space,
// plus a blueprint grid). Values are sRGB-encoded like the rest of the offscreen image; a one-step
// ordered dither keeps 8-bit gradients free of banding.

struct BackgroundUniforms {
    top: vec4<f32>,           // rgb, mode (0 = solid, 1 = two stops, 2 = three stops)
    mid: vec4<f32>,           // rgb, 0
    bottom: vec4<f32>,        // rgb, 1
    glow: vec4<f32>,          // rgb, strength
    params: vec4<f32>,        // aspect, glow centre x, glow centre y, glow radius (uv)
    pattern: vec4<f32>,       // kind, strength, scale (px per unit), seed
    pattern_color: vec4<f32>, // rgb, 0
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

// Integer hashing (PCG): stable at any screen size, unlike sin-based hashes.
fn pcg(x: u32) -> u32 {
    let v = x * 747796405u + 2891336453u;
    let w = ((v >> ((v >> 28u) + 4u)) ^ v) * 277803737u;
    return (w >> 22u) ^ w;
}

fn hash2(c: vec2<i32>, salt: u32) -> f32 {
    let h = pcg(bitcast<u32>(c.x) ^ pcg(bitcast<u32>(c.y) ^ (salt * 2654435761u)));
    return f32(h) / 4294967295.0;
}

fn noise(p: vec2<f32>, salt: u32) -> f32 {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(i, salt);
    let b = hash2(i + vec2<i32>(1, 0), salt);
    let c = hash2(i + vec2<i32>(0, 1), salt);
    let d = hash2(i + vec2<i32>(1, 1), salt);
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm(p: vec2<f32>, salt: u32) -> f32 {
    var sum = 0.0;
    var amp = 0.5;
    var q = p;
    for (var i = 0; i < 4; i = i + 1) {
        sum = sum + noise(q, salt + u32(i)) * amp;
        q = q * 2.03 + vec2<f32>(17.3, 9.1);
        amp = amp * 0.5;
    }
    return sum;
}

// Lays `amount` of the pattern colour over `col`.
fn lay(col: vec3<f32>, amount: f32) -> vec3<f32> {
    return mix(col, bg.pattern_color.rgb, clamp(amount * bg.pattern.y, 0.0, 1.0));
}

fn apply_pattern(col_in: vec3<f32>, px: vec2<f32>, uv: vec2<f32>) -> vec3<f32> {
    let kind = u32(bg.pattern.x + 0.5);
    let p = px / max(bg.pattern.z, 0.25);
    let seed = u32(bg.pattern.w);
    let aspect = max(bg.params.x, 1e-3);
    let grain = hash2(vec2<i32>(px), seed + 101u) - 0.5;
    var col = col_in;
    switch kind {
        // Blueprint grid: minor lines every 32 units, major every 128.
        case 1u: {
            let minor = abs(fract(p / 32.0 + 0.5) - 0.5) * 32.0;
            let major = abs(fract(p / 128.0 + 0.5) - 0.5) * 128.0;
            let m = 1.0 - smoothstep(0.0, 1.1, min(minor.x, minor.y));
            let mj = 1.0 - smoothstep(0.0, 1.4, min(major.x, major.y));
            col = lay(col, m * 0.35 + mj * 0.6);
        }
        // Linen: a fine weave with slubs.
        case 2u: {
            let warp = 0.5 + 0.5 * sin(p.x * 1.7 + noise(p * vec2<f32>(0.05, 0.6), seed) * 3.0);
            let weft = 0.5 + 0.5 * sin(p.y * 1.7 + noise(p * vec2<f32>(0.6, 0.05), seed + 7u) * 3.0);
            let slub = fbm(p * vec2<f32>(0.02, 0.25), seed + 3u);
            col = lay(col, warp * weft * 0.55 + slub * 0.35);
            col = col + vec3<f32>(grain * 0.012);
        }
        // Paper grain: soft blotches and fine tooth.
        case 3u: {
            let blot = fbm(p * 0.012, seed);
            col = lay(col, smoothstep(0.35, 0.75, blot));
            col = col + vec3<f32>(grain * 0.03 * bg.pattern.y);
        }
        // Marble: thin veins bent by turbulence.
        case 4u: {
            let n = fbm(p * 0.0045, seed);
            let v = abs(sin((p.x * 0.0035 + p.y * 0.0022 + n * 3.2) * 6.2831853));
            let vein = 1.0 - smoothstep(0.0, 0.07, v);
            let cloud = fbm(p * 0.01 + vec2<f32>(n * 2.0), seed + 5u);
            col = lay(col, vein * 0.85 + smoothstep(0.45, 0.8, cloud) * 0.35);
        }
        // Wood desk: long grain and growth rings.
        case 5u: {
            let n = fbm(vec2<f32>(p.x * 0.0025, p.y * 0.02), seed);
            let rings = 0.5 + 0.5 * sin(p.y * 0.045 + n * 9.0);
            let fibre = noise(vec2<f32>(p.x * 0.004, p.y * 0.55), seed + 9u);
            col = lay(col, rings * 0.55 + fibre * 0.4);
            col = col + vec3<f32>(grain * 0.015);
        }
        // Terrazzo: scattered stone chips in two tones.
        case 6u: {
            let cell = 28.0;
            let c = vec2<i32>(floor(p / cell));
            let f = fract(p / cell);
            var chip = 0.0;
            var tone = 0.0;
            for (var dy = -1; dy <= 1; dy = dy + 1) {
                for (var dx = -1; dx <= 1; dx = dx + 1) {
                    let cc = c + vec2<i32>(dx, dy);
                    if (hash2(cc, seed + 11u) < 0.55) {
                        let centre = vec2<f32>(f32(dx), f32(dy)) + vec2<f32>(hash2(cc, seed + 12u), hash2(cc, seed + 13u));
                        let r = 0.08 + 0.2 * hash2(cc, seed + 14u);
                        let d = length((f - centre) * vec2<f32>(1.0, 1.0 + 0.6 * hash2(cc, seed + 15u)));
                        let k = 1.0 - smoothstep(r - 0.03, r, d);
                        if (k > chip) {
                            chip = k;
                            tone = hash2(cc, seed + 16u);
                        }
                    }
                }
            }
            col = lay(col, chip * (0.55 + 0.45 * tone));
            col = col + vec3<f32>(grain * 0.01);
        }
        // Charcoal: smudges and soot grain.
        case 7u: {
            let smudge = fbm(p * 0.008, seed);
            col = lay(col, smoothstep(0.4, 0.85, smudge));
            col = col + vec3<f32>(grain * 0.028 * bg.pattern.y);
        }
        // Starry sky: scattered stars of every size and a faint band of the galaxy.
        case 8u: {
            let cell = 22.0;
            let c = vec2<i32>(floor(p / cell));
            let f = fract(p / cell);
            var star = 0.0;
            if (hash2(c, seed + 21u) > 0.82) {
                let centre = vec2<f32>(hash2(c, seed + 22u), hash2(c, seed + 23u)) * 0.8 + 0.1;
                let size = 0.02 + 0.06 * pow(hash2(c, seed + 24u), 3.0);
                let d = length(f - centre);
                star = exp(-d * d / (size * size)) * (0.4 + 0.6 * hash2(c, seed + 25u));
            }
            let band_axis = (uv.x * aspect - uv.y * 0.9) * 0.9;
            let band = exp(-pow((band_axis - 0.35) * 2.6, 2.0)) * fbm(p * 0.006, seed + 26u);
            col = col + bg.pattern_color.rgb * (star * bg.pattern.y + band * 0.18 * bg.pattern.y);
        }
        // Candlelight: a warm, flickering pool of light from below.
        case 9u: {
            let d = (uv - vec2<f32>(0.5, 1.08)) * vec2<f32>(aspect, 1.25);
            let pool = exp(-dot(d, d) * 2.4);
            let flicker = 0.85 + 0.3 * fbm(p * 0.01, seed);
            col = lay(col, pool * flicker);
        }
        // Rain on a window: falling streaks and a few clinging drops.
        case 10u: {
            let column = floor(p.x / 6.0);
            let h = hash2(vec2<i32>(i32(column), 0), seed + 31u);
            let len = 40.0 + 120.0 * h;
            let y = fract(p.y / len + h * 7.0);
            let streak = (1.0 - smoothstep(0.0, 0.35, y)) * step(0.82, h) * (1.0 - smoothstep(0.6, 1.0, abs(fract(p.x / 6.0) - 0.5) * 2.0));
            let cell = 46.0;
            let c = vec2<i32>(floor(p / cell));
            let f = fract(p / cell);
            var drop = 0.0;
            if (hash2(c, seed + 32u) > 0.7) {
                let centre = vec2<f32>(hash2(c, seed + 33u), hash2(c, seed + 34u)) * 0.7 + 0.15;
                let r = 0.06 + 0.1 * hash2(c, seed + 35u);
                let d = length((f - centre) * vec2<f32>(1.0, 0.8));
                drop = (1.0 - smoothstep(r * 0.7, r, d)) * (0.5 + 0.5 * smoothstep(0.0, r, d));
            }
            col = lay(col, streak * 0.7 + drop * 0.8);
        }
        // Tundra: low mist drifting over the ground.
        case 11u: {
            let mist = fbm(vec2<f32>(p.x * 0.0025, p.y * 0.012), seed);
            let ground = smoothstep(0.45, 0.95, uv.y);
            col = lay(col, mist * ground * 1.2);
            col = col + vec3<f32>(grain * 0.01);
        }
        // Sunset: a glowing horizon and a low sun.
        case 12u: {
            let horizon = exp(-pow((uv.y - 0.7) * 5.5, 2.0));
            let sd = (uv - vec2<f32>(0.62, 0.64)) * vec2<f32>(aspect, 1.0);
            let sun = exp(-dot(sd, sd) * 90.0);
            col = lay(col, horizon * 0.55 + sun);
        }
        // Blank space: a quiet vignette and the faintest tooth.
        case 13u: {
            let d = (uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect, 1.0);
            let v = smoothstep(0.35, 1.15, length(d));
            col = lay(col, v);
            col = col + vec3<f32>(grain * 0.01);
        }
        default: {}
    }
    return col;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let mode = bg.top.w;
    var col = bg.bottom.rgb;
    if (mode > 0.5) {
        let t = smoothstep(0.0, 1.0, in.uv.y);
        if (mode > 1.5) {
            if (t < 0.5) {
                col = mix(bg.top.rgb, bg.mid.rgb, smoothstep(0.0, 1.0, t * 2.0));
            } else {
                col = mix(bg.mid.rgb, bg.bottom.rgb, smoothstep(0.0, 1.0, t * 2.0 - 1.0));
            }
        } else {
            col = mix(bg.top.rgb, bg.bottom.rgb, t);
        }
        let d = (in.uv - bg.params.yz) * vec2<f32>(max(bg.params.x, 1e-3), 1.0);
        let r = max(bg.params.w, 1e-3);
        col = col + bg.glow.rgb * bg.glow.w * exp(-dot(d, d) / (r * r));
    }
    if (bg.pattern.x > 0.5 && bg.pattern.y > 0.0) {
        col = apply_pattern(col, in.pos.xy, in.uv);
    }
    col = col + vec3<f32>(bayer4(vec2<u32>(in.pos.xy)) / 255.0);
    return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
