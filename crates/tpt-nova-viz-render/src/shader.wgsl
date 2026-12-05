// Points, lines and flat-shaded triangles. Positions arrive relative to the eye (f32), and
// `view_proj` already includes the translation back to the eye and the depth remap to 0..1.

struct Uniforms {
    view_proj: mat4x4<f32>,
    // x: width, y: height, in pixels
    viewport: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    // Point sprites: corner in -0.5..0.5 of the square, size in pixels. Zero for other vertices.
    @location(3) corner: vec2<f32>,
    @location(4) size: f32,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) corner: vec2<f32>,
    @location(3) sprite: f32,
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
    let light = normalize(vec3<f32>(0.3, 0.5, 1.0));
    // Two-sided Lambert with a fixed ambient term, so back faces stay visible.
    let shade = 0.25 + 0.75 * abs(dot(n, light));
    return vec4<f32>(i.color.rgb * shade, i.color.a);
}
