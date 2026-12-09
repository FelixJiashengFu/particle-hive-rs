// Liquid glass compositor: refracting, frosted glass panels drawn over the live simulation.
//
// A WGSL port of the lens shader of Liquid Glass UI by Bilal Abdullah Gürşen
// (https://github.com/bilalgursen/liquid-glass, MIT License, © 2026). The shading model and its
// constants follow `engine.ts` of that kit: a rounded-box signed distance field, a bevel height
// field and its normal, the rim bend with a slight RGB split, the centre magnify, the golden-angle
// frost read from a mip chain, the top reflection, the three inner shading bands, the studio rim
// light with fresnel, the warm caustic along the bottom edge, the rim line, the mirror of what
// surrounds the rim, the two-layer drop shadow and the white light of a press.
// Left out because they belong to the web page (DOM snapshots, cohesion between canvases,
// droplets, blobs): one shape here is one instanced quad, so a frame costs one draw call.
//
// Units: `local` is in design units (the kit designs its shading for a 120-unit-tall lens);
// `unit` is the number of physical pixels in one design unit, chosen per shape on the CPU.
// Colours are sRGB-encoded throughout, as in the kit; the output is converted to linear only
// when the render target is an sRGB format.

const MAX_SHAPES: u32 = 32u;
const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

struct Globals {
    screen: vec4<f32>,  // target width px, height px, 1/width, 1/height
    scene: vec4<f32>,   // scene texture rect on the target: x, y, width, height (px)
    params: vec4<f32>,  // target_is_srgb, max_lod, frost_taps, 0
    surface: vec4<f32>, // backdrop surface colour (sRGB), used where the scene is transparent
};

struct Shape {
    rect: vec4<f32>,   // centre.xy (px), half size.xy (px)
    form: vec4<f32>,   // corner radius (px), bevel (du), unit (px per du), quad margin (px)
    optics: vec4<f32>, // refraction (du), dispersion, magnify, frost sigma (px)
    tint: vec4<f32>,   // tint rgb (sRGB), cover 0..1
    look: vec4<f32>,   // rim, fresnel, inner, top reflection
    look2: vec4<f32>,  // caustic, saturation, edge band (× bevel), bend curve
    shadow: vec4<f32>, // amount, softness (du), offset (du), 0
    line: vec4<f32>,   // rim line rgb, alpha
    press: vec4<f32>,  // press x, y (px from centre), radius (px), amount
    extra: vec4<f32>,  // rim line width (px), clear blur centre (lod), clear blur edge (lod), top base
    misc: vec4<f32>,   // mirror strength, frost mix, opacity, rim width
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var<uniform> shapes: array<Shape, MAX_SHAPES>;
@group(0) @binding(2) var backdrop_tex: texture_2d<f32>;
@group(0) @binding(3) var backdrop_samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) idx: u32,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let s = shapes[min(iid, MAX_SHAPES - 1u)];
    let reach = s.rect.zw + vec2<f32>(s.form.w);
    let lo = s.rect.xy - reach;
    let hi = s.rect.xy + reach;
    let p = mix(lo, hi, corners[vid % 6u]);
    var out: VsOut;
    out.pos = vec4<f32>(
        p.x * globals.screen.z * 2.0 - 1.0,
        1.0 - p.y * globals.screen.w * 2.0,
        0.0,
        1.0,
    );
    out.idx = iid;
    return out;
}

fn round_rect(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// The kit darkens linear colour; on sRGB values the same factor is k^(1/2.2).
fn dim1(k: f32) -> f32 {
    return pow(clamp(k, 0.0, 1.0), 1.0 / 2.2);
}

fn dim3(k: vec3<f32>) -> vec3<f32> {
    return pow(clamp(k, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
}

fn bevel_height(p: vec2<f32>, half: vec2<f32>, r: f32, bevel: f32) -> f32 {
    let t = pow(clamp(-round_rect(p, half, r) / bevel, 0.0, 1.0), 1.0 / 1.4);
    return sqrt(1.0 - (1.0 - t) * (1.0 - t));
}

// What lies under the glass at a target pixel, `lod` mip levels blurred.
fn backdrop(px: vec2<f32>, lod: f32) -> vec3<f32> {
    let uv = clamp(
        (px - globals.scene.xy) / max(globals.scene.zw, vec2<f32>(1.0)),
        vec2<f32>(0.0005),
        vec2<f32>(0.9995),
    );
    let c = textureSampleLevel(backdrop_tex, backdrop_samp, uv, clamp(lod, 0.0, globals.params.y));
    return c.rgb + (1.0 - c.a) * globals.surface.rgb;
}

// Frosted glass: the backdrop under a gaussian of deviation `sigma` px, gathered from taps on a
// golden-angle spiral out to 2.5 deviations. Each tap reads a mip about as wide as the gap
// between taps, so the frost stays smooth while the simulation moves under it.
fn frosted(p: vec2<f32>, sigma: f32) -> vec3<f32> {
    let lod = max(log2(max(sigma * 0.8, 1.0)) - 0.5, 0.0);
    let taps = i32(clamp(globals.params.z, 8.0, 32.0));
    let n = f32(taps);
    var sum = vec3<f32>(0.0);
    var total = 0.0;
    for (var i = 0; i < taps; i = i + 1) {
        let f = f32(i) + 0.5;
        let r = sqrt(f / n) * 2.5 * sigma;
        let a = f * 2.39996323;
        let w = exp(-0.5 * r * r / (sigma * sigma));
        sum = sum + backdrop(p + r * vec2<f32>(cos(a), sin(a)), lod) * w;
        total = total + w;
    }
    return sum / max(total, 1e-4);
}

// The sharp bend: the backdrop at `p` pushed by `bend`, its colours split slightly.
fn bent(p: vec2<f32>, bend: vec2<f32>, split: f32, lod: f32) -> vec3<f32> {
    return vec3<f32>(
        backdrop(p + bend * (1.0 + split), lod).r,
        backdrop(p + bend, lod).g,
        backdrop(p + bend * (1.0 - split), lod).b,
    );
}

fn to_target(c: vec4<f32>) -> vec4<f32> {
    // `c` is premultiplied sRGB; an sRGB target wants premultiplied linear.
    if (globals.params.x > 0.5 && c.a > 1e-5) {
        let straight = clamp(c.rgb / c.a, vec3<f32>(0.0), vec3<f32>(1.0));
        let low = straight / 12.92;
        let high = pow((straight + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
        return vec4<f32>(select(high, low, straight <= vec3<f32>(0.04045)) * c.a, c.a);
    }
    return c;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let s = shapes[min(in.idx, MAX_SHAPES - 1u)];
    let unit = max(s.form.z, 1e-3);
    let half = max(s.rect.zw / unit, vec2<f32>(1e-3));
    let radius = clamp(s.form.x / unit, 0.0, min(half.x, half.y));
    let px = in.pos.xy;
    let local = (px - s.rect.xy) / unit;
    let dist = round_rect(local, half, radius);
    // Derivatives first, while control flow is still uniform.
    let aa = max(fwidth(dist), 1e-4);
    let opacity = clamp(s.misc.z, 0.0, 1.0);

    let bevel = max(s.form.y, 2.0);
    let ny = local.y / half.y;
    let nx = local.x / half.x;
    let ly = local.y;

    // Drop shadow: a tight and an ambient layer, kept near the glass, faded before the quad's edge.
    let v_fade = smoothstep(-0.1, 0.9, ny) * 0.92 + 0.08;
    let outside = smoothstep(-4.0, 14.0, dist);
    let soft = max(s.shadow.y, 1.0);
    let offset = s.shadow.z;
    let near = 1.0 - smoothstep(-6.0, soft, round_rect(local - vec2<f32>(0.0, offset), half, radius));
    let far = 1.0 - smoothstep(-10.0, soft * 1.5, round_rect(local - vec2<f32>(0.0, offset * 1.6), half, radius));
    let quad = s.rect.zw + vec2<f32>(s.form.w) - abs(px - s.rect.xy);
    let border = min(quad.x, quad.y);
    let sh = clamp((near + far) * s.shadow.x * v_fade * outside, 0.0, 0.85) * smoothstep(0.0, 14.0, border);
    let outside_col = vec4<f32>(0.0, 0.0, 0.0, 1.0 - dim1(1.0 - sh));

    let mask = 1.0 - smoothstep(-aa, aa, dist);
    if (mask <= 0.0) {
        return to_target(outside_col * opacity);
    }

    // Surface normal from the bevel height field.
    let e = 1.25;
    let h = bevel_height(local, half, radius, bevel);
    let grad = vec2<f32>(
        bevel_height(local + vec2<f32>(e, 0.0), half, radius, bevel) - h,
        bevel_height(local + vec2<f32>(0.0, e), half, radius, bevel) - h,
    ) / e;
    let normal = normalize(vec3<f32>(-grad * 42.0, 1.0));
    let depth = clamp(1.0 - h, 0.0, 1.0);
    let edge = 1.0 - smoothstep(0.0, bevel * s.look2.z, -dist);
    let dir = normalize(vec2<f32>(
        round_rect(local + vec2<f32>(e, 0.0), half, radius) - dist,
        round_rect(local + vec2<f32>(0.0, e), half, radius) - dist,
    ) + vec2<f32>(1e-6));

    // Refraction: magnify the middle, bend inwards at the rim, split colours slightly.
    let magnified = local / (s.optics.z * h + 1.0);
    let bend = -dir * s.optics.x * pow(edge, max(s.look2.w, 0.05));
    let split = s.optics.y * 0.35;
    let lod = max(mix(s.extra.y, s.extra.z, pow(edge, 1.3)), 0.0);
    let at = s.rect.xy + magnified * unit;
    let bend_px = bend * unit;
    var glass: vec3<f32>;
    let frost_sigma = s.optics.w;
    if (frost_sigma > 0.0) {
        // Frosted: the frost hides the colour split, so one bent point is enough; the frost mix
        // lets the sharp bend show through.
        let frost = frosted(at + bend_px, frost_sigma);
        let mix_amount = clamp(s.misc.y, 0.0, 1.0);
        if (mix_amount < 1.0) {
            glass = mix(bent(at, bend_px, split, lod), frost, mix_amount);
        } else {
            glass = frost;
        }
    } else {
        glass = bent(at, bend_px, split, lod);
    }
    // Vibrancy: what shows through, more (or less) saturated.
    glass = max(mix(vec3<f32>(dot(glass, LUMA)), glass, s.look2.y), vec3<f32>(0.0));

    // Top reflection.
    let top = (1.0 - smoothstep(-0.05, 0.75, ny)) * (1.0 - nx * 0.12) * s.look.w * 0.6 + s.extra.w;
    glass = glass * dim3(vec3<f32>(1.0) - vec3<f32>(1.0, 1.0, 0.72) * top);

    // Tint: the glass's own colour laid over what shows through.
    glass = mix(glass, s.tint.rgb, clamp(s.tint.a, 0.0, 1.0));

    // What the rim mirrors. The bevel is a curved mirror: its very edge looks far out, the way the
    // rim faces there, and the look shortens with depth. It shows what differs from what the glass
    // lies on, so the particles next to a panel colour the side of the panel that faces them.
    let rim_w = max(1.1 / unit, 1.0) * max(s.misc.w, 0.05);
    let rim_line = 1.0 - smoothstep(0.0, rim_w * 1.6, abs(dist + rim_w * 1.8));
    let reach_px = clamp(s.rect.w * 2.0 * 0.55, 24.0, 96.0);
    let reach = reach_px / unit;
    let mirror_depth = 0.58 * max(1.0, min(min(half.x, half.y), reach));
    let into = clamp(-dist / mirror_depth, 0.0, 1.0);
    var seen = vec3<f32>(0.0);
    var under = globals.surface.rgb;
    let mirror_k = max(s.misc.x, 0.0);
    if (mirror_k > 0.0 && into < 1.0) {
        let look = reach * (1.0 - into);
        let rim_at = local - dir * dist;
        let soft_lod = log2(max(reach_px * 0.5, 1.0));
        let inside = min(half.x, half.y);
        var shares = array<f32, 3>(0.25, 0.35, 0.4);
        under = vec3<f32>(0.0);
        for (var i = 0; i < 3; i = i + 1) {
            let ahead = look * (0.4 + 0.3 * f32(i));
            seen = seen + backdrop(s.rect.xy + (rim_at + dir * ahead) * unit, soft_lod) * shares[i];
            under = under + backdrop(s.rect.xy + (rim_at - dir * min(ahead, inside)) * unit, soft_lod) * shares[i];
        }
        let lies = abs(under - globals.surface.rgb);
        under = mix(globals.surface.rgb, under, smoothstep(0.08, 0.24, max(max(lies.r, lies.g), lies.b)));
    }

    // Inner shading: just inside the rim, a wide band on the left, a deep ring.
    let up = clamp(-dir.y, 0.0, 1.0);
    let right = clamp(dir.x, 0.0, 1.0);
    let left = clamp(-dir.x, 0.0, 1.0);
    let down = clamp(dir.y, 0.0, 1.0);
    let inner = s.look.z;
    let inner_band = smoothstep(bevel * -0.19, bevel * -0.024, dist);
    glass = glass * dim1(1.0 - inner_band * (up + left * 0.6 + right * 0.3 + down * 0.15) * inner * 2.2);
    let deep_band = smoothstep(bevel * -0.73, bevel * -0.13, dist);
    glass = glass * dim1(1.0 - deep_band * left * inner * 2.0);
    let hx = (dist + bevel * 0.45) / (bevel * 0.26);
    let ring = exp(-hx * hx);
    glass = glass * dim1(1.0 - ring * (right * 0.9 + up * 0.5 + left * 0.4 + down * 0.3) * inner * 1.5);

    // Rim light and fresnel, lit like a studio: brightest on the right, softer on the left.
    let fresnel = pow(clamp(1.0 - normal.z, 0.0, 1.0), 6.0);
    let fall_y = ly / 30.0;
    let fall = exp(-fall_y * fall_y);
    let studio = right * right * fall * 0.9 + down * down * 0.2 + left * left * 0.55;
    // The far side and the bottom are lit by what bounces back from the surroundings.
    let seen_max = max(max(seen.r, seen.g), seen.b);
    let bounce = mix(vec3<f32>(1.0), seen / max(seen_max, 1e-3), smoothstep(0.08, 0.5, seen_max) * min(mirror_k, 1.0));
    var rim_col = mix(vec3<f32>(1.0), bounce, down * 0.6);
    rim_col = mix(rim_col, bounce * 0.6, left * 0.85);
    glass = glass + rim_col * (rim_line * studio * s.look.x + fresnel * right * s.look.y * step(0.001, s.look.x));

    // Mirror: a neighbour of another colour shows on the rim that faces it; a darker one dims it.
    if (mirror_k > 0.0 && into < 1.0) {
        let differs = (seen - under) * 1.8;
        var much = max(max(abs(differs.r), abs(differs.g)), abs(differs.b));
        let hue = differs / max(much, 1e-4);
        much = min(much, 1.0);
        let band = (1.0 - into) * 0.7 * smoothstep(0.0, rim_w * 1.8, -dist);
        let mirror = min(max(rim_line, band), 1.0) * much * mirror_k;
        glass = glass * (vec3<f32>(1.0) - max(-hue, vec3<f32>(0.0)) * mirror * 0.65);
        glass = glass + max(clamp(under + hue, vec3<f32>(0.0), vec3<f32>(1.0)) - glass, vec3<f32>(0.0)) * mirror;
    }

    // The light of a press: white laid over the glass, strongest where the press landed.
    if (s.press.w > 0.0) {
        let d = length(px - (s.rect.xy + s.press.xy));
        let white = s.press.w * max(1.0 - d / max(s.press.z, 1e-3), 0.0);
        glass = mix(glass, vec3<f32>(1.0), min(white, 1.0));
    }

    // Caustic: warm light gathering inside the bottom edge.
    glass = glass + vec3<f32>(1.0, 0.92, 0.86) * smoothstep(0.72, 0.98, depth) * down * s.look2.x;

    // Rim line: a flat line just inside the edge.
    let lw = s.extra.x / unit;
    if (lw > 0.0) {
        glass = mix(glass, s.line.rgb, smoothstep(-lw - aa, -lw + aa, dist) * clamp(s.line.a, 0.0, 1.0));
    }

    let col = mix(outside_col, vec4<f32>(clamp(glass, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0), mask);
    return to_target(col * opacity);
}
