// SPDX-License-Identifier: MIT OR Apache-2.0
//! CPU reference material models (`cad_material_driver`).
use crate::CadMaterial;
use std::f64::consts::PI;
use tpt_nova_viz_core::{Color, DVec3};

/// Shades a surface point. `normal`, `light` and `view` are unit vectors pointing away
/// from the surface.
pub trait MaterialModel: Send + Sync {
    fn name(&self) -> &'static str;
    fn shade(&self, m: &CadMaterial, normal: DVec3, light: DVec3, view: DVec3) -> Color;
}

/// Blinn–Phong with a roughness-derived shininess exponent.
#[derive(Debug, Clone, Copy, Default)]
pub struct PhongModel;

/// Cook–Torrance microfacet model (GGX distribution, Smith geometry, Schlick Fresnel).
#[derive(Debug, Clone, Copy, Default)]
pub struct PbrModel;

/// Looks up a built-in model by name (`"phong"`, `"pbr"`).
pub fn material_model(name: &str) -> Option<Box<dyn MaterialModel>> {
    match name {
        "phong" => Some(Box::new(PhongModel)),
        "pbr" => Some(Box::new(PbrModel)),
        _ => None,
    }
}

fn channel(c: Color) -> DVec3 {
    DVec3::new(c.r as f64, c.g as f64, c.b as f64)
}

fn to_color(v: DVec3) -> Color {
    Color::rgb(
        v.x.clamp(0.0, 1.0) as f32,
        v.y.clamp(0.0, 1.0) as f32,
        v.z.clamp(0.0, 1.0) as f32,
    )
}

impl MaterialModel for PhongModel {
    fn name(&self) -> &'static str {
        "phong"
    }

    fn shade(&self, m: &CadMaterial, n: DVec3, l: DVec3, v: DVec3) -> Color {
        let ndl = n.dot(l).max(0.0);
        let h = (l + v).normalize_or_zero();
        let shininess = 2.0 / (m.roughness as f64).max(1e-3).powi(2) - 2.0;
        let spec = n.dot(h).max(0.0).powf(shininess);
        let diffuse = channel(m.diffuse);
        let specular = channel(m.specular);
        to_color(0.1 * diffuse + diffuse * ndl + specular * spec)
    }
}

impl MaterialModel for PbrModel {
    fn name(&self) -> &'static str {
        "pbr"
    }

    fn shade(&self, m: &CadMaterial, n: DVec3, l: DVec3, v: DVec3) -> Color {
        let ndl = n.dot(l).max(0.0);
        let ndv = n.dot(v).max(1e-4);
        if ndl == 0.0 {
            return Color::BLACK;
        }
        let h = (l + v).normalize_or_zero();
        let ndh = n.dot(h).max(0.0);
        let vdh = v.dot(h).max(0.0);
        let rough = (m.roughness as f64).clamp(0.02, 1.0);
        let a = rough * rough;
        let a2 = a * a;
        let denom = ndh * ndh * (a2 - 1.0) + 1.0;
        let d = a2 / (PI * denom * denom);
        let k = (rough + 1.0).powi(2) / 8.0;
        let g = (ndl / (ndl * (1.0 - k) + k)) * (ndv / (ndv * (1.0 - k) + k));
        let base = channel(m.diffuse);
        let metallic = (m.metallic as f64).clamp(0.0, 1.0);
        let f0 = DVec3::splat(0.04) * (1.0 - metallic) + base * metallic;
        let fresnel = f0 + (DVec3::ONE - f0) * (1.0 - vdh).powi(5);
        let specular = fresnel * (d * g / (4.0 * ndl * ndv));
        let diffuse = (DVec3::ONE - fresnel) * (1.0 - metallic) * base / PI;
        // Scale by PI so a white Lambert surface at normal incidence reaches 1.0.
        to_color((diffuse + specular) * ndl * PI)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_surface_is_brighter_than_unlit() {
        let m = CadMaterial::default_material();
        let n = DVec3::Z;
        let v = DVec3::Z;
        for model in [
            material_model("phong").unwrap(),
            material_model("pbr").unwrap(),
        ] {
            let lit = model.shade(&m, n, DVec3::Z, v);
            let dark = model.shade(&m, n, -DVec3::Z, v);
            assert!(lit.r > dark.r, "{}", model.name());
        }
        assert!(material_model("custom").is_none());
    }
}
