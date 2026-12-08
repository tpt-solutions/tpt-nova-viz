// SPDX-License-Identifier: MIT OR Apache-2.0
//! CAD measurement: loads the OBJ sample, then reports the length of the base, the bracket's
//! surface area and its volume. Run with `cargo run -p tpt-nova-viz --example measure_part`.
use std::path::Path;
use tpt_nova_viz::cad::{load_cad, CadUnits};
use tpt_nova_viz::core::{DVec3, VizResult};
use tpt_nova_viz::measure::{
    polygon_area, triangle_mesh_volume, Measurement, MeasurementKind, MeasurementUnit,
};

fn main() -> VizResult<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/bracket.obj");
    let model = load_cad(&path)?;
    // OBJ has no unit field. The sample is in millimetres, so the caller says so.
    let to_m = CadUnits::Millimeters.meters_per_unit();
    let size = model.bounds.size();
    println!(
        "{}: {} meshes, {} triangles, bounds {:.1} x {:.1} x {:.1} mm",
        path.display(),
        model.meshes.len(),
        model.triangle_count(),
        size.x,
        size.y,
        size.z,
    );

    // The base plate's corners: the vertices nearest the origin and nearest (120, 0, 0) mm.
    let base = &model.meshes[0].vertices;
    let nearest = |target: DVec3| {
        base.iter()
            .map(|v| v.as_dvec3())
            .min_by(|a, b| (*a - target).length().total_cmp(&(*b - target).length()))
            .expect("the base plate has vertices")
    };
    let a = nearest(DVec3::ZERO) * to_m;
    let b = nearest(DVec3::new(120.0, 0.0, 0.0)) * to_m;
    let length = Measurement::new(
        MeasurementKind::Distance,
        MeasurementUnit::Millimeters,
        vec![a, b],
    );
    println!("base edge: {} (expected 120.00 mm)", length.formatted(2));

    // Every triangle of both boxes, in metres.
    let triangles: Vec<[DVec3; 3]> = model
        .meshes
        .iter()
        .flat_map(|mesh| {
            mesh.indices.as_chunks::<3>().0.iter().map(move |t| {
                [
                    mesh.vertices[t[0] as usize].as_dvec3() * to_m,
                    mesh.vertices[t[1] as usize].as_dvec3() * to_m,
                    mesh.vertices[t[2] as usize].as_dvec3() * to_m,
                ]
            })
        })
        .collect();
    // Summed triangle area. The boxes touch, so each contact face (8 x 40 mm) is counted once
    // per box: 2 * (120*40 + 120*8 + 40*8) + 2 * (8*40 + 8*60 + 40*60) = 18560 mm^2.
    let area_mm2 = triangles
        .iter()
        .map(|t| 0.5 * (t[1] - t[0]).cross(t[2] - t[0]).length())
        .sum::<f64>()
        / (to_m * to_m);
    println!("triangle area: {area_mm2:.1} mm^2 (expected 18560.0)");

    // The boxes share a face but no volume, so their volumes add: 120*40*8 + 8*40*60 = 57600.
    let volume_mm3 = triangle_mesh_volume(&triangles) / (to_m * to_m * to_m);
    println!("volume: {volume_mm3:.1} mm^3 (expected 57600.0)");

    // The face's outline gives an area check in the measure crate's polygon routine.
    let face = [
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(120.0, 0.0, 0.0),
        DVec3::new(120.0, 40.0, 0.0),
        DVec3::new(0.0, 40.0, 0.0),
    ];
    let face_m: Vec<DVec3> = face.iter().map(|p| *p * to_m).collect();
    let face_area = polygon_area(&face_m).expect("a quad is a polygon");
    println!(
        "base face: {:.1} mm^2 (expected 4800.0)",
        face_area / (to_m * to_m)
    );
    Ok(())
}
