// Points, lines and flat-shaded triangles. Positions arrive relative to the eye (f32), and
// `view_proj` already includes the translation back to the eye and the depth remap to 0..1.

struct Uniforms {
    view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    o.clip = u.view_proj * vec4<f32>(v.position, 1.0);
    o.normal = v.normal;
    o.color = v.color;
    return o;
}

@fragment
fn fs_main(i: VsOut) -> @location(0) vec4<f32> {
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
