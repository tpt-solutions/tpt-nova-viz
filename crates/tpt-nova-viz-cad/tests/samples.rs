//! Loads the committed STEP sample from `samples/`.

use std::path::{Path, PathBuf};
use tpt_nova_viz_cad::{load_cad, CadUnits};

fn sample(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples")
        .join(rel)
}

#[test]
fn tessellated_step_sample_loads_two_named_parts_in_millimetres() {
    let model = load_cad(&sample("tessellated-parts.step")).unwrap();
    let names: Vec<&str> = model.nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(names.contains(&"base plate"), "{names:?}");
    assert!(names.contains(&"tab"), "{names:?}");
    assert_eq!(model.meshes.len(), 2);
    assert_eq!(model.metadata.units, CadUnits::Millimeters);
    // The tab reaches x = 260 and the plate reaches y = 100 in file units. The ratio does not
    // depend on whether the bounds are stored in millimetres or metres.
    let max = model.bounds.max;
    let ratio = max.x as f64 / max.y as f64;
    assert!((ratio - 2.6).abs() < 1e-4, "{ratio}");
}
