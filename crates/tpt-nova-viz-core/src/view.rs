// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::{DMat4, DVec3, Frustum, Mat4, Vec3};

/// Everything a CPU-side system needs to know about the active camera.
#[derive(Debug, Clone, Copy)]
pub struct ViewParams {
    /// Eye position in world space (double precision).
    pub eye: DVec3,
    /// Combined view-projection matrix.
    pub view_proj: DMat4,
    /// Vertical field of view in radians (perspective views).
    pub fov_y: f64,
    /// Viewport height in pixels.
    pub viewport_height_px: f32,
}

impl ViewParams {
    pub fn frustum(&self) -> Frustum {
        Frustum::from_view_proj(self.view_proj)
    }

    /// Pixels per world unit at `distance` from the eye for a perspective view.
    pub fn pixels_per_unit(&self, distance: f64) -> f64 {
        let d = distance.max(f64::EPSILON);
        (self.viewport_height_px as f64 * 0.5) / (d * (self.fov_y * 0.5).tan())
    }
}

/// Converts a world-space point to render space relative to `origin`, in `f32`.
///
/// Subtracting in `f64` before the cast keeps sub-millimetre accuracy even when
/// the scene sits many kilometres from the world origin.
pub fn rebase(point: DVec3, origin: DVec3) -> Vec3 {
    (point - origin).as_vec3()
}

/// Seconds elapsed since the previous frame. Insert as a world resource each tick.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FrameTime {
    pub seconds: f32,
}

/// Widens a single-precision transform to double precision.
pub fn widen(m: Mat4) -> DMat4 {
    DMat4::from_cols_array(&m.to_cols_array().map(f64::from))
}
