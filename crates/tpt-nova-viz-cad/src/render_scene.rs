// SPDX-License-Identifier: MIT OR Apache-2.0
//! Render scene for a CAD model. Compiled with the `render` feature.
use crate::CadModel;
use tpt_nova_ecs::World;
use tpt_nova_viz_core::{DVec3, RgbaImage, ViewParams, VizResult};
use tpt_nova_viz_soft::{Scene, SceneTriangle, Shading, SoftRenderer};

/// Colour for a mesh whose material index is out of range: light grey.
const FALLBACK_RGBA: [u8; 4] = [204, 204, 204, 255];

/// Builds a render scene with every triangle of `model`, in world space (each mesh's transform is
/// applied). A triangle takes its material's diffuse colour, metallic and roughness. `shading`
/// selects the model for the whole scene.
pub fn cad_scene(model: &CadModel, shading: Shading) -> Scene {
    let mut scene = Scene {
        shading,
        ..Default::default()
    };
    for mesh in &model.meshes {
        let material = model.materials.get(mesh.material_index);
        let colour = material.map_or(FALLBACK_RGBA, |m| m.diffuse.to_rgba8());
        let (metallic, roughness) = material.map_or((0.0, 0.5), |m| (m.metallic, m.roughness));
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
                    metallic,
                    roughness,
                });
            }
        }
    }
    scene
}

/// Builds one GPU scene from every [`CadModel`] component in `world`, shaded by `shading`.
pub fn cad_world_scene(world: &World, shading: Shading) -> Scene {
    let mut scene = Scene {
        shading,
        ..Default::default()
    };
    for (_, model) in world.query_1::<CadModel>() {
        scene.triangles.extend(cad_scene(model, shading).triangles);
    }
    scene
}

/// ECS system that draws every [`CadModel`] in `world` on the CPU and returns the frame.
///
/// The frame is `width` x `height`, seen through `view`, and cleared to `background`. Models
/// are drawn with their own materials, so a model with no mesh adds nothing.
pub fn cad_render_system(
    world: &World,
    renderer: &SoftRenderer,
    view: &ViewParams,
    width: u32,
    height: u32,
    shading: Shading,
    background: [u8; 4],
) -> VizResult<RgbaImage> {
    let mut scene = cad_world_scene(world, shading);
    scene.background = background;
    renderer.render(&scene, view, width, height)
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
        let scene = cad_scene(&model(vec![0, 1, 2], 0), Shading::Pbr);
        assert_eq!(scene.shading, Shading::Pbr);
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
