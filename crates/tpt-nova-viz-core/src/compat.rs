// SPDX-License-Identifier: MIT OR Apache-2.0
//! Projection and view matrices under the names used before glam 0.34, which moved them to
//! `glam::dcamera`. The `_gl` forms map depth to `-1..=1`; the others map it to `0..=1`, Y-up, as the
//! old names did.
use glam::{dcamera::rh::proj, dcamera::rh::view, DMat4, DVec3};

/// Right-handed perspective, depth `0..=1`.
pub fn perspective_rh(fov_y: f64, aspect: f64, near: f64, far: f64) -> DMat4 {
    proj::directx::perspective(fov_y, aspect, near, far)
}

/// Right-handed perspective, depth `-1..=1` (OpenGL convention).
pub fn perspective_rh_gl(fov_y: f64, aspect: f64, near: f64, far: f64) -> DMat4 {
    proj::opengl::perspective(fov_y, aspect, near, far)
}

/// Right-handed orthographic projection, depth `0..=1`.
pub fn orthographic_rh(left: f64, right: f64, bottom: f64, top: f64, near: f64, far: f64) -> DMat4 {
    proj::directx::orthographic(left, right, bottom, top, near, far)
}

/// Right-handed orthographic projection, depth `-1..=1` (OpenGL convention).
pub fn orthographic_rh_gl(
    left: f64,
    right: f64,
    bottom: f64,
    top: f64,
    near: f64,
    far: f64,
) -> DMat4 {
    proj::opengl::orthographic(left, right, bottom, top, near, far)
}

/// Right-handed view matrix looking from `eye` at `center`.
pub fn look_at_rh(eye: DVec3, center: DVec3, up: DVec3) -> DMat4 {
    view::look_at_mat4(eye, center, up)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_conventions_differ_as_documented() {
        // A point on the near plane: depth 0 in the 0..1 forms, -1 in the GL forms.
        let p = DVec3::new(0.0, 0.0, -0.1).extend(1.0);
        let z01 = perspective_rh(1.0, 1.0, 0.1, 100.0) * p;
        let zgl = perspective_rh_gl(1.0, 1.0, 0.1, 100.0) * p;
        assert!((z01.z / z01.w).abs() < 1e-9);
        assert!((zgl.z / zgl.w + 1.0).abs() < 1e-9);
    }

    #[test]
    fn look_at_puts_the_target_on_the_negative_z_axis() {
        let m = look_at_rh(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO, DVec3::Y);
        let c = m * DVec3::ZERO.extend(1.0);
        assert!((c.z + 5.0).abs() < 1e-9 && c.x.abs() < 1e-9 && c.y.abs() < 1e-9);
    }
}
