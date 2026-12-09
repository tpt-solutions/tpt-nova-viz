// SPDX-License-Identifier: MIT OR Apache-2.0
//! Draws measurement entities through the ECS render system on the CPU.
use tpt_nova_ecs::World;
use tpt_nova_viz_annotate::{LabelCache, LabelFont};
use tpt_nova_viz_core::{DMat4, DVec3, RgbaImage};
use tpt_nova_viz_measure::{
    measurement_render_system, Measurement, MeasurementKind, MeasurementUnit,
};

const YELLOW: [u8; 4] = [255, 230, 20, 255];

fn view_proj() -> DMat4 {
    tpt_nova_viz_core::compat::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e3)
        * tpt_nova_viz_core::compat::look_at_rh(DVec3::new(0.0, 0.0, 6.0), DVec3::ZERO, DVec3::Y)
}

fn distance(visible: bool) -> Measurement {
    let mut m = Measurement::new(
        MeasurementKind::Distance,
        MeasurementUnit::Meters,
        vec![DVec3::new(-1.0, 0.0, 0.0), DVec3::new(1.0, 0.0, 0.0)],
    );
    m.visible = visible;
    m
}

fn inked(img: &RgbaImage) -> usize {
    (0..img.height)
        .flat_map(|y| (0..img.width).map(move |x| (x, y)))
        .filter(|&(x, y)| img.get(x, y)[3] > 0)
        .count()
}

#[test]
fn visible_measurement_draws_its_line_and_label() {
    let font = LabelFont::bundled().unwrap();
    let mut cache = LabelCache::new(8);
    let mut world = World::new();
    let entity = world.spawn();
    world.add_component(entity, distance(true));

    let mut img = RgbaImage::new(256, 256);
    let labels = measurement_render_system(
        &world,
        &mut img,
        view_proj(),
        &font,
        &mut cache,
        14.0,
        2,
        YELLOW,
    )
    .unwrap();
    assert_eq!(labels, 1);
    assert!(inked(&img) > 0);
}

#[test]
fn hidden_measurement_draws_nothing() {
    let font = LabelFont::bundled().unwrap();
    let mut cache = LabelCache::new(8);
    let mut world = World::new();
    let entity = world.spawn();
    world.add_component(entity, distance(false));

    let mut img = RgbaImage::new(256, 256);
    let labels = measurement_render_system(
        &world,
        &mut img,
        view_proj(),
        &font,
        &mut cache,
        14.0,
        2,
        YELLOW,
    )
    .unwrap();
    assert_eq!(labels, 0);
    assert_eq!(inked(&img), 0);
}
