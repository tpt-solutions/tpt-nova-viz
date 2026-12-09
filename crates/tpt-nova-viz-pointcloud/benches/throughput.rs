// SPDX-License-Identifier: MIT OR Apache-2.0
//! Throughput of octree and k-d tree construction and LOD selection.
//!
//! Dependency-free harness (`harness = false`): run with
//! `cargo bench -p tpt-nova-viz-pointcloud`. Timings are wall-clock on the current machine and
//! are only comparable with runs on the same hardware, build profile and load.
use std::hint::black_box;
use std::time::Instant;
use tpt_nova_viz_core::{DVec3, ViewParams};
use tpt_nova_viz_pointcloud::{KdTree, LodSettings, Octree, Point};

fn scatter(n: usize) -> Vec<Point> {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    (0..n)
        .map(|_| Point::at(DVec3::new(next() * 1000.0, next() * 1000.0, next() * 100.0)))
        .collect()
}

/// Times `f` over `iters` runs. With `points` set, also reports build throughput.
fn report(label: &str, points: Option<usize>, iters: u32, mut f: impl FnMut()) {
    let start = Instant::now();
    for _ in 0..iters {
        f();
    }
    let per = start.elapsed().as_secs_f64() / iters as f64;
    match points {
        Some(n) => println!(
            "{label:<30} {:>10.3} ms/iter  {:>8.2} M points/s",
            per * 1e3,
            n as f64 / per / 1e6
        ),
        None => println!("{label:<30} {:>10.3} ms/iter", per * 1e3),
    }
}

fn main() {
    let n = 1_000_000;
    let iters = 3;
    let points = scatter(n);

    report("octree build (1M, cap 4096)", Some(n), iters, || {
        black_box(Octree::build(points.clone(), 4096, 16).unwrap());
    });
    report("kd-tree build (1M, cap 4096)", Some(n), iters, || {
        black_box(KdTree::build(points.clone(), 4096).unwrap());
    });

    let octree = Octree::build(points.clone(), 4096, 16).unwrap();
    let kd = KdTree::build(points, 4096).unwrap();
    let eye = DVec3::new(500.0, -800.0, 400.0);
    let fov = 60f64.to_radians();
    let view = ViewParams {
        eye,
        view_proj: tpt_nova_viz_core::compat::perspective_rh(fov, 16.0 / 9.0, 0.1, 1e5)
            * tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::new(500.0, 500.0, 50.0), DVec3::Z),
        fov_y: fov,
        viewport_height_px: 1080.0,
    };
    let settings = LodSettings::default();
    report("octree LOD select", None, 20, || {
        black_box(octree.select(&view, settings));
    });
    report("kd-tree LOD select", None, 20, || {
        black_box(kd.select(&view, settings));
    });
}
