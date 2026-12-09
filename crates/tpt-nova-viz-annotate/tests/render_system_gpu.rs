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
    let view_proj = tpt_nova_viz_core::compat::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e3)
        * tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::ZERO, DVec3::Y);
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

#[test]
fn vector_text_is_drawn_where_the_atlas_text_is_drawn() {
    let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("annotation vector text test")
    else {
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
    let scene = || Scene {
        background: BLACK,
        ..Default::default()
    };

    let mut atlas = TextAtlas::new(256, 256);
    let from_atlas = annotation_render_system(
        &world,
        &mut renderer,
        scene(),
        &mut atlas,
        &font,
        &front_view(),
        128,
        128,
        DVec3::Y,
    )
    .unwrap();
    let from_vector = tpt_nova_viz_annotate::annotation_render_vector_system(
        &world,
        &mut renderer,
        scene(),
        &font,
        &front_view(),
        128,
        128,
        DVec3::Y,
    )
    .unwrap();

    // Coverage area: each pixel's red channel over the 255 of the yellow ink, so antialiased
    // edges count for their share.
    let area = |img: &RgbaImage| {
        (0..img.height)
            .flat_map(|y| (0..img.width).map(move |x| (x, y)))
            .map(|(x, y)| f64::from(img.get(x, y)[0]) / 255.0)
            .sum::<f64>()
    };
    let (a, v) = (area(&from_atlas), area(&from_vector));
    assert!(v > 0.0, "vector text drew nothing");
    // Both paths cover the same ink, so the areas agree up to edge sampling.
    assert!(
        (v - a).abs() / a <= 0.25,
        "atlas {a:.1} vs vector {v:.1} pixels of ink"
    );
}

#[test]
fn the_driver_chooses_vector_or_atlas_text() {
    use tpt_nova_viz_annotate::{
        annotation_render_with_driver, CoverageGlyphDriver, VectorGlyphDriver,
    };
    let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("annotation driver text test")
    else {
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
    let scene = || Scene {
        background: BLACK,
        ..Default::default()
    };
    let draw = |renderer: &mut tpt_nova_viz_render::GpuRenderer,
                driver: &dyn AnnotationRenderDriver| {
        let mut atlas = driver.new_atlas(256, 256);
        annotation_render_with_driver(
            &world,
            renderer,
            scene(),
            driver,
            &mut atlas,
            &font,
            &front_view(),
            128,
            128,
            DVec3::Y,
        )
        .unwrap()
    };
    let vector = draw(&mut renderer, &VectorGlyphDriver);
    let atlas = draw(&mut renderer, &CoverageGlyphDriver);
    let direct = tpt_nova_viz_annotate::annotation_render_vector_system(
        &world,
        &mut renderer,
        scene(),
        &font,
        &front_view(),
        128,
        128,
        DVec3::Y,
    )
    .unwrap();
    // The vector driver draws exactly what the vector system draws.
    assert_eq!(vector.pixels, direct.pixels);
    assert!(
        vector.pixels != atlas.pixels,
        "both drivers drew the same image"
    );
}
