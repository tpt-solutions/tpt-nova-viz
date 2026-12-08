// Points, lines and flat-shaded triangles. Positions arrive relative to the eye (f32), and
// `view_proj` already includes the translation back to the eye and the depth remap to 0..1.

struct Uniforms {
    view_proj: mat4x4<f32>,
    // x: width, y: height, in pixels
    viewport: vec4<f32>,
    // z: 1 for PBR shading, 0 for Lambert. Metallic and roughness are per vertex.
    surface: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    // Point sprites: corner in -0.5..0.5 of the square, size in pixels. Zero for other vertices.
    @location(3) corner: vec2<f32>,
    @location(4) size: f32,
    @location(5) material: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) corner: vec2<f32>,
    @location(3) sprite: f32,
    // Position relative to the eye, so the view direction is -rel.
    @location(4) rel: vec3<f32>,
    @location(5) material: vec2<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    let clip = u.view_proj * vec4<f32>(v.position, 1.0);
    let offset = v.corner * v.size * 2.0 / u.viewport.xy;
    o.clip = vec4<f32>(clip.xy + offset * clip.w, clip.z, clip.w);
    o.normal = v.normal;
    o.color = v.color;
    o.corner = v.corner;
    o.sprite = select(0.0, 1.0, v.size > 0.0);
    o.rel = v.position;
    o.material = v.material;
    return o;
}

// Instanced sprites: one instance per point. The square's six corners come from the vertex
// index, so the GPU reads 32 bytes per sprite rather than 360.
struct SpriteIn {
    @location(0) position: vec3<f32>,
    @location(1) size: f32,
    @location(2) color: vec4<f32>,
};

const SQUARE: array<vec2<f32>, 6> = array<vec2<f32>, 6>(
    vec2<f32>(-0.5, -0.5),
    vec2<f32>(0.5, -0.5),
    vec2<f32>(0.5, 0.5),
    vec2<f32>(-0.5, -0.5),
    vec2<f32>(0.5, 0.5),
    vec2<f32>(-0.5, 0.5),
);

@vertex
fn vs_sprite(@builtin(vertex_index) index: u32, s: SpriteIn) -> VsOut {
    var o: VsOut;
    let clip = u.view_proj * vec4<f32>(s.position, 1.0);
    let corner = SQUARE[index % 6u];
    let offset = corner * s.size * 2.0 / u.viewport.xy;
    o.clip = vec4<f32>(clip.xy + offset * clip.w, clip.z, clip.w);
    o.normal = vec3<f32>(0.0);
    o.color = s.color;
    o.corner = corner;
    o.sprite = 1.0;
    o.rel = s.position;
    o.material = vec2<f32>(0.0);
    return o;
}

@fragment
fn fs_main(i: VsOut) -> @location(0) vec4<f32> {
    // Point sprites are discs: drop fragments outside the inscribed circle of the square.
    if (i.sprite > 0.5 && length(i.corner) > 0.5) {
        discard;
    }
    // Zero normal means an unlit primitive (points and lines).
    let len2 = dot(i.normal, i.normal);
    if (len2 == 0.0) {
        return i.color;
    }
    let n = i.normal * inverseSqrt(len2);
    if (u.surface.z > 0.5) {
        let v = normalize(-i.rel);
        // Two-sided: shade the side that faces the eye.
        let nf = select(-n, n, dot(n, v) >= 0.0);
        let c = pbr(i.color.rgb, nf, v, i.material.x, i.material.y);
        return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), i.color.a);
    }
    let light = normalize(vec3<f32>(0.3, 0.5, 1.0));
    // Two-sided Lambert with a fixed ambient term, so back faces stay visible.
    let shade = 0.25 + 0.75 * abs(dot(n, light));
    return vec4<f32>(i.color.rgb * shade, i.color.a);
}

const PI: f32 = 3.14159265358979;

// Cook-Torrance with GGX, Smith geometry and Schlick Fresnel. Matches `PbrModel` on the CPU.
fn pbr(base: vec3<f32>, n: vec3<f32>, v: vec3<f32>, metallic: f32, roughness: f32) -> vec3<f32> {
    let l = normalize(vec3<f32>(0.3, 0.5, 1.0));
    let ndl = max(dot(n, l), 0.0);
    if (ndl == 0.0) {
        return vec3<f32>(0.0);
    }
    let ndv = max(dot(n, v), 1e-4);
    let h = normalize(l + v);
    let ndh = max(dot(n, h), 0.0);
    let vdh = max(dot(v, h), 0.0);
    let r = clamp(roughness, 0.02, 1.0);
    let a = r * r;
    let a2 = a * a;
    let denom = ndh * ndh * (a2 - 1.0) + 1.0;
    let d = a2 / (PI * denom * denom);
    let k = (r + 1.0) * (r + 1.0) / 8.0;
    let g = (ndl / (ndl * (1.0 - k) + k)) * (ndv / (ndv * (1.0 - k) + k));
    let m = clamp(metallic, 0.0, 1.0);
    let f0 = vec3<f32>(0.04) * (1.0 - m) + base * m;
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - vdh, 5.0);
    let specular = fresnel * (d * g / (4.0 * ndl * ndv));
    let diffuse = (vec3<f32>(1.0) - fresnel) * (1.0 - m) * base / PI;
    // Scaled by PI so a white Lambert surface at normal incidence reaches 1.0.
    return (diffuse + specular) * ndl * PI;
}

// Text glyphs: the anchor is projected, then the glyph's pixel offset (y down) is added. The
// texel is read from the atlas, and its red channel is the glyph's coverage.
struct GlyphIn {
    @location(0) position: vec3<f32>,
    @location(1) offset: vec2<f32>,
    @location(2) texel: vec2<f32>,
    @location(3) color: vec4<f32>,
};

struct GlyphOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) texel: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@group(1) @binding(0) var glyph_atlas: texture_2d<f32>;

@vertex
fn vs_glyph(v: GlyphIn) -> GlyphOut {
    var o: GlyphOut;
    let clip = u.view_proj * vec4<f32>(v.position, 1.0);
    let offset = vec2<f32>(v.offset.x, -v.offset.y) * 2.0 / u.viewport.xy;
    o.clip = vec4<f32>(clip.xy + offset * clip.w, clip.z, clip.w);
    o.texel = v.texel;
    o.color = v.color;
    return o;
}

// Screen-space triangles (vector text): the vertex colour, with no texture.
@fragment
fn fs_flat(i: GlyphOut) -> @location(0) vec4<f32> {
    return i.color;
}

@fragment
fn fs_glyph(i: GlyphOut) -> @location(0) vec4<f32> {
    let coverage = textureLoad(glyph_atlas, vec2<i32>(floor(i.texel)), 0).r;
    return vec4<f32>(i.color.rgb, i.color.a * coverage);
}

// Distance-field glyphs: the atlas holds a signed distance remapped so that the glyph edge is at
// 0.5. The edge is blended over about one screen pixel, so it stays smooth when the glyph is
// drawn larger or smaller than its bitmap.
@fragment
fn fs_glyph_sdf(i: GlyphOut) -> @location(0) vec4<f32> {
    let d = textureLoad(glyph_atlas, vec2<i32>(floor(i.texel)), 0).r;
    let aa = max(fwidth(d), 0.0001);
    let coverage = smoothstep(0.5 - aa, 0.5 + aa, d);
    return vec4<f32>(i.color.rgb, i.color.a * coverage);
}
