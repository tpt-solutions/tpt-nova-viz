// SPDX-License-Identifier: MIT OR Apache-2.0
//! GPU frame export. Skips (with a notice) on a machine without a GPU adapter.
use tpt_nova_viz_core::{DMat4, DVec3, ViewParams};
use tpt_nova_viz_export::export_gpu_frame;
use tpt_nova_viz_render::{GpuRenderer, Scene, ScenePoint};

#[test]
fn gpu_frame_is_written_as_png() {
    let mut renderer = match GpuRenderer::new() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("skipping GPU export test: {e}");
            return;
        }
    };
    let eye = DVec3::new(0.0, 0.0, 5.0);
    let view = ViewParams {
        eye,
        view_proj: DMat4::perspective_rh_gl(1.0, 1.0, 0.1, 100.0)
            * DMat4::look_at_rh(eye, DVec3::ZERO, DVec3::Y),
        fov_y: 1.0,
        viewport_height_px: 32.0,
    };
    let scene = Scene {
        background: [0, 0, 0, 255],
        points: vec![ScenePoint {
            position: DVec3::ZERO,
            color: [255, 255, 255, 255],
            size: 1.0,
        }],
        ..Default::default()
    };
    let path = std::env::temp_dir().join(format!("tpt-nova-viz-gpu-{}.png", std::process::id()));
    let written = export_gpu_frame(&mut renderer, &scene, &view, 32, 32, &path).unwrap();
    assert_eq!(written, path);
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).ok();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG signature");
}
