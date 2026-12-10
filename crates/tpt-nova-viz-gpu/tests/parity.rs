// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Vulkan volume kernel must match the CPU raycaster in `tpt-nova-viz-soft` to within one
//! 8-bit step per channel. Without a Vulkan device the tests print a notice and pass, so check
//! the printed output to see whether they ran.
use tpt_nova_viz_core::DVec3;
use tpt_nova_viz_gpu::GpuContext;
use tpt_nova_viz_soft::{RayView, RaycastParams, SoftRenderer};

const N: usize = 48;

/// A shell and a core, so there is structure at several window levels.
fn phantom() -> Vec<f32> {
    let c = (N as f64 - 1.0) * 0.5;
    let mut data = Vec::with_capacity(N * N * N);
    for z in 0..N {
        for y in 0..N {
            for x in 0..N {
                let p = DVec3::new(x as f64, y as f64, z as f64) - DVec3::splat(c);
                let r = p.length() / N as f64;
                let shell: f32 = if (0.28..=0.36).contains(&r) { 0.5 } else { 0.0 };
                let core: f32 = if r < 0.18 { 0.9 } else { 0.0 };
                data.push(shell.max(core) + 0.05 * (x as f32 / N as f32));
            }
        }
    }
    data
}

/// A grey ramp whose opacity rises with the value.
fn lut() -> Vec<[f32; 4]> {
    (0..256)
        .map(|i| {
            let t = i as f32 / 255.0;
            [t, t, t, 0.02 + 0.5 * t * t]
        })
        .collect()
}

fn max_channel_diff(a: &[u8], b: &[u8]) -> u8 {
    a.iter()
        .zip(b)
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0)
}

fn check(clip: Option<(DVec3, f64)>, window: f32, level: f32) {
    let ctx = match GpuContext::new() {
        Ok(ctx) => ctx,
        Err(e) => {
            println!("SKIPPED gpu parity: {e}");
            return;
        }
    };
    println!("gpu parity on {}", ctx.device_name());
    let data = phantom();
    let lut = lut();
    let dims = [N; 3];
    let spacing = DVec3::ONE;
    let params = RaycastParams {
        dims,
        spacing,
        data: &data,
        window,
        level,
        step: 1.0,
        density: 1.0,
        clip,
        lut: &lut,
    };
    let c = (N as f64 - 1.0) * 0.5;
    let view = RayView {
        eye: DVec3::new(c, c, -2.5 * N as f64),
        target: DVec3::splat(c),
        up: DVec3::Y,
        fov_y: 40f64.to_radians(),
    };
    let (w, h) = (96, 80);

    let cpu = SoftRenderer::new()
        .render_volume(&params, &view, w, h)
        .unwrap();
    let vol = ctx.upload(dims, spacing, &data).unwrap();
    let gpu = ctx.render_volume(&vol, &params, &view, w, h).unwrap();

    let worst = max_channel_diff(&cpu.pixels, &gpu.pixels);
    let differing = cpu
        .pixels
        .iter()
        .zip(&gpu.pixels)
        .filter(|(a, b)| a != b)
        .count();
    println!(
        "worst channel difference {worst}/255, {differing} of {} channel values differ",
        cpu.pixels.len()
    );
    assert!(worst <= 1, "GPU and CPU differ by {worst}/255");
}

#[test]
fn volume_kernel_matches_the_cpu_raycaster() {
    check(None, 1.0, 0.5);
}

#[test]
fn volume_kernel_matches_with_a_clip_plane_and_another_window() {
    check(Some((DVec3::Z, N as f64 * 0.5)), 0.4, 0.6);
}
