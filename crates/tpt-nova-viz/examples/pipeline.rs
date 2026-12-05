// SPDX-License-Identifier: MIT OR Apache-2.0
//! Headless pipeline: CAD distance, a measurement, an annotation exported as JSON,
//! and a volume slice written as PNG. Run with `cargo run -p tpt-nova-viz --example pipeline`.
use tpt_nova_ecs::World;
use tpt_nova_viz::annotate::{
    add_layer, create_annotation, export_json, AnnotationKind, AnnotationStyle, LineStyle,
};
use tpt_nova_viz::cad::{parse_obj, CadModel, CadSource, CadUnits};
use tpt_nova_viz::core::{Color, DVec3, VizResult};
use tpt_nova_viz::export::write_image;
use tpt_nova_viz::measure::{Measurement, MeasurementKind, MeasurementUnit};
use tpt_nova_viz::volume::{render_slice, Axis, Volume};

fn main() -> VizResult<()> {
    // 1. A CAD part authored in millimetres.
    let obj = "v 0 0 0\nv 250.0 0 0\nv 0 40.0 0\nf 1 2 3\n";
    let parts = parse_obj(obj, None)?;
    let model = CadModel::from_parts(
        CadSource::Obj {
            path: "bracket.obj".into(),
        },
        parts,
    );
    let to_m = |p: DVec3| p * CadUnits::Millimeters.meters_per_unit();
    let v = &model.meshes[0].vertices;
    let m = Measurement::new(
        MeasurementKind::Distance,
        MeasurementUnit::Millimeters,
        vec![to_m(v[0].as_dvec3()), to_m(v[1].as_dvec3())],
    );
    println!("span = {}", m.formatted(2));

    // 2. An annotation on that span, exported to JSON.
    let mut world = World::new();
    let layer = add_layer(&mut world, "review");
    create_annotation(
        &mut world,
        layer,
        AnnotationKind::Callout {
            target: to_m(v[1].as_dvec3()),
            line_style: LineStyle::Dashed,
        },
        to_m(v[0].as_dvec3()),
        &format!("span {}", m.formatted(1)),
        AnnotationStyle {
            color: Color::rgb(1.0, 0.2, 0.2),
            ..Default::default()
        },
    )
    .expect("layer is unlocked");
    println!("{}", export_json(&world).expect("serialisable"));

    // 3. A synthetic volume slice exported as PNG.
    let dims = [64usize, 64, 8];
    let data: Vec<f32> = (0..dims.iter().product::<usize>())
        .map(|i| (i % 64) as f32 / 63.0)
        .collect();
    let vol = Volume::new(dims, DVec3::ONE, data)?;
    let slice = render_slice(&vol, Axis::Axial, 4, 1.0, 0.5);
    let out = std::env::temp_dir().join("tpt-nova-viz-example-slice.png");
    write_image(&slice, &out)?;
    println!("wrote {}", out.display());
    Ok(())
}
