// SPDX-License-Identifier: MIT OR Apache-2.0
//! CPU software renderer for CAD models: z-buffered, flat-shaded triangles.
//!
//! This is a reference path for the CPU material models, not a GPU renderer. There are no
//! textures, shadows or anti-aliasing, and triangles with any vertex at or behind the eye
//! are skipped instead of clipped, so keep the camera outside the model.
use crate::components::CadModel;
use crate::material::material_model;
use tpt_nova_viz_core::{widen, DVec3, RgbaImage, ViewParams, VizError, VizResult};

/// Projects a world point to `(x px, y px, depth)` with depth in normalised device units.
fn project(view: &ViewParams, p: DVec3, w: u32, h: u32) -> Option<(f64, f64, f64)> {
    let clip = view.view_proj * p.extend(1.0);
    if clip.w <= 0.0 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    Some((
        (ndc.x * 0.5 + 0.5) * w as f64,
        (1.0 - (ndc.y * 0.5 + 0.5)) * h as f64,
        ndc.z,
    ))
}

fn edge(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> f64 {
    (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
}

/// Fills one screen-space triangle, keeping the nearest fragment per pixel.
fn rasterize(img: &mut RgbaImage, depth: &mut [f64], tri: [(f64, f64, f64); 3], rgba: [u8; 4]) {
    let (w, h) = (img.width as i64, img.height as i64);
    let [a, b, c] = tri;
    let area = edge((a.0, a.1), (b.0, b.1), (c.0, c.1));
    if area.abs() < 1e-12 {
        return;
    }
    let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as i64;
    let max_x = a.0.max(b.0).max(c.0).ceil().min((w - 1) as f64) as i64;
    let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as i64;
    let max_y = a.1.max(b.1).max(c.1).ceil().min((h - 1) as f64) as i64;
    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let p = (px as f64 + 0.5, py as f64 + 0.5);
            let w0 = edge((b.0, b.1), (c.0, c.1), p) / area;
            let w1 = edge((c.0, c.1), (a.0, a.1), p) / area;
            let w2 = edge((a.0, a.1), (b.0, b.1), p) / area;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let z = w0 * a.2 + w1 * b.2 + w2 * c.2;
            let idx = (py * w + px) as usize;
            if z < depth[idx] {
                depth[idx] = z;
                img.set(px as u32, py as u32, rgba);
            }
        }
    }
}

/// Renders `model` into a `width` × `height` image. Uncovered pixels stay transparent.
///
/// `light` is the direction towards the light in world space. Faces are lit two-sided: each
/// normal is flipped to face the eye. `material` names a shading model, `"phong"` or `"pbr"`.
pub fn render_model(
    model: &CadModel,
    view: &ViewParams,
    width: u32,
    height: u32,
    light: DVec3,
    material: &str,
) -> VizResult<RgbaImage> {
    let shader = material_model(material)
        .ok_or_else(|| VizError::InvalidArgument(format!("unknown material model '{material}'")))?;
    let mut img = RgbaImage::new(width, height);
    let mut depth = vec![f64::INFINITY; width as usize * height as usize];
    let light = light.normalize_or_zero();

    for mesh in &model.meshes {
        let Some(mat) = model.materials.get(mesh.material_index) else {
            continue;
        };
        let m = widen(mesh.transform);
        let world: Vec<DVec3> = mesh
            .vertices
            .iter()
            .map(|v| m.transform_point3(v.as_dvec3()))
            .collect();
        for t in mesh.indices.as_chunks::<3>().0.iter() {
            let (a, b, c) = (
                world[t[0] as usize],
                world[t[1] as usize],
                world[t[2] as usize],
            );
            let normal = (b - a).cross(c - a).normalize_or_zero();
            if normal == DVec3::ZERO {
                continue;
            }
            let centroid = (a + b + c) / 3.0;
            let to_eye = (view.eye - centroid).normalize_or_zero();
            let n = if normal.dot(to_eye) < 0.0 {
                -normal
            } else {
                normal
            };
            let rgba = shader.shade(mat, n, light, to_eye).to_rgba8();
            let (Some(pa), Some(pb), Some(pc)) = (
                project(view, a, width, height),
                project(view, b, width, height),
                project(view, c, width, height),
            ) else {
                continue;
            };
            rasterize(&mut img, &mut depth, [pa, pb, pc], rgba);
        }
    }
    Ok(img)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tpt_nova_viz_core::{Color, Mat4, Vec3};

    fn view_at(eye: DVec3, target: DVec3, size: u32) -> ViewParams {
        let fov = 30f64.to_radians();
        let proj = tpt_nova_viz_core::compat::perspective_rh(fov, 1.0, 0.1, 100.0);
        let view = tpt_nova_viz_core::compat::look_at_rh(eye, target, DVec3::Y);
        ViewParams {
            eye,
            view_proj: proj * view,
            fov_y: fov,
            viewport_height_px: size as f32,
        }
    }

    #[test]
    fn nearer_fragment_wins_the_depth_test() {
        use crate::components::{CadMaterial, CadMesh, CadMetadata, CadNode, CadParts, CadSource};
        let quad = |z: f32, material_index: usize| CadMesh {
            vertices: vec![
                Vec3::new(-1.0, -1.0, z),
                Vec3::new(1.0, -1.0, z),
                Vec3::new(1.0, 1.0, z),
                Vec3::new(-1.0, 1.0, z),
            ],
            normals: vec![Vec3::Z; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            material_index,
            transform: Mat4::IDENTITY,
        };
        let mut red = CadMaterial::default_material();
        red.diffuse = Color::rgb(1.0, 0.0, 0.0);
        let mut blue = CadMaterial::default_material();
        blue.diffuse = Color::rgb(0.0, 0.0, 1.0);
        let node = |name: &str, mesh: usize| CadNode {
            name: name.into(),
            parent: None,
            children: vec![],
            meshes: vec![mesh],
        };
        // The red quad is at z = 2, closer to the eye at z = 6 than the blue quad at z = 0.
        let model = CadModel::from_parts(
            CadSource::Obj {
                path: "two-quads.obj".into(),
            },
            CadParts {
                meshes: vec![quad(0.0, 1), quad(2.0, 0)],
                materials: vec![red, blue],
                nodes: vec![node("far", 0), node("near", 1)],
                metadata: CadMetadata::default(),
            },
        );
        let view = view_at(DVec3::new(0.0, 0.0, 6.0), DVec3::ZERO, 32);
        let img = render_model(&model, &view, 32, 32, DVec3::new(0.3, 0.3, 1.0), "phong").unwrap();
        let [r, _, b, a] = img.get(16, 16);
        assert_eq!(a, 255);
        assert!(r > b, "near red quad should win, got r={r} b={b}");
    }

    #[test]
    fn unknown_material_model_is_rejected() {
        use crate::components::{CadMetadata, CadParts, CadSource};
        let model = CadModel::from_parts(
            CadSource::Obj {
                path: "empty.obj".into(),
            },
            CadParts {
                meshes: vec![],
                materials: vec![],
                nodes: vec![],
                metadata: CadMetadata::default(),
            },
        );
        let view = view_at(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO, 8);
        assert!(matches!(
            render_model(&model, &view, 8, 8, DVec3::Z, "unobtainium"),
            Err(VizError::InvalidArgument(_))
        ));
    }
}
