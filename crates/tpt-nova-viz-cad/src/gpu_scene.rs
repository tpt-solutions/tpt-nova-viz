// SPDX-License-Identifier: MIT OR Apache-2.0
//! GPU scene for a CAD model. Compiled with the `render` feature.
use crate::CadModel;
use tpt_nova_viz_core::DVec3;
use tpt_nova_viz_render::{Scene, SceneTriangle, Shading};

/// Colour for a mesh whose material index is out of range: light grey.
const FALLBACK_RGBA: [u8; 4] = [204, 204, 204, 255];

/// Builds a GPU scene with every triangle of `model`, in world space (each mesh's transform is
/// applied). A triangle takes its material's diffuse colour. `shading` applies to the whole
/// scene. Per-material metallic and roughness are not read yet, so the caller picks them.
pub fn cad_scene(model: &CadModel, shading: Shading) -> Scene {
    let mut scene = Scene {
        shading,
        ..Default::default()
    };
    for mesh in &model.meshes {
        let colour = model
            .materials
            .get(mesh.material_index)
            .map_or(FALLBACK_RGBA, |m| m.diffuse.to_rgba8());
        let world: Vec<DVec3> = mesh
            .vertices
            .iter()
            .map(|v| mesh.transform.transform_point3(*v).as_dvec3())
            .collect();
        for tri in mesh.indices.as_chunks::<3>().0 {
            let corners = tri.map(|i| world.get(i as usize).copied());
            if let [Some(a), Some(b), Some(c)] = corners {
                scene.triangles.push(SceneTriangle {
                    corners: [a, b, c],
                    color: colour,
                });
            }
        }
    }
    scene
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CadMaterial, CadMesh, CadParts, CadSource};
    use std::path::PathBuf;
    use tpt_nova_viz_core::{Color, Mat4, Vec3};

    fn model(indices: Vec<u32>, material_index: usize) -> CadModel {
        let mut materials = vec![CadMaterial::default_material()];
        materials[0].diffuse = Color::rgb(1.0, 0.0, 0.0);
        let parts = CadParts {
            meshes: vec![CadMesh {
                vertices: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
                normals: Vec::new(),
                indices,
                material_index,
                transform: Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0)),
            }],
            materials,
            ..Default::default()
        };
        CadModel::from_parts(
            CadSource::Obj {
                path: PathBuf::from("test.obj"),
            },
            parts,
        )
    }

    #[test]
    fn triangles_are_transformed_and_coloured_by_material() {
        let scene = cad_scene(&model(vec![0, 1, 2], 0), Shading::Lambert);
        assert_eq!(scene.triangles.len(), 1);
        let t = scene.triangles[0];
        assert_eq!(t.corners[0], DVec3::new(5.0, 0.0, 0.0));
        assert_eq!(t.corners[1], DVec3::new(6.0, 0.0, 0.0));
        assert_eq!(t.color, [255, 0, 0, 255]);
    }

    #[test]
    fn the_caller_chooses_the_shading() {
        let pbr = Shading::Pbr {
            metallic: 1.0,
            roughness: 0.2,
        };
        assert_eq!(cad_scene(&model(vec![0, 1, 2], 0), pbr).shading, pbr);
    }

    #[test]
    fn bad_indices_and_materials_are_skipped_or_fallback() {
        // An index past the vertex list drops the triangle.
        assert!(cad_scene(&model(vec![0, 1, 9], 0), Shading::Lambert)
            .triangles
            .is_empty());
        // A material index past the list uses the fallback grey.
        let scene = cad_scene(&model(vec![0, 1, 2], 7), Shading::Lambert);
        assert_eq!(scene.triangles[0].color, FALLBACK_RGBA);
    }
}
