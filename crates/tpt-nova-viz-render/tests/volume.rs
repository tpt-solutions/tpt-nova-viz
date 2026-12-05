// SPDX-License-Identifier: MIT OR Apache-2.0
//! GPU volume rendering checks. Skip (with a notice) on a machine without a GPU adapter.
use tpt_nova_viz_core::DVec3;
use tpt_nova_viz_render::{GpuRenderer, RayView, RaycastParams};

fn renderer() -> Option<GpuRenderer> {
    match GpuRenderer::new() {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("skipping GPU volume test: {e}");
            None
        }
    }
}

/// An 8 x 8 x 8 cube of voxels with spacing 1 (world extent 0..8), all `value`.
fn uniform(value: f32) -> Vec<f32> {
    vec![value; 512]
}

/// Opaque red for every window-normalised value.
fn opaque_red_lut() -> Vec<[f32; 4]> {
    vec![[1.0, 0.0, 0.0, 1.0]; 16]
}

fn view() -> RayView {
    // Looks at the cube centre from 40 units away: the cube fills the middle of the frame, and the
    // corner pixels see past it.
    RayView {
        eye: DVec3::new(4.0, 4.0, 40.0),
        target: DVec3::new(4.0, 4.0, 4.0),
        up: DVec3::Y,
        fov_y: 0.6,
    }
}

fn params<'a>(data: &'a [f32], lut: &'a [[f32; 4]]) -> RaycastParams<'a> {
    RaycastParams {
        dims: [8, 8, 8],
        spacing: DVec3::ONE,
        data,
        window: 1.0,
        level: 0.5,
        step: 0.25,
        density: 1.0,
        clip: None,
        lut,
    }
}

#[test]
fn opaque_volume_fills_its_footprint_with_the_table_colour() {
    let Some(mut r) = renderer() else { return };
    let data = uniform(0.5);
    let lut = opaque_red_lut();
    let img = r
        .render_volume(&params(&data, &lut), &view(), 64, 64)
        .unwrap();
    let centre = img.get(32, 32);
    assert!(
        centre[0] >= 250 && centre[3] >= 250,
        "centre is opaque red: {centre:?}"
    );
    // Background outside the cube stays transparent.
    assert_eq!(img.get(0, 0), [0, 0, 0, 0]);
}

#[test]
fn clip_plane_removes_the_near_half() {
    let Some(mut r) = renderer() else { return };
    let data = uniform(0.5);
    let lut = opaque_red_lut();
    // Keep only x >= 4: from the eye at x = 4 the visible half is the right side of the image.
    let mut p = params(&data, &lut);
    p.clip = Some((DVec3::X, 4.0));
    let img = r.render_volume(&p, &view(), 64, 64).unwrap();
    let left = img.get(20, 32);
    let right = img.get(44, 32);
    assert!(
        left[3] < 10 || right[3] < 10,
        "one half is clipped: {left:?} {right:?}"
    );
    assert!(right[3] > 200 || left[3] > 200, "the kept half is visible");
}

#[test]
fn bad_inputs_are_rejected() {
    let Some(mut r) = renderer() else { return };
    let data = uniform(0.5);
    let lut = opaque_red_lut();
    assert!(r
        .render_volume(&params(&data[..10], &lut), &view(), 8, 8)
        .is_err());
    assert!(r
        .render_volume(&params(&data, &lut[..1]), &view(), 8, 8)
        .is_err());
    assert!(r
        .render_volume(&params(&data, &lut), &view(), 0, 8)
        .is_err());
}
