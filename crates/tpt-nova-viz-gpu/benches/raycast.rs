// SPDX-License-Identifier: MIT OR Apache-2.0
//! The volume kernel against the CPU raycaster: 512³ at 1024 × 1024, the same case as
//! `tpt-nova-viz-volume`'s `raycast` bench. The volume is uploaded once, as the viewer would, and
//! each timed run includes the uniform and lookup-table upload and the read-back of the image.
//! Run with `cargo bench -p tpt-nova-viz-gpu`. Timings are wall-clock on the current machine.
use std::hint::black_box;
use std::time::Instant;
use tpt_nova_viz_core::DVec3;
use tpt_nova_viz_gpu::GpuContext;
use tpt_nova_viz_soft::{RayView, RaycastParams, SoftRenderer};

const N: usize = 512;
const SIZE: u32 = 1024;
const ITERS: usize = 3;

fn main() {
    let ctx = match GpuContext::new() {
        Ok(ctx) => ctx,
        Err(e) => return println!("gpu skipped: {e}"),
    };
    let centre = (N as f64 - 1.0) * 0.5;
    let sigma = N as f64 * 0.18;
    let mut data = Vec::with_capacity(N * N * N);
    for z in 0..N {
        for y in 0..N {
            for x in 0..N {
                let p = DVec3::new(x as f64, y as f64, z as f64) - DVec3::splat(centre);
                let blob = (-p.length_squared() / (2.0 * sigma * sigma)).exp();
                let shell = (-((p.length() - N as f64 * 0.3).powi(2)) / 200.0).exp();
                data.push((blob + 0.5 * shell) as f32);
            }
        }
    }
    let lut: Vec<[f32; 4]> = (0..256)
        .map(|i| {
            let t = i as f32 / 255.0;
            [0.1 + 0.9 * t, 0.2 + 0.6 * t, 0.9 - 0.6 * t, 0.6 * t]
        })
        .collect();
    let dims = [N; 3];
    let spacing = DVec3::ONE;
    let params = RaycastParams {
        dims,
        spacing,
        data: &data,
        window: 1.0,
        level: 0.5,
        step: 1.0,
        density: 1.0,
        clip: Some((DVec3::Z, centre)),
        lut: &lut,
    };
    let view = RayView {
        eye: DVec3::new(centre, centre, -2.0 * N as f64),
        target: DVec3::splat(centre),
        up: DVec3::Y,
        fov_y: 40f64.to_radians(),
    };

    let cpu = time(|| {
        SoftRenderer::new()
            .render_volume(&params, &view, SIZE, SIZE)
            .unwrap()
    });
    println!(
        "cpu   render_volume 512^3 at {SIZE}x{SIZE}: median {:.1} ms",
        cpu * 1e3
    );

    let vol = ctx.upload(dims, spacing, &data).unwrap();
    let gpu = time(|| ctx.render_volume(&vol, &params, &view, SIZE, SIZE).unwrap());
    println!(
        "gpu   render_volume 512^3 at {SIZE}x{SIZE} on {}: median {:.1} ms",
        ctx.device_name(),
        gpu * 1e3
    );
    println!("ratio CPU / GPU = {:.1}x", cpu / gpu);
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
