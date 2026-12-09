// SPDX-License-Identifier: MIT OR Apache-2.0
//! Compares the GPU raycaster with the CPU one on the same volume. Skips without a GPU adapter.
//! Removed with the GPU crate (TODO.md, M7).
use tpt_nova_viz_core::DVec3;

#[test]
fn cpu_and_gpu_raycasters_agree() {
    let Some(mut gpu) = tpt_nova_viz_render::gpu_for_test("raycast parity") else {
        return;
    };
    // A gradient with structure, so the sampling and window matter.
    let dims = [12usize, 10, 8];
    let data: Vec<f32> = (0..dims[0] * dims[1] * dims[2])
        .map(|i| {
            let (x, y, z) = (i % 12, (i / 12) % 10, i / 120);
            (x as f32 * 0.37 + y as f32 * 0.21 + z as f32 * 0.55).sin() * 0.5 + 0.5
        })
        .collect();
    let lut: Vec<[f32; 4]> = (0..32)
        .map(|i| {
            let t = i as f32 / 31.0;
            [t, 0.3 + 0.4 * (1.0 - t), 1.0 - t, 0.05 + 0.25 * t]
        })
        .collect();
    let spacing = DVec3::new(1.0, 1.0, 1.0);
    let view_eye = DVec3::new(6.0, 5.0, 40.0);
    let view_target = DVec3::new(6.0, 5.0, 4.0);
    let gpu_view = tpt_nova_viz_render::RayView {
        eye: view_eye,
        target: view_target,
        up: DVec3::Y,
        fov_y: 0.6,
    };
    let soft_view = tpt_nova_viz_soft::RayView {
        eye: view_eye,
        target: view_target,
        up: DVec3::Y,
        fov_y: 0.6,
    };
    let gpu_params = tpt_nova_viz_render::RaycastParams {
        dims,
        spacing,
        data: &data,
        window: 0.8,
        level: 0.5,
        step: 0.2,
        density: 1.5,
        clip: Some((DVec3::X, 3.0)),
        lut: &lut,
    };
    let soft_params = tpt_nova_viz_soft::RaycastParams {
        dims,
        spacing,
        data: &data,
        window: 0.8,
        level: 0.5,
        step: 0.2,
        density: 1.5,
        clip: Some((DVec3::X, 3.0)),
        lut: &lut,
    };
    let g = gpu.render_volume(&gpu_params, &gpu_view, 64, 48).unwrap();
    let c = tpt_nova_viz_soft::SoftRenderer::new()
        .render_volume(&soft_params, &soft_view, 64, 48)
        .unwrap();
    let mut worst = 0i32;
    let mut sum = 0i64;
    for (a, b) in g.pixels.iter().zip(&c.pixels) {
        let d = (i32::from(*a) - i32::from(*b)).abs();
        worst = worst.max(d);
        sum += i64::from(d);
    }
    let mean = sum as f64 / g.pixels.len() as f64;
    eprintln!("raycast parity: worst channel diff {worst}, mean {mean:.4}");
    assert!(worst <= 3, "worst channel difference {worst} (mean {mean})");
}
