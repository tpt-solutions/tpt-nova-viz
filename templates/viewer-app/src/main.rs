//! {{project-name}}: loads a CAD part given in millimetres, measures the span between two
//! vertices, and prints the result. Replace the body with your own pipeline.
use std::path::PathBuf;
use tpt_nova_viz::cad::{load_cad, CadUnits};
use tpt_nova_viz::core::VizResult;
use tpt_nova_viz::measure::{Measurement, MeasurementKind, MeasurementUnit};

fn main() -> VizResult<()> {
    let path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("part.obj"));
    let model = load_cad(&path)?;
    let to_m = CadUnits::Millimeters.meters_per_unit();
    let v = &model.meshes[0].vertices;
    let span = Measurement::new(
        MeasurementKind::Distance,
        MeasurementUnit::Millimeters,
        vec![v[0].as_dvec3() * to_m, v[1].as_dvec3() * to_m],
    );
    println!("{}: first span {}", path.display(), span.formatted(2));
    Ok(())
}
