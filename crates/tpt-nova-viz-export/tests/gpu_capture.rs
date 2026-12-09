// SPDX-License-Identifier: MIT OR Apache-2.0
//! GPU frame export. Skips (with a notice) on a machine without a GPU adapter.
use tpt_nova_ecs::World;
use tpt_nova_viz_core::{DVec3, ViewParams};
use tpt_nova_viz_export::{
    capture_target_system, export_capture_system, export_gpu_frame, CaptureRequest, CaptureResult,
};
use tpt_nova_viz_render::{Scene, ScenePoint};

#[test]
fn gpu_frame_is_written_as_png() {
    let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("gpu export test") else {
        return;
    };
    let eye = DVec3::new(0.0, 0.0, 5.0);
    let view = ViewParams {
        eye,
        view_proj: tpt_nova_viz_core::compat::perspective_rh_gl(1.0, 1.0, 0.1, 100.0)
            * tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::ZERO, DVec3::Y),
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
        view_proj: tpt_nova_viz_core::compat::perspective_rh_gl(1.0, 1.0, 0.1, 100.0)
            * tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::ZERO, DVec3::Y),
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

#[test]
fn target_capture_writes_the_frame_already_drawn_into_it() {
    let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("target capture test") else {
        return;
    };
    let eye = DVec3::new(0.0, 0.0, 5.0);
    let view = ViewParams {
        eye,
        view_proj: tpt_nova_viz_core::compat::perspective_rh_gl(1.0, 1.0, 0.1, 100.0)
            * tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::ZERO, DVec3::Y),
        fov_y: 1.0,
        viewport_height_px: 32.0,
    };
    let scene = Scene {
        background: [10, 200, 30, 255],
        ..Default::default()
    };
    // The viewer draws into its target; the capture reads that target back.
    let target = renderer.create_render_target(32, 32).unwrap();
    renderer.render_into(&target, &scene, &[], &view);
    let drawn = renderer.read_target(&target).unwrap();

    let path = std::env::temp_dir().join(format!("tpt-nova-viz-target-{}.png", std::process::id()));
    let mut world = World::new();
    world.add_resource(CaptureRequest {
        path: path.clone(),
        width: 32,
        height: 32,
    });
    assert!(capture_target_system(&mut world, &renderer, &target));
    let result = world.remove_resource::<CaptureResult>().unwrap();
    assert_eq!(result.0.unwrap(), path);

    let written = image::open(&path).unwrap().to_rgba8();
    assert_eq!(
        written.as_raw(),
        &drawn.pixels,
        "the file is the drawn frame"
    );
    assert_eq!(&drawn.pixels[..4], &[10, 200, 30, 255]);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn target_capture_with_the_wrong_size_fails_and_writes_nothing() {
    let Some(renderer) = tpt_nova_viz_render::gpu_for_test("target capture size test") else {
        return;
    };
    let target = renderer.create_render_target(32, 32).unwrap();
    let path = std::env::temp_dir().join(format!("tpt-nova-viz-size-{}.png", std::process::id()));
    let mut world = World::new();
    world.add_resource(CaptureRequest {
        path: path.clone(),
        width: 16,
        height: 16,
    });
    assert!(capture_target_system(&mut world, &renderer, &target));
    let result = world.remove_resource::<CaptureResult>().unwrap();
    assert!(result.0.is_err());
    assert!(!path.exists());
}
