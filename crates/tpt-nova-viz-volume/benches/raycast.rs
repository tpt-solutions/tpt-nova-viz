// SPDX-License-Identifier: MIT OR Apache-2.0
//! Direct volume rendering of a 512³ volume at 1024 × 1024, on the CPU (`render_dvr`, which runs
//! `tpt-nova-viz-soft`) and on the GPU (`render_dvr_uploaded`, the viewer's path, when an adapter
//! is available).
//!
//! Dependency-free harness (`harness = false`). Run with
//! `cargo bench -p tpt-nova-viz-volume --bench raycast`. Timings are wall-clock on the current
//! machine and are only comparable on the same setup. The step is 1 voxel, so each ray takes at
//! most about 512 samples.
use std::hint::black_box;
use std::time::Instant;
use tpt_nova_viz_core::DVec3;
use tpt_nova_viz_render::GpuRenderer;
use tpt_nova_viz_volume::{
    render_dvr, render_dvr_uploaded, upload_volume, ClipPlane, Curve, RayCamera, RenderOptions,
    TransferControlPoint, TransferFunction, Volume,
};

const N: usize = 512;
const SIZE: u32 = 1024;
const ITERS: usize = 3;

fn main() {
    let centre = (N as f64 - 1.0) * 0.5;
    let sigma = N as f64 * 0.18;
    let mut data = Vec::with_capacity(N * N * N);
    for z in 0..N {
        for y in 0..N {
            for x in 0..N {
                let p = DVec3::new(x as f64, y as f64, z as f64) - DVec3::splat(centre);
                // A soft blob plus a shell, so the transfer function has a range to map.
                let blob = (-p.length_squared() / (2.0 * sigma * sigma)).exp();
                let shell = (-((p.length() - N as f64 * 0.3).powi(2)) / 200.0).exp();
                data.push((blob + 0.5 * shell) as f32);
            }
        }
    }
    let volume = Volume::new([N; 3], DVec3::ONE, data).unwrap();

    let tf = TransferFunction {
        control_points: vec![
            TransferControlPoint {
                value: 0.0,
                color: tpt_nova_viz_core::Color::rgb(0.1, 0.2, 0.9),
            },
            TransferControlPoint {
                value: 1.0,
                color: tpt_nova_viz_core::Color::rgb(1.0, 0.8, 0.3),
            },
        ],
        opacity_curve: Curve::linear(0.0, 1.0, 0.0, 0.6),
    };
    let eye = DVec3::new(centre, centre, -2.0 * N as f64);
    let camera = RayCamera {
        eye,
        target: DVec3::splat(centre),
        up: DVec3::Y,
        fov_y: 40f64.to_radians(),
    };
    let opts = RenderOptions {
        step: 1.0,
        window: 1.0,
        level: 0.5,
        clip: Some(ClipPlane {
            normal: DVec3::Z,
            offset: centre,
        }),
        density: 1.0,
    };

    let pixels = (SIZE as f64) * (SIZE as f64);
    let cpu = time(|| render_dvr(&volume, &tf, &camera, SIZE, SIZE, &opts).unwrap());
    println!(
        "cpu   render_dvr 512^3 at {SIZE}x{SIZE}: median {:.1} ms ({:.2} M pixels/s)",
        cpu * 1e3,
        pixels / cpu / 1e6
    );

    match GpuRenderer::new() {
        Ok(mut gpu) => {
            println!("gpu   adapter {}", gpu.adapter_name());
            let uploaded = upload_volume(&mut gpu, &volume).unwrap();
            let gpu_t = time(|| {
                render_dvr_uploaded(&mut gpu, &uploaded, &tf, &camera, SIZE, SIZE, &opts).unwrap()
            });
            println!(
                "gpu   render_dvr_uploaded 512^3 at {SIZE}x{SIZE}: median {:.1} ms ({:.2} M pixels/s)",
                gpu_t * 1e3,
                pixels / gpu_t / 1e6
            );
            println!("gap   CPU is {:.1}x the GPU time", cpu / gpu_t);
        }
        Err(e) => println!("gpu   skipped: no GPU adapter ({e})"),
    }
}

/// Median wall-clock seconds over `ITERS` runs, after one warm-up run.
fn time<T>(mut f: impl FnMut() -> T) -> f64 {
    black_box(f());
    let mut times: Vec<f64> = (0..ITERS)
        .map(|_| {
            let t = Instant::now();
            black_box(f());
            t.elapsed().as_secs_f64()
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[ITERS / 2]
}
