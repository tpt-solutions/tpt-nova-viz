// Front-to-back DVR. One fullscreen triangle; each fragment casts one ray through the volume.
// Mirrors the CPU reference in tpt-nova-viz-volume (`render_dvr`): same sampling rule, same
// window/level mapping, and the same opacity correction for the step length.

struct Params {
    eye: vec4<f32>,
    forward: vec4<f32>,
    right: vec4<f32>,
    // xyz: camera up (right x forward); w: tan(fov_y / 2)
    up: vec4<f32>,
    // xyz: world extent of the volume (the minimum is the origin)
    bmax: vec4<f32>,
    spacing: vec4<f32>,
    dims: vec4<u32>,
    // x: step, y: density, z: window, w: level
    shading: vec4<f32>,
    // xyz: clip normal, w: offset; kept where dot(n, p) - offset >= 0
    clip: vec4<f32>,
    // x: width, y: height, z: aspect, w: 1 when the clip plane is active
    screen: vec4<f32>,
};

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var vol: texture_3d<f32>;
@group(0) @binding(2) var<storage, read> lut: array<vec4<f32>>;

const MAX_STEPS: u32 = 65536u;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(i & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn fetch(x: i32, y: i32, z: i32) -> f32 {
    return textureLoad(vol, vec3<i32>(x, y, z), 0).r;
}

// Returns (value, valid). Trilinear, valid within half a voxel of the grid, as on the CPU.
fn sample(pos: vec3<f32>) -> vec2<f32> {
    let max_idx = vec3<f32>(p.dims.xyz) - vec3<f32>(1.0);
    let local = pos / p.spacing.xyz - vec3<f32>(0.5);
    if (any(local < vec3<f32>(-0.5)) || any(local - max_idx > vec3<f32>(0.5))) {
        return vec2<f32>(0.0, 0.0);
    }
    let c = clamp(local, vec3<f32>(0.0), max_idx);
    let i0 = floor(c);
    let f = c - i0;
    let x0 = i32(i0.x);
    let y0 = i32(i0.y);
    let z0 = i32(i0.z);
    let x1 = min(x0 + 1, i32(max_idx.x));
    let y1 = min(y0 + 1, i32(max_idx.y));
    let z1 = min(z0 + 1, i32(max_idx.z));
    let c00 = mix(fetch(x0, y0, z0), fetch(x1, y0, z0), f.x);
    let c10 = mix(fetch(x0, y1, z0), fetch(x1, y1, z0), f.x);
    let c01 = mix(fetch(x0, y0, z1), fetch(x1, y0, z1), f.x);
    let c11 = mix(fetch(x0, y1, z1), fetch(x1, y1, z1), f.x);
    let c0 = mix(c00, c10, f.y);
    let c1 = mix(c01, c11, f.y);
    return vec2<f32>(mix(c0, c1, f.z), 1.0);
}

fn window_level(v: f32) -> f32 {
    let window = p.shading.z;
    let level = p.shading.w;
    if (window <= 0.0) {
        return select(0.0, 1.0, v >= level);
    }
    return clamp((v - (level - window * 0.5)) / window, 0.0, 1.0);
}

// Colour and unit-step opacity from the lookup table, linearly interpolated over 0..=1.
fn lut_at(t: f32) -> vec4<f32> {
    let n = arrayLength(&lut);
    let x = clamp(t, 0.0, 1.0) * f32(n - 1u);
    let i0 = u32(floor(x));
    let i1 = min(i0 + 1u, n - 1u);
    return mix(lut[i0], lut[i1], x - floor(x));
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let u = frag.x / p.screen.x * 2.0 - 1.0;
    let v = 1.0 - frag.y / p.screen.y * 2.0;
    let tan_half = p.up.w;
    let dir = normalize(p.forward.xyz + p.right.xyz * (u * tan_half * p.screen.z) + p.up.xyz * (v * tan_half));
    let eye = p.eye.xyz;

    let inv = vec3<f32>(1.0) / dir;
    let t1 = (vec3<f32>(0.0) - eye) * inv;
    let t2 = (p.bmax.xyz - eye) * inv;
    let tmin = max(max(min(t1.x, t2.x), min(t1.y, t2.y)), min(t1.z, t2.z));
    let tmax = min(min(max(t1.x, t2.x), max(t1.y, t2.y)), max(t1.z, t2.z));
    if (tmax < max(tmin, 0.0)) {
        return vec4<f32>(0.0);
    }

    let ds = p.shading.x;
    let density = p.shading.y;
    var t = max(tmin, 0.0) + ds * 0.5;
    var acc = vec3<f32>(0.0);
    var a = 0.0;
    for (var k = 0u; k < MAX_STEPS; k = k + 1u) {
        if (t >= tmax || a >= 0.99) {
            break;
        }
        let pos = eye + dir * t;
        t = t + ds;
        if (p.screen.w > 0.5 && dot(p.clip.xyz, pos) - p.clip.w < 0.0) {
            continue;
        }
        let s = sample(pos);
        if (s.y < 0.5) {
            continue;
        }
        let c = lut_at(window_level(s.x));
        // The table gives opacity for a unit step; correct it for the actual step length.
        let unit_alpha = clamp(c.a * density, 0.0, 1.0);
        let alpha = clamp(1.0 - pow(1.0 - unit_alpha, ds), 0.0, 1.0);
        let w = (1.0 - a) * alpha;
        acc = acc + w * c.rgb;
        a = a + w;
    }
    return vec4<f32>(acc, a);
}
