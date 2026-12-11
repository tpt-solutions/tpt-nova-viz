//! Loads the committed LAS sample from `samples/real/`.

use std::path::{Path, PathBuf};
use tpt_nova_viz_pointcloud::load_file;

fn sample(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples")
        .join(rel)
}

#[test]
fn coloured_las_sample_loads_points_with_colour() {
    let points = load_file(&sample("real/1.2-with-color.las")).unwrap();
    assert_eq!(points.len(), 1065);
    // Point format 3 stores 16-bit colour. This file's values are small (below 256), so the
    // loader's shift to 8 bits gives near-black. What matters here is that colour is read from
    // the file, not replaced by the white default used for formats without colour.
    assert!(
        !points.iter().any(|p| p.rgb == [255, 255, 255]),
        "colour fell back to white"
    );
}
