// SPDX-License-Identifier: MIT OR Apache-2.0
//! Triangle shading: the fixed-light Lambert term and Cook-Torrance GGX. These follow the
//! shader the removed GPU renderer used, and match the CPU `PbrModel` in `tpt-nova-viz-cad`.
use tpt_nova_viz_core::DVec3;

/// The fixed light direction, normalised.
fn light() -> DVec3 {
    DVec3::new(0.3, 0.5, 1.0).normalize()
}

/// Two-sided Lambert with a fixed ambient term, so back faces stay visible. A degenerate
/// triangle (zero normal) is drawn unlit.
pub(crate) fn lambert(base: [f32; 4], normal: DVec3) -> [f32; 4] {
    let Some(n) = normalised(normal) else {
        return base;
    };
    let shade = 0.25 + 0.75 * n.dot(light()).abs() as f32;
    [base[0] * shade, base[1] * shade, base[2] * shade, base[3]]
}

/// Cook-Torrance GGX on one surface point. `rel` is the point relative to the eye, so the view
/// direction is `-rel`. The normal is flipped to face the eye (two-sided). A degenerate triangle
/// (zero normal) is drawn unlit.
pub(crate) fn pbr(
    base: [f32; 4],
    normal: DVec3,
    rel: DVec3,
    metallic: f32,
    roughness: f32,
) -> [f32; 4] {
    let (Some(n), Some(v)) = (normalised(normal), normalised(-rel)) else {
        return base;
    };
    let n = if n.dot(v) >= 0.0 { n } else { -n };
    let rgb = pbr_rgb(
        [f64::from(base[0]), f64::from(base[1]), f64::from(base[2])],
        n,
        v,
        f64::from(metallic),
        f64::from(roughness),
    );
    [
        rgb[0].clamp(0.0, 1.0) as f32,
        rgb[1].clamp(0.0, 1.0) as f32,
        rgb[2].clamp(0.0, 1.0) as f32,
        base[3],
    ]
}

fn pbr_rgb(base: [f64; 3], n: DVec3, v: DVec3, metallic: f64, roughness: f64) -> [f64; 3] {
    let l = light();
    let ndl = n.dot(l).max(0.0);
    if ndl == 0.0 {
        return [0.0; 3];
    }
    let ndv = n.dot(v).max(1e-4);
    let h = (l + v).normalize_or_zero();
    let ndh = n.dot(h).max(0.0);
    let vdh = v.dot(h).max(0.0);
    let r = roughness.clamp(0.02, 1.0);
    let a = r * r;
    let a2 = a * a;
    let denom = ndh * ndh * (a2 - 1.0) + 1.0;
    let d = a2 / (std::f64::consts::PI * denom * denom);
    let k = (r + 1.0) * (r + 1.0) / 8.0;
    let g = (ndl / (ndl * (1.0 - k) + k)) * (ndv / (ndv * (1.0 - k) + k));
    let m = metallic.clamp(0.0, 1.0);
    let mut out = [0.0; 3];
    for c in 0..3 {
        let f0 = 0.04 * (1.0 - m) + base[c] * m;
        let fresnel = f0 + (1.0 - f0) * (1.0 - vdh).powi(5);
        let specular = fresnel * (d * g / (4.0 * ndl * ndv));
        let diffuse = (1.0 - fresnel) * (1.0 - m) * base[c] / std::f64::consts::PI;
        // Scaled by PI so a white Lambert surface at normal incidence reaches 1.0.
        out[c] = (diffuse + specular) * ndl * std::f64::consts::PI;
    }
    out
}

/// The vector normalised, or `None` when it is zero or not finite.
fn normalised(v: DVec3) -> Option<DVec3> {
    let len = v.length();
    (len > 0.0 && len.is_finite()).then(|| v / len)
}
