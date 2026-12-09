// SPDX-License-Identifier: MIT OR Apache-2.0
//! Point cloud to LOD selection: loads the PTS sample, builds an octree, and reports how many
//! points the octree draws from near and far views. Run with
//! `cargo run -p tpt-nova-viz --example pts_lod -- [path/to/scan.pts]`.
use std::path::PathBuf;
use tpt_nova_viz::core::{DVec3, ViewParams, VizResult};
use tpt_nova_viz::pointcloud::{load_file, LodSettings, Octree};

/// A perspective view from `eye` towards the origin, 60 degree vertical field of view, 720 px.
fn view_from(eye: DVec3) -> ViewParams {
    let fov_y = 60f64.to_radians();
    let proj = tpt_nova_viz_core::compat::perspective_rh(fov_y, 16.0 / 9.0, 0.01, 1000.0);
    let view = tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::ZERO, DVec3::Y);
    ViewParams {
        eye,
        view_proj: proj * view,
        fov_y,
        viewport_height_px: 720.0,
    }
}

fn main() -> VizResult<()> {
    let path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/scan.pts")
        });
    let points = load_file(&path)?;
    println!("loaded {} points from {}", points.len(), path.display());

    let total = points.len();
    let octree = Octree::build(points, 128, 16)?;
    println!("octree: {} nodes", octree.nodes().len());

    for (label, eye) in [
        ("far (20 m)", DVec3::new(0.0, 0.0, 20.0)),
        ("near (6 m)", DVec3::new(0.0, 0.0, 6.0)),
        ("inside (1 m)", DVec3::new(0.0, 0.0, 1.0)),
    ] {
        let view = view_from(eye);
        let selected = octree.select(&view, LodSettings::default());
        let drawn: usize = selected
            .iter()
            .map(|s| octree.representative_len(s.node))
            .sum();
        println!(
            "{label:>13}: {} nodes, about {drawn} of {total} points drawn",
            selected.len()
        );
    }
    Ok(())
}
