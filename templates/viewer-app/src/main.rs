//! {{project-name}}: loads a CAD model, measures its surface area and enclosed volume, and writes
//! a Markdown report. The model's numbers are taken as millimetres (`FILE_UNITS`). Change that
//! constant if your files use another unit. Replace the report with your own pipeline.
//!
//! Usage: `{{project-name}} <model.obj|stl|gltf|glb|stp|ifc> [report.md]`
use std::error::Error;
use std::path::{Path, PathBuf};
use tpt_nova_viz::cad::{load_cad, CadModel, CadUnits};
use tpt_nova_viz::core::{widen, DVec3};
use tpt_nova_viz::measure::triangle_mesh_volume;

/// The unit the numbers in the model files are in.
const FILE_UNITS: CadUnits = CadUnits::Millimeters;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let input = args
        .next()
        .map(PathBuf::from)
        .ok_or("usage: {{project-name}} <model> [report.md]")?;
    let output = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| input.with_extension("report.md"));

    let model = load_cad(&input)?;
    let report = report(&model, &input);
    std::fs::write(&output, report)?;
    println!("wrote {}", output.display());
    Ok(())
}

/// The model's triangles in metres, with each mesh's placement applied.
fn triangles_in_metres(model: &CadModel) -> Vec<[DVec3; 3]> {
    let scale = FILE_UNITS.meters_per_unit();
    let mut out = Vec::new();
    for mesh in &model.meshes {
        let placement = widen(mesh.transform);
        let world = |i: u32| {
            // Indices come from the file, so a bad one is skipped rather than trusted.
            mesh.vertices
                .get(i as usize)
                .map(|v| placement.transform_point3(v.as_dvec3()) * scale)
        };
        for tri in mesh.indices.chunks_exact(3) {
            if let (Some(a), Some(b), Some(c)) = (world(tri[0]), world(tri[1]), world(tri[2])) {
                out.push([a, b, c]);
            }
        }
    }
    out
}

/// Surface area of the triangles, in square metres.
fn surface_area(triangles: &[[DVec3; 3]]) -> f64 {
    triangles
        .iter()
        .map(|[a, b, c]| 0.5 * (*b - *a).cross(*c - *a).length())
        .sum()
}

fn report(model: &CadModel, input: &Path) -> String {
    let triangles = triangles_in_metres(model);
    let mm = CadUnits::Millimeters.meters_per_unit();
    // Area scales with the square of the length unit, volume with the cube.
    let area_mm2 = surface_area(&triangles) / (mm * mm);
    let volume_mm3 = triangle_mesh_volume(&triangles) / (mm * mm * mm);
    let (lo, hi) = (model.bounds.min.to_array(), model.bounds.max.to_array());
    format!(
        "# Model report: {name}\n\n\
         | Item | Value |\n\
         | --- | --- |\n\
         | Triangles | {triangles} |\n\
         | Bounds min (file units) | {lo:.3?} |\n\
         | Bounds max (file units) | {hi:.3?} |\n\
         | Surface area | {area_mm2:.1} mm² |\n\
         | Enclosed volume | {volume_mm3:.1} mm³ |\n\n\
         The volume is only meaningful for a closed mesh.\n",
        name = input.file_name().and_then(|n| n.to_str()).unwrap_or("model"),
        triangles = triangles.len(),
    )
}
