// SPDX-License-Identifier: MIT OR Apache-2.0
//! GPU frame export. Skips (with a notice) on a machine without a GPU adapter.
use tpt_nova_viz_core::{DMat4, DVec3, ViewParams};
use tpt_nova_viz_export::{export_capture_system, export_gpu_frame, CaptureRequest, CaptureResult};
use tpt_nova_viz_render::{Scene, ScenePoint};

#[test]
fn gpu_frame_is_written_as_png() {
    let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("gpu export test") else {
        return;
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

#[test]
fn capture_system_writes_the_requested_frame_once() {
    let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("capture system test") else {
        return;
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
        ..Default::default()
    };
    let mut world = tpt_nova_ecs::World::new();

    // No request: nothing happens.
    assert!(!export_capture_system(
        &mut world,
        &mut renderer,
        &scene,
        &view
    ));
    assert!(world.resource::<CaptureResult>().is_none());

    let path = std::env::temp_dir().join(format!(
        "tpt-nova-viz-capture-system-{}.png",
        std::process::id()
    ));
    world.add_resource(CaptureRequest {
        path: path.clone(),
        width: 32,
        height: 32,
    });
    assert!(export_capture_system(
        &mut world,
        &mut renderer,
        &scene,
        &view
    ));
    let written = world.resource::<CaptureResult>().unwrap();
    assert_eq!(written.0.as_ref().unwrap(), &path);
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).ok();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG signature");

    // The request was consumed, so a second run writes nothing.
    assert!(!export_capture_system(
        &mut world,
        &mut renderer,
        &scene,
        &view
    ));
}
