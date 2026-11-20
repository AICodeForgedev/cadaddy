// CADaddy shaded model view: lit triangles and lines, orthographic, positions relative to an
// origin. The Realistic style lights physically (cadaddy_render::light, the same equations): sky
// and sun (with cascaded shadow maps, cadaddy_render::cascade), up to 16 lights (area lights
// too), microfacet materials with base colour textures,
// a tone curve with exposure; screen-space ambient occlusion from a depth pre-pass and
// percentage-closer soft shadows (cadaddy_render::ao: the same steps and constants); the render
// environment (RENDERENVIRONMENT): background, fog by distance from the front of the scene in
// linear light, white balance.
struct Light {
    // xyz: position (distant: towards the light; area: the face's centre); w: kind (0 distant,
    // 1 point, 2 spot, 3 area)
    pos: vec4<f32>,
    // xyz: spot direction (area: the lit face's normal); w: cos of the hotspot half-angle (area:
    // half its width)
    dir: vec4<f32>,
    // rgb: colour × intensity (area: radiance); w: cos of the falloff half-angle (area: half its
    // length)
    rgb: vec4<f32>,
    // x: attenuation (0 none, 1 1/d, 2 1/d²); yzw: an area light's width axis
    att: vec4<f32>,
};

struct U {
    vp: mat4x4<f32>,
    // xyz: towards the light
    light: vec4<f32>,
    // xyz: towards the viewer
    eye: vec4<f32>,
    // rgb: background (Hidden fills faces with it); a: 1 for highlights (Realistic)
    bg: vec4<f32>,
    // x: 1 when faces take the background colour (Hidden); y: 1 for physical lighting;
    // z: exposure (2^stops); w: number of lights
    params: vec4<f32>,
    // The scene's origin (positions are relative to it), w: metres per drawing unit
    origin: vec4<f32>,
    // xyz: towards the sun; w: 1 when the sun shines
    sun_dir: vec4<f32>,
    sun_rgb: vec4<f32>,
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    ground: vec4<f32>,
    // World (relative) → each cascade's shadow map clip space
    shadow_vp: array<mat4x4<f32>, 3>,
    // Each cascade's x: depth bias (depth units); y: normal offset (world units); z: texels per
    // world unit; w: world units per depth unit
    cascade: array<vec4<f32>, 3>,
    // xyz: where each cascade's slice ends (depth back from the view's front); w: the front
    // (relative depth along the eye)
    splits: vec4<f32>,
    // y: 1 when there are shadow maps
    shadow: vec4<f32>,
    // Soft shadows. x: tangent of the sun's apparent radius (0: sharp); w: the scene's depth
    // (world units: how far the blocker search reaches)
    soft: vec4<f32>,
    // Ambient occlusion. xyz: the view's right; w: strength (0 off)
    ao_right: vec4<f32>,
    // xyz: the view's up; w: the disc's radius in pixels
    ao_up: vec4<f32>,
    // x: world units a pixel; y: reach (world units); z: world units per depth unit; w: the
    // tone curve (0 filmic, 1 Reinhard, 2 neutral, 3 linear)
    ao: vec4<f32>,
    lights: array<Light, 16>,
    // rgb: fog colour (linear); w: 1 when there is fog
    fog_rgb: vec4<f32>,
    // x: near, y: far (distances), z: the front of the scene along the view (relative depth)
    fog_d: vec4<f32>,
    // rgb: white balance multiplier
    wb: vec4<f32>,
    // x: background kind (0 sky, 1 solid or gradient, 2 image)
    bg_kind: vec4<f32>,
    // rgb: the background's bottom (solid: its colour) and top, linear
    bg_bottom: vec4<f32>,
    bg_top: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var tex: texture_2d_array<f32>;
@group(0) @binding(2) var tex_sampler: sampler;
@group(0) @binding(3) var shadow_map: texture_depth_2d_array;
@group(0) @binding(4) var shadow_sampler: sampler_comparison;
// Baked indirect light (LIGHTBAKE), RGBM: colour × alpha × 8.
@group(0) @binding(5) var lm_tex: texture_2d<f32>;
@group(0) @binding(6) var lm_sampler: sampler;
// The opaque surfaces' depth (a pre-pass), for ambient occlusion.
@group(0) @binding(7) var ao_depth: texture_depth_2d;

// Neighbours the ambient occlusion and the soft shadows look at (AO_TAPS, SOFT_TAPS).
const TAPS: i32 = 16;
// Most texels a penumbra spans (SOFT_MAX_TEXELS); how far a neighbour must rise (AO_BIAS).
const SOFT_MAX: f32 = 24.0;
const AO_BIAS: f32 = 0.1;

// The background image (shown as it is), sampled nearest.
@group(0) @binding(8) var bg_tex: texture_2d<f32>;
@group(0) @binding(9) var bg_sampler: sampler;

// The material table: roughness, metallic, texture layer (−1: none), opacity; MAT_ROW rows
// across.
@group(0) @binding(10) var materials: texture_2d<f32>;
const MAT_ROW: u32 = 256u;

// A triangle's corner.
struct VI {
    @location(0) p: vec3<f32>,
    // The normal, folded onto a square (octahedral; see `unoct`).
    @location(1) n: vec2<f32>,
    @location(2) c: vec4<f32>,
    // Its row in the material table.
    @location(4) mat: u32,
};
// A corner's second stream (only buffers with textures or baked light have one).
struct VX {
    @location(3) uv: vec2<f32>,
    // lightmap coordinates of the front (xy) and back (zw); negative: none
    @location(8) lm: vec4<f32>,
};
// A line's end.
struct VL {
    @location(0) p: vec3<f32>,
    @location(2) c: vec4<f32>,
};
// A corner's position alone (the shadow map and the depth pre-pass).
struct VP {
    @location(0) p: vec3<f32>,
};

// The unit normal a folded one (two numbers on the square −1 … 1) stands for.
fn unoct(e: vec2<f32>) -> vec3<f32> {
    var n = vec3<f32>(e.x, e.y, 1.0 - abs(e.x) - abs(e.y));
    let t = max(-n.z, 0.0);
    n.x = n.x + select(t, -t, n.x >= 0.0);
    n.y = n.y + select(t, -t, n.y >= 0.0);
    return normalize(n);
}

fn material(id: u32) -> vec4<f32> {
    return textureLoad(materials, vec2<u32>(id % MAT_ROW, id / MAT_ROW), 0);
}
// An instance's placement: the rows of a 3 × 4 matrix (block coordinates to the view's, relative
// to its origin). The base geometry draws with the identity.
struct II {
    @location(5) r0: vec4<f32>,
    @location(6) r1: vec4<f32>,
    @location(7) r2: vec4<f32>,
};

fn place(i: II, p: vec3<f32>) -> vec3<f32> {
    let q = vec4<f32>(p, 1.0);
    return vec3<f32>(dot(i.r0, q), dot(i.r1, q), dot(i.r2, q));
}

fn turn(i: II, n: vec3<f32>) -> vec3<f32> {
    let t = vec3<f32>(dot(i.r0.xyz, n), dot(i.r1.xyz, n), dot(i.r2.xyz, n));
    let l = length(t);
    return select(n, t / l, l > 1e-12);
}
struct VO {
    @builtin(position) pos: vec4<f32>,
    @location(0) c: vec4<f32>,
    @location(1) n: vec3<f32>,
    @location(2) wp: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) m: vec4<f32>,
    @location(5) lm: vec4<f32>,
};

const PI: f32 = 3.14159265;

fn lin(c: vec3<f32>) -> vec3<f32> {
    return pow(c, vec3<f32>(2.2));
}

// The target holds display (sRGB-encoded) values, as egui shows them.
fn enc(c: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(pow(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2)), 1.0);
}

// The neutral curve (cadaddy_render::light::neutral).
fn neutral(c0: vec3<f32>) -> vec3<f32> {
    let lo = min(c0.r, min(c0.g, c0.b));
    let offset = select(0.04, lo - 6.25 * lo * lo, lo < 0.08);
    var c = c0 - vec3<f32>(offset);
    let peak = max(c.r, max(c.g, c.b));
    if (peak < 0.76) {
        return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    let d = 1.0 - 0.76;
    let np = 1.0 - d * d / (peak + d - 0.76);
    c = c * (np / peak);
    let g = 1.0 - 1.0 / (0.15 * (peak - np) + 1.0);
    return clamp(mix(c, vec3<f32>(np), g), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Exposure and the tone curve (cadaddy_render::light::tone_curve).
fn tone_curve(c: vec3<f32>) -> vec3<f32> {
    let x = max(c * u.wb.rgb * u.params.z * 0.8, vec3<f32>(0.0));
    let op = u.ao.w;
    if (op < 0.5) {
        return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if (op < 1.5) {
        return clamp(x * (vec3<f32>(1.0) + x / 16.0) / (vec3<f32>(1.0) + x), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if (op < 2.5) {
        return neutral(x);
    }
    return clamp(x, vec3<f32>(0.0), vec3<f32>(1.0));
}

// Exposure and the tone curve, then the sRGB curve.
fn tonemap(c: vec3<f32>) -> vec3<f32> {
    let y = tone_curve(c);
    let lo = y * 12.92;
    let hi = 1.055 * pow(y, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, y <= vec3<f32>(0.0031308));
}

fn corner(v: VI, i: II) -> VO {
    var o: VO;
    let p = place(i, v.p);
    o.pos = u.vp * vec4<f32>(p, 1.0);
    o.c = vec4<f32>(lin(v.c.rgb), v.c.a);
    o.n = turn(i, unoct(v.n));
    o.wp = p;
    o.uv = vec2<f32>(0.0);
    o.m = material(v.mat);
    o.lm = vec4<f32>(-1.0);
    return o;
}

@vertex
fn vs_tri(v: VI, i: II) -> VO {
    return corner(v, i);
}

// With the second stream: texture and lightmap coordinates.
@vertex
fn vs_tri_x(v: VI, i: II, x: VX) -> VO {
    var o = corner(v, i);
    o.uv = x.uv;
    o.lm = x.lm;
    return o;
}

// Lines sit a little in front of the faces they lie on. A corner whose alpha is 254 (253,
// 252, 251) is a copy of its line nudged a pixel along the view's right (up, left, down); 250
// to 247 the same two pixels: the Systems view draws each run's edges as many times as its
// weight needs (line_copies). Below that, every 9 steps of alpha make the line one 27th more
// see-through (line_alpha_code: a see-through run's edges).
@vertex
fn vs_line(v: VL, i: II) -> VO {
    var o: VO;
    let raw = 255 - i32(round(v.c.a * 255.0));
    let code = raw % 9;
    let opacity = 1.0 - f32(min(raw / 9, 27)) / 27.0;
    var nudge = vec3<f32>(0.0);
    if (code >= 1 && code <= 8) {
        let c = (code - 1) % 4;
        let along = select(u.ao_up.xyz, u.ao_right.xyz, c % 2 == 0);
        let sign = select(1.0, -1.0, c >= 2);
        let step = select(1.0, 2.0, code >= 5);
        nudge = along * (u.ao.x * step * sign);
    }
    let p = place(i, v.p) + nudge;
    o.pos = u.vp * vec4<f32>(p, 1.0);
    o.pos.z = o.pos.z - 0.002 * o.pos.w;
    o.c = vec4<f32>(lin(v.c.rgb), opacity);
    o.n = turn(i, vec3<f32>(0.0, 0.0, 1.0));
    o.wp = p;
    o.uv = vec2<f32>(0.0);
    o.m = vec4<f32>(0.6, 0.0, -1.0, 1.0);
    o.lm = vec4<f32>(-1.0);
    return o;
}

// The shadow passes' own: the cascade being drawn.
struct Cast {
    vp: mat4x4<f32>,
};
@group(0) @binding(11) var<uniform> slice: Cast;

// The sun's view of one cascade, for its shadow map.
@vertex
fn vs_shadow(v: VP, i: II) -> @builtin(position) vec4<f32> {
    return slice.vp * vec4<f32>(place(i, v.p), 1.0);
}

// The view's opaque surfaces, for the ambient occlusion's depth pre-pass.
@vertex
fn vs_depth(v: VP, i: II) -> @builtin(position) vec4<f32> {
    return u.vp * vec4<f32>(place(i, v.p), 1.0);
}

// The sky behind a Realistic view: a full-screen triangle, horizon to zenith.
struct BgO {
    @builtin(position) pos: vec4<f32>,
    // x: across (0 left … 1 right), y: up (0 bottom … 1 top)
    @location(0) at: vec2<f32>,
};
@vertex
fn vs_bg(@builtin(vertex_index) i: u32) -> BgO {
    var o: BgO;
    let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(i & 2u) * 2.0 - 1.0;
    o.pos = vec4<f32>(x, y, 1.0, 1.0);
    o.at = vec2<f32>(x * 0.5 + 0.5, y * 0.5 + 0.5);
    return o;
}
@fragment
fn fs_bg(o: BgO) -> @location(0) vec4<f32> {
    let t = clamp(o.at.y, 0.0, 1.0);
    if (u.bg_kind.x > 1.5) {
        let size = vec2<f32>(textureDimensions(bg_tex));
        let px = min(floor(vec2<f32>(clamp(o.at.x, 0.0, 1.0), 1.0 - t) * size), size - vec2<f32>(1.0));
        return vec4<f32>(textureSampleLevel(bg_tex, bg_sampler, (px + vec2<f32>(0.5)) / size, 0.0).rgb, 1.0);
    }
    if (u.bg_kind.x > 0.5) {
        return vec4<f32>(tonemap(mix(u.bg_bottom.rgb, u.bg_top.rgb, t)), 1.0);
    }
    let c = mix(u.horizon.rgb, u.zenith.rgb, pow(t, 0.8));
    return vec4<f32>(tonemap(c), 1.0);
}

// Fog by the point's distance from the front of the scene (cadaddy_render::light::apply_fog).
fn fogged(c: vec3<f32>, wp: vec3<f32>) -> vec3<f32> {
    if (u.fog_rgb.w < 0.5) {
        return c;
    }
    let dist = u.fog_d.z - dot(wp, normalize(u.eye.xyz));
    let amount = clamp((dist - u.fog_d.x) / max(u.fog_d.y - u.fog_d.x, 1e-6), 0.0, 1.0);
    return mix(c, u.fog_rgb.rgb, amount);
}

fn brdf_cos(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, base: vec3<f32>, rough: f32, metal: f32) -> vec3<f32> {
    let nl = dot(n, l);
    if (nl <= 0.0) {
        return vec3<f32>(0.0);
    }
    let nv = max(dot(n, v), 1e-4);
    let h = normalize(l + v);
    let nh = max(dot(n, h), 0.0);
    let vh = max(dot(v, h), 0.0);
    let a = clamp(rough, 0.04, 1.0) * clamp(rough, 0.04, 1.0);
    let a2 = a * a;
    let dd = nh * nh * (a2 - 1.0) + 1.0;
    let d = a2 / max(PI * dd * dd, 1e-8);
    let vis = 0.5 / max(nl * sqrt(nv * nv * (1.0 - a2) + a2) + nv * sqrt(nl * nl * (1.0 - a2) + a2), 1e-8);
    let f0 = mix(vec3<f32>(0.04), base, metal);
    let f = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - vh, 5.0);
    let diffuse = (vec3<f32>(1.0) - f) * (1.0 - metal) * base / PI;
    return (diffuse + vec3<f32>(d * vis) * f) * nl;
}

fn ambient(n: vec3<f32>, base: vec3<f32>, rough: f32, metal: f32) -> vec3<f32> {
    let up = clamp(n.z, -1.0, 1.0);
    let sky = mix(u.horizon.rgb, u.zenith.rgb, max(up, 0.0));
    var env = mix(u.ground.rgb, sky, up * 0.5 + 0.5);
    let grey = (env.r + env.g + env.b) / 3.0;
    env = mix(env, vec3<f32>(grey), 0.5);
    return surround(env, base, rough, metal);
}

// What light `env` arriving from all around does on a surface (cadaddy_render::light::surround).
fn surround(env: vec3<f32>, base: vec3<f32>, rough: f32, metal: f32) -> vec3<f32> {
    let kd = (1.0 - metal) * 0.96;
    let spec = mix(vec3<f32>(0.04), base, metal);
    let gloss = clamp(1.0 - rough, 0.0, 1.0) * 0.5;
    return env * (base * kd + spec * (0.3 + gloss));
}

// The `k`-th of `n` points of a golden-angle spiral filling the unit disc
// (cadaddy_render::ao::disc).
fn disc(k: i32, n: i32) -> vec2<f32> {
    let a = f32(k) * 2.39996323;
    let r = sqrt((f32(k) + 0.5) / f32(n));
    return vec2<f32>(cos(a), sin(a)) * r;
}

// How open to the sky the surface at pixel `pos` with normal `n` is (1 open … 0 enclosed):
// neighbours on a disc that rise above its tangent plane within the reach shade it
// (cadaddy_render::ao::occlusion).
fn occlusion(pos: vec2<f32>, n: vec3<f32>) -> f32 {
    if (u.ao_right.w <= 0.0 || u.ao_up.w < 1.0) {
        return 1.0;
    }
    let dims = vec2<i32>(textureDimensions(ao_depth));
    let pix = vec2<i32>(floor(pos));
    if (any(pix < vec2<i32>(0)) || any(pix >= dims)) {
        return 1.0;
    }
    let raw0 = textureLoad(ao_depth, pix, 0);
    if (raw0 >= 1.0) {
        return 1.0;
    }
    let z0 = (0.5 - raw0) * u.ao.z;
    let nv = vec3<f32>(dot(n, u.ao_right.xyz), dot(n, u.ao_up.xyz), dot(n, u.eye.xyz));
    var occ = 0.0;
    for (var k = 0; k < TAPS; k = k + 1) {
        let s = vec2<i32>(floor(pos + disc(k, TAPS) * u.ao_up.w));
        if (any(s < vec2<i32>(0)) || any(s >= dims)) {
            continue;
        }
        let off = vec2<f32>(s - pix);
        if (off.x == 0.0 && off.y == 0.0) {
            continue;
        }
        let raw = textureLoad(ao_depth, s, 0);
        if (raw >= 1.0) {
            continue;
        }
        let d = vec3<f32>(off.x * u.ao.x, -off.y * u.ao.x, (0.5 - raw) * u.ao.z - z0);
        let len = length(d);
        if (len <= 1e-12) {
            continue;
        }
        let rise = max(dot(nv, d) / len - AO_BIAS, 0.0);
        occ = occ + rise * clamp(2.0 - len / u.ao.y, 0.0, 1.0);
    }
    // A crease can hide at most half the disc: that half, fully risen, closes it.
    return clamp(1.0 - u.ao_right.w * 2.0 * occ / f32(TAPS), 0.0, 1.0);
}

// The map at clip position `c`: texture coordinates (0 … 1 inside it).
fn shadow_uv(c: vec4<f32>) -> vec2<f32> {
    return vec2<f32>(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5);
}

fn inside(uv: vec2<f32>) -> bool {
    return uv.x >= 0.0 && uv.y >= 0.0 && uv.x <= 1.0 && uv.y <= 1.0;
}

// How lit by the sun the point is (0 shadowed … 1 lit), by the cascade that holds it
// (cadaddy_render::cascade::Cascades::pick: the first whose slice reaches back to it): sharp
// shadows filter 3 × 3 samples; soft ones find the casters near the point, whose distance sets
// the penumbra's width, then filter over it (percentage-closer soft shadows).
fn sun_visibility(wp: vec3<f32>, n: vec3<f32>) -> f32 {
    if (u.shadow.y < 0.5) {
        return 1.0;
    }
    let depth = u.splits.w - dot(wp, normalize(u.eye.xyz));
    var layer = -1;
    var held = -1;
    for (var i = 0; i < 3; i = i + 1) {
        if (!inside(shadow_uv(u.shadow_vp[i] * vec4<f32>(wp, 1.0)))) {
            continue;
        }
        if (depth <= u.splits[i] || i == 2) {
            layer = i;
            break;
        }
        if (held < 0) {
            held = i;
        }
    }
    if (layer < 0) {
        layer = held;
    }
    if (layer < 0) {
        return 1.0;
    }
    let cs = u.cascade[layer];
    let c = u.shadow_vp[layer] * vec4<f32>(wp + n * cs.y, 1.0);
    let uv = shadow_uv(c);
    if (!inside(uv)) {
        return 1.0;
    }
    let size = vec2<f32>(textureDimensions(shadow_map));
    let texel = 1.0 / size.x;
    let zr = c.z - cs.x;
    if (u.soft.x > 0.0) {
        let at = uv * size;
        let search = clamp(u.soft.x * u.soft.w * cs.z, 1.0, SOFT_MAX);
        var blockers = 0.0;
        var count = 0.0;
        for (var k = 0; k < TAPS; k = k + 1) {
            let t = vec2<i32>(floor(at + disc(k, TAPS) * search));
            if (any(t < vec2<i32>(0)) || any(t >= vec2<i32>(size))) {
                continue;
            }
            let d = textureLoad(shadow_map, t, layer, 0);
            if (d < zr) {
                blockers = blockers + d;
                count = count + 1.0;
            }
        }
        if (count < 0.5) {
            return 1.0;
        }
        let gap = (zr - blockers / count) * cs.w;
        let radius = clamp(gap * u.soft.x * cs.z, 1.0, SOFT_MAX);
        var lit = 0.0;
        for (var k = 0; k < TAPS; k = k + 1) {
            lit = lit + textureSampleCompareLevel(shadow_map, shadow_sampler, uv + disc(k, TAPS) * radius * texel, layer, zr);
        }
        return lit / f32(TAPS);
    }
    var sum = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            sum = sum + textureSampleCompareLevel(shadow_map, shadow_sampler, uv + vec2<f32>(f32(x), f32(y)) * texel, layer, zr);
        }
    }
    return sum / 9.0;
}

// What an area light gives a point (cadaddy_render::light::area_light): xyz the direction
// standing for it, w the projected solid angle of its face above the point's horizon (0: none).
fn area_light(l: Light, p: vec3<f32>, n: vec3<f32>, v: vec3<f32>) -> vec4<f32> {
    let nf = l.dir.xyz;
    let front = dot(p - l.pos.xyz, nf);
    if (front <= 1e-9) {
        return vec4<f32>(0.0);
    }
    let ax = l.att.yzw;
    let wx = cross(nf, ax);
    let hu = ax * l.dir.w;
    let hw = wx * l.rgb.w;
    var rel = array<vec3<f32>, 4>(l.pos.xyz - hu - hw - p, l.pos.xyz + hu - hw - p, l.pos.xyz + hu + hw - p, l.pos.xyz - hu + hw - p);
    var cut: array<vec3<f32>, 8>;
    var count = 0;
    for (var i = 0; i < 4; i = i + 1) {
        let a = rel[i];
        let b = rel[(i + 1) % 4];
        let da = dot(a, n);
        let db = dot(b, n);
        if (da >= 0.0 && count < 8) {
            cut[count] = a;
            count = count + 1;
        }
        if ((da >= 0.0) != (db >= 0.0) && count < 8) {
            cut[count] = a + (b - a) * (da / (da - db));
            count = count + 1;
        }
    }
    if (count < 3) {
        return vec4<f32>(0.0);
    }
    var sum = 0.0;
    var mid = vec3<f32>(0.0);
    for (var i = 0; i < count; i = i + 1) {
        let a = normalize(cut[i]);
        let b = normalize(cut[(i + 1) % count]);
        mid = mid + a;
        let c = cross(a, b);
        let len = length(c);
        if (len > 1e-12) {
            sum = sum + acos(clamp(dot(a, b), -1.0, 1.0)) * dot(n, c / len);
        }
    }
    let psa = abs(sum) * 0.5;
    if (psa <= 0.0) {
        return vec4<f32>(0.0);
    }
    let r = n * (2.0 * dot(n, v)) - v;
    let rd = dot(r, nf);
    var spot = l.pos.xyz;
    if (rd < -1e-9) {
        let q = p + r * (-front / rd) - l.pos.xyz;
        spot = l.pos.xyz + ax * clamp(dot(q, ax), -l.dir.w, l.dir.w) + wx * clamp(dot(q, wx), -l.rgb.w, l.rgb.w);
    }
    let to = spot - p;
    var dir = to / max(length(to), 1e-12);
    if (dot(dir, n) <= 0.05) {
        dir = normalize(mid);
    }
    return vec4<f32>(dir, psa);
}

fn physical(o: VO, n: vec3<f32>, back: bool) -> vec4<f32> {
    var base = o.c.rgb;
    if (o.m.z >= 0.0) {
        base = base * textureSample(tex, tex_sampler, vec2<f32>(o.uv.x, 1.0 - o.uv.y), i32(o.m.z + 0.5)).rgb;
    }
    let rough = o.m.x;
    let metal = o.m.y;
    let v = normalize(u.eye.xyz);
    // Ambient occlusion on opaque surfaces (see-through ones are not in the depth pre-pass).
    var open = 1.0;
    if (o.m.w >= 0.99) {
        open = occlusion(o.pos.xy, n);
    }
    var col = ambient(n, base, rough, metal) * open;
    if (o.lm.x >= 0.0) {
        let t = textureSampleLevel(lm_tex, lm_sampler, select(o.lm.xy, o.lm.zw, back), 0.0);
        col = surround(t.rgb * t.a * 8.0, base, rough, metal) * open;
    }
    if (u.sun_dir.w > 0.5) {
        col = col + u.sun_rgb.rgb * sun_visibility(o.wp, n) * brdf_cos(n, v, normalize(u.sun_dir.xyz), base, rough, metal);
    }
    let count = i32(u.params.w);
    for (var i = 0; i < 16; i = i + 1) {
        if (i >= count) {
            break;
        }
        let l = u.lights[i];
        if (l.pos.w < 0.5) {
            col = col + l.rgb.rgb * brdf_cos(n, v, normalize(l.pos.xyz), base, rough, metal);
            continue;
        }
        if (l.pos.w > 2.5) {
            let a = area_light(l, o.wp, n, v);
            if (a.w > 0.0) {
                col = col + l.rgb.rgb * (a.w / max(dot(n, a.xyz), 1e-3)) * brdf_cos(n, v, a.xyz, base, rough, metal);
            }
            continue;
        }
        let to = l.pos.xyz - o.wp;
        let dist = length(to);
        if (dist < 1e-6) {
            continue;
        }
        let ld = to / dist;
        let dm = max(dist * u.origin.w, 0.05);
        var fall = 1.0;
        if (l.att.x > 1.5) {
            fall = 1.0 / (dm * dm);
        } else if (l.att.x > 0.5) {
            fall = 1.0 / dm;
        }
        var cone = 1.0;
        if (l.pos.w > 1.5) {
            cone = clamp((dot(-ld, l.dir.xyz) - l.rgb.w) / max(l.dir.w - l.rgb.w, 1e-4), 0.0, 1.0);
        }
        col = col + l.rgb.rgb * (fall * cone) * brdf_cos(n, v, ld, base, rough, metal);
    }
    return vec4<f32>(tonemap(fogged(col, o.wp)), o.m.w);
}

@fragment
fn fs_tri(o: VO) -> @location(0) vec4<f32> {
    if (u.params.x > 0.5) {
        return vec4<f32>(u.bg.rgb, 1.0);
    }
    var n = normalize(o.n);
    // Seen from its back (the corners turn clockwise from the eye).
    let back = dot(n, u.eye.xyz) < 0.0;
    if (back) {
        n = -n;
    }
    if (u.params.y > 0.5) {
        return physical(o, n, back);
    }
    let d = max(dot(n, normalize(u.light.xyz)), 0.0);
    var col = o.c.rgb * (0.3 + 0.7 * d);
    if (u.bg.a > 0.5) {
        let h = normalize(normalize(u.light.xyz) + u.eye.xyz);
        col = col + vec3<f32>(pow(max(dot(n, h), 0.0), 24.0) * 0.35);
    }
    // See-through surfaces (a ghosted shell) blend over what is behind them.
    return vec4<f32>(enc(col).rgb, o.m.w);
}

@fragment
fn fs_line(o: VO) -> @location(0) vec4<f32> {
    return vec4<f32>(enc(o.c.rgb).rgb, o.c.a);
}
