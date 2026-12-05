// SPDX-License-Identifier: MIT OR Apache-2.0
//! Throughput of marching-tetrahedra isosurface extraction on a 256³ sphere field.
//!
//! Dependency-free harness (`harness = false`): run with `cargo bench -p tpt-nova-viz-volume`.
//! Timings are wall-clock on the current machine and are only comparable on the same setup.
use std::hint::black_box;
use std::time::Instant;
use tpt_nova_viz_core::DVec3;
use tpt_nova_viz_volume::{extract_isosurface, Volume};

fn main() {
    let n = 256usize;
    let centre = (n as f64 - 1.0) * 0.5;
    let radius = n as f64 * 0.35;
    let mut data = Vec::with_capacity(n * n * n);
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let p = DVec3::new(x as f64, y as f64, z as f64);
                data.push((radius - (p - DVec3::splat(centre)).length()) as f32);
            }
        }
    }
    let volume = Volume::new([n; 3], DVec3::ONE, data).unwrap();
    let voxels = (n * n * n) as f64;

    let iters = 3;
    let start = Instant::now();
    let mut triangles = 0;
    for _ in 0..iters {
        let mesh = black_box(extract_isosurface(&volume, 0.0));
        triangles = mesh.triangle_count();
    }
    let per = start.elapsed().as_secs_f64() / iters as f64;
    println!(
        "isosurface 256^3: {:.1} ms/iter, {:.1} M voxels/s, {} triangles",
        per * 1e3,
        voxels / per / 1e6,
        triangles
    );
}
