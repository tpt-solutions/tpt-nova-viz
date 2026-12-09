// SPDX-License-Identifier: MIT OR Apache-2.0
//! Draws CAD model entities through the ECS render system. Needs the `render` feature and a GPU
//! adapter; prints a note and passes without one.
#![cfg(feature = "render")]

use std::path::PathBuf;
use tpt_nova_ecs::World;
use tpt_nova_viz_cad::{
    cad_render_system, cad_world_scene, CadMaterial, CadMesh, CadModel, CadParts, CadSource,
};
use tpt_nova_viz_core::{Color, DMat4, DVec3, Mat4, Vec3, ViewParams};
use tpt_nova_viz_render::Shading;

const BLACK: [u8; 4] = [0, 0, 0, 255];

fn red_triangle() -> CadModel {
    let mut material = CadMaterial::default_material();
    material.diffuse = Color::rgb(1.0, 0.0, 0.0);
    let mesh = CadMesh {
        vertices: vec![
            Vec3::new(-2.0, -2.0, 0.0),
            Vec3::new(2.0, -2.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        ],
        normals: Vec::new(),
        indices: vec![0, 1, 2],
        material_index: 0,
        transform: Mat4::IDENTITY,
    };
    CadModel::from_parts(
        CadSource::Obj {
            path: PathBuf::from("triangle.obj"),
        },
        CadParts {
            meshes: vec![mesh],
            materials: vec![material],
            ..Default::default()
        },
    )
}

fn front_view() -> ViewParams {
    let eye = DVec3::new(0.0, 0.0, 6.0);
    let view_proj = tpt_nova_viz_core::compat::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e3)
        * tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::ZERO, DVec3::Y);
    ViewParams {
        eye,
        view_proj,
        fov_y: 60f64.to_radians(),
        viewport_height_px: 128.0,
    }
}

#[test]
fn world_scene_holds_the_triangles_of_every_model() {
    let mut world = World::new();
    let a = world.spawn();
    world.add_component(a, red_triangle());
    let b = world.spawn();
    world.add_component(b, red_triangle());
    let scene = cad_world_scene(&world, Shading::Lambert);
    assert_eq!(scene.triangles.len(), 2);
}

#[test]
fn render_system_draws_the_model_in_front_of_the_background() {
    let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("CAD render system test") else {
        return;
    };
    let mut world = World::new();
    let entity = world.spawn();
    world.add_component(entity, red_triangle());

    let frame = cad_render_system(
        &world,
        &mut renderer,
        &front_view(),
        128,
        128,
        Shading::Lambert,
        BLACK,
    )
    .unwrap();

    let [r, g, b, _] = frame.get(64, 64);
    assert!(r > 80 && r > g && r > b, "centre pixel is {:?}", [r, g, b]);
    assert_eq!(frame.get(0, 0), BLACK);
}
