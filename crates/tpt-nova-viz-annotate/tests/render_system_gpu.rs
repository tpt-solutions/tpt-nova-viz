// SPDX-License-Identifier: MIT OR Apache-2.0
//! Draws annotation entities through the ECS render system. Needs the `render` feature and a GPU
//! adapter; prints a note and passes without one.
#![cfg(feature = "render")]

use tpt_nova_ecs::World;
use tpt_nova_viz_annotate::{
    annotation_layer_system, annotation_render_system, Annotation, AnnotationId, AnnotationKind,
    AnnotationLayer, AnnotationRenderDriver, AnnotationStyle, DistanceFieldGlyphDriver, LabelFont,
    TextAtlas,
};
use tpt_nova_viz_core::{DMat4, DVec3, RgbaImage, ViewParams};
use tpt_nova_viz_render::Scene;

const BLACK: [u8; 4] = [0, 0, 0, 255];

fn annotation(id: u64, visible: bool) -> Annotation {
    Annotation {
        id: AnnotationId(id),
        kind: AnnotationKind::Arrow {
            target: DVec3::new(2.0, 0.0, 0.0),
        },
        position: DVec3::new(-2.0, 0.0, 0.0),
        text: "Test".into(),
        style: AnnotationStyle::default(),
        visible,
        locked: false,
    }
}

fn front_view() -> ViewParams {
    let eye = DVec3::new(0.0, 0.0, 6.0);
    let view_proj = DMat4::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e3)
        * DMat4::look_at_rh(eye, DVec3::ZERO, DVec3::Y);
    ViewParams {
        eye,
        view_proj,
        fov_y: 60f64.to_radians(),
        viewport_height_px: 128.0,
    }
}

/// Counts the pixels in the default annotation colour (yellow).
fn yellow_pixels(img: &RgbaImage) -> usize {
    (0..img.height)
        .flat_map(|y| (0..img.width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let [r, g, b, _] = img.get(x, y);
            r > 200 && g > 150 && b < 100
        })
        .count()
}

fn render(world: &World, renderer: &mut tpt_nova_viz_render::GpuRenderer) -> RgbaImage {
    let scene = Scene {
        background: BLACK,
        ..Default::default()
    };
    let mut atlas = TextAtlas::new(256, 256);
    let font = LabelFont::bundled().unwrap();
    annotation_render_system(
        world,
        renderer,
        scene,
        &mut atlas,
        &font,
        &front_view(),
        128,
        128,
        DVec3::Y,
    )
    .unwrap()
}

#[test]
fn visible_annotation_is_drawn_and_hidden_layer_is_not() {
    let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("annotation render system test")
    else {
        return;
    };
    let mut world = World::new();
    let entity = world.spawn();
    world.add_component(entity, annotation(1, true));
    let layer = world.spawn();
    world.add_component(
        layer,
        AnnotationLayer {
            name: "shown".into(),
            annotations: vec![AnnotationId(1)],
            visible: true,
            locked: false,
        },
    );
    annotation_layer_system(&mut world);
    assert!(yellow_pixels(&render(&world, &mut renderer)) > 0);

    world
        .get_component_mut::<AnnotationLayer>(layer)
        .unwrap()
        .visible = false;
    annotation_layer_system(&mut world);
    assert_eq!(yellow_pixels(&render(&world, &mut renderer)), 0);
}

#[test]
fn distance_field_text_is_drawn_from_its_atlas() {
    let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("annotation SDF text test") else {
        return;
    };
    let mut world = World::new();
    let entity = world.spawn();
    let mut text = annotation(1, true);
    text.kind = AnnotationKind::Text { billboard: false };
    text.position = DVec3::ZERO;
    text.text = "Test".into();
    world.add_component(entity, text);

    let font = LabelFont::bundled().unwrap();
    let mut atlas = DistanceFieldGlyphDriver.new_atlas(256, 256);
    assert_eq!(
        atlas.mode(),
        tpt_nova_viz_annotate::GlyphMode::DistanceField
    );
    let scene = Scene {
        background: BLACK,
        ..Default::default()
    };
    let img = annotation_render_system(
        &world,
        &mut renderer,
        scene,
        &mut atlas,
        &font,
        &front_view(),
        128,
        128,
        DVec3::Y,
    )
    .unwrap();
    assert!(yellow_pixels(&img) > 0, "distance-field text drew nothing");
}
