// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the viewer shows: a demo point grid, its camera, and the state the controls change.
use std::ops::RangeInclusive;
use tpt_nova_viz_core::{DMat4, DVec3, ViewParams};
use tpt_nova_viz_render::{Scene, ScenePoint};

/// Point sizes the slider allows, in pixels.
pub const POINT_SIZE_RANGE: RangeInclusive<f32> = 1.0..=12.0;

/// Points along each side of the demo grid.
pub const GRID_SIDE: usize = 24;

const GRID_SPACING: f64 = 0.2;
const BACKGROUND: [u8; 4] = [18, 18, 24, 255];

/// Values the controls write. Nothing else in the viewer holds state.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewerState {
    /// Size of each demo point in pixels.
    pub point_size: f32,
}

impl Default for ViewerState {
    fn default() -> Self {
        Self { point_size: 4.0 }
    }
}

impl ViewerState {
    /// Sets the point size, clamped to [`POINT_SIZE_RANGE`].
    pub fn set_point_size(&mut self, size: f32) {
        self.point_size = size.clamp(*POINT_SIZE_RANGE.start(), *POINT_SIZE_RANGE.end());
    }
}

/// A flat `GRID_SIDE` by `GRID_SIDE` grid of coloured points centred on the origin, every point
/// drawn at `point_size` pixels.
pub fn demo_scene(point_size: f32) -> Scene {
    let half = (GRID_SIDE - 1) as f64 / 2.0;
    let steps = (GRID_SIDE - 1) as f32;
    let mut points = Vec::with_capacity(GRID_SIDE * GRID_SIDE);
    for i in 0..GRID_SIDE {
        for j in 0..GRID_SIDE {
            let position = DVec3::new(
                (i as f64 - half) * GRID_SPACING,
                (j as f64 - half) * GRID_SPACING,
                0.0,
            );
            let color = [
                (i as f32 / steps * 255.0) as u8,
                (j as f32 / steps * 255.0) as u8,
                180,
                255,
            ];
            points.push(ScenePoint {
                position,
                color,
                size: point_size,
            });
        }
    }
    Scene {
        background: BACKGROUND,
        points,
        ..Default::default()
    }
}

/// A perspective camera in front of the grid, looking at the origin, for a viewport of the
/// given size in pixels.
pub fn camera(width: u32, height: u32) -> ViewParams {
    let eye = DVec3::new(0.0, 0.0, 6.0);
    let fov_y = 45f64.to_radians();
    let aspect = f64::from(width.max(1)) / f64::from(height.max(1));
    let proj = DMat4::perspective_rh_gl(fov_y, aspect, 0.1, 100.0);
    let view = DMat4::look_at_rh(eye, DVec3::ZERO, DVec3::Y);
    ViewParams {
        eye,
        view_proj: proj * view,
        fov_y,
        viewport_height_px: height.max(1) as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_size_is_clamped_to_the_slider_range() {
        let mut state = ViewerState::default();
        state.set_point_size(100.0);
        assert_eq!(state.point_size, *POINT_SIZE_RANGE.end());
        state.set_point_size(-3.0);
        assert_eq!(state.point_size, *POINT_SIZE_RANGE.start());
    }

    #[test]
    fn every_demo_point_takes_the_slider_size() {
        let scene = demo_scene(5.0);
        assert_eq!(scene.points.len(), GRID_SIDE * GRID_SIDE);
        assert!(scene.points.iter().all(|p| p.size == 5.0));
    }

    #[test]
    fn demo_grid_fits_the_camera_view() {
        // Corners of the grid must project inside the clip volume for a square viewport.
        let view = camera(64, 64);
        let scene = demo_scene(1.0);
        for p in scene.points.iter().filter(|p| {
            let edge = (GRID_SIDE - 1) as f64 / 2.0 * GRID_SPACING;
            p.position.x.abs() >= edge - 1e-9 || p.position.y.abs() >= edge - 1e-9
        }) {
            let c = view.view_proj * p.position.extend(1.0);
            let (x, y) = (c.x / c.w, c.y / c.w);
            assert!(x.abs() <= 1.0 && y.abs() <= 1.0, "clipped at {p:?}");
        }
    }

    #[test]
    fn demo_scene_draws_points_on_the_gpu() {
        let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("viewer demo scene") else {
            return;
        };
        let target = renderer.create_render_target(64, 64).unwrap();
        renderer.render_into(&target, &demo_scene(6.0), &[], &camera(64, 64));
        let img = renderer.read_target(&target).unwrap();
        let background = [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2], BACKGROUND[3]];
        assert!(img
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| *p != background));
    }
}
