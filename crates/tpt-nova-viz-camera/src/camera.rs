// SPDX-License-Identifier: MIT OR Apache-2.0
use tpt_nova_ecs::Component;
use tpt_nova_viz_core::{DMat4, DVec3};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VizCameraMode {
    Orbit,
    Pan,
    Zoom,
    Fly,
    Walk,
    Orthographic,
}

/// Limits applied after every change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraConstraints {
    pub min_distance: f64,
    pub max_distance: f64,
    /// Radians; pitch 0 is the horizon, positive looks down from above.
    pub min_pitch: f64,
    pub max_pitch: f64,
    pub allow_roll: bool,
}

impl Default for CameraConstraints {
    fn default() -> Self {
        Self {
            min_distance: 1e-6,
            max_distance: 1e9,
            min_pitch: -std::f64::consts::FRAC_PI_2 + 0.01,
            max_pitch: std::f64::consts::FRAC_PI_2 - 0.01,
            allow_roll: false,
        }
    }
}

/// Camera state. Orbits `target` at `distance` along `yaw`/`pitch` (Y-up).
#[derive(Debug, Clone, PartialEq)]
pub struct VizCamera {
    pub mode: VizCameraMode,
    pub target: DVec3,
    pub distance: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub near: f64,
    pub far: f64,
    /// Vertical field of view, radians.
    pub fov: f64,
    /// Half the visible height in world units (orthographic mode).
    pub ortho_scale: f64,
    pub constraints: CameraConstraints,
}

impl Component for VizCamera {}

impl Default for VizCamera {
    fn default() -> Self {
        Self {
            mode: VizCameraMode::Orbit,
            target: DVec3::ZERO,
            distance: 10.0,
            yaw: 0.0,
            pitch: 0.3,
            roll: 0.0,
            near: 0.01,
            far: 1e7,
            fov: 45f64.to_radians(),
            ortho_scale: 5.0,
            constraints: CameraConstraints::default(),
        }
    }
}

impl VizCamera {
    /// Unit vector from `target` towards the eye.
    pub fn offset_dir(&self) -> DVec3 {
        DVec3::new(
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
            self.pitch.cos() * self.yaw.cos(),
        )
    }

    /// Eye position in world space (double precision).
    pub fn eye(&self) -> DVec3 {
        self.target + self.offset_dir() * self.distance
    }

    /// Unit view direction (eye → target).
    pub fn forward(&self) -> DVec3 {
        -self.offset_dir()
    }

    /// Camera right and up vectors, honouring `roll` when allowed.
    pub fn basis(&self) -> (DVec3, DVec3) {
        let f = self.forward();
        let right = f.cross(DVec3::Y).normalize_or(DVec3::X);
        let up = right.cross(f);
        let (s, c) = self.roll.sin_cos();
        (right * c + up * s, up * c - right * s)
    }

    /// Enforces distance, pitch and roll limits.
    pub fn apply_constraints(&mut self) {
        let c = self.constraints;
        self.distance = self.distance.clamp(c.min_distance, c.max_distance);
        self.pitch = self.pitch.clamp(c.min_pitch, c.max_pitch);
        if !c.allow_roll {
            self.roll = 0.0;
        }
        self.yaw = self.yaw.rem_euclid(std::f64::consts::TAU);
    }

    /// Orbit by angular deltas (radians).
    pub fn orbit(&mut self, d_yaw: f64, d_pitch: f64) {
        self.yaw += d_yaw;
        self.pitch += d_pitch;
        self.apply_constraints();
    }

    /// Pan the target in the view plane by `(dx, dy)` in units of the current distance.
    pub fn pan(&mut self, dx: f64, dy: f64) {
        let (right, up) = self.basis();
        let scale = self.distance;
        self.target += (right * dx + up * dy) * scale;
    }

    /// Multiply the distance by `factor` (< 1 zooms in).
    pub fn zoom(&mut self, factor: f64) {
        if factor > 0.0 && factor.is_finite() {
            self.distance *= factor;
            self.apply_constraints();
        }
    }

    /// Fly: move the eye along the view direction and its right/up axes.
    pub fn fly(&mut self, forward: f64, right: f64, up: f64) {
        let (r, u) = self.basis();
        let f = self.forward();
        self.target += f * forward + r * right + u * up;
    }

    /// Walk: move horizontally in the yaw direction, keeping the target's height.
    pub fn walk(&mut self, forward: f64, right: f64) {
        let f = DVec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos());
        let r = f.cross(DVec3::Y).normalize_or(DVec3::X);
        self.target += f * forward + r * right;
    }

    /// Projection-view matrix for an aspect ratio, using the camera's mode.
    pub fn view_proj(&self, aspect: f64) -> DMat4 {
        let eye = self.eye();
        let view = tpt_nova_viz_core::compat::look_at_rh(eye, self.target, self.basis().1);
        let proj = match self.mode {
            VizCameraMode::Orthographic => {
                let hh = self.ortho_scale;
                let hw = hh * aspect;
                tpt_nova_viz_core::compat::orthographic_rh_gl(-hw, hw, -hh, hh, self.near, self.far)
            }
            _ => {
                tpt_nova_viz_core::compat::perspective_rh_gl(self.fov, aspect, self.near, self.far)
            }
        };
        proj * view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_keeps_distance_and_clamps_pitch() {
        let mut c = VizCamera::default();
        let d0 = c.eye().distance(c.target);
        c.orbit(1.0, 10.0);
        assert!((c.eye().distance(c.target) - d0).abs() < 1e-9);
        assert!(c.pitch <= c.constraints.max_pitch);
    }

    #[test]
    fn zoom_respects_limits() {
        let mut c = VizCamera {
            constraints: CameraConstraints {
                min_distance: 1.0,
                max_distance: 20.0,
                ..Default::default()
            },
            ..Default::default()
        };
        c.zoom(1e-9);
        assert_eq!(c.distance, 1.0);
        c.zoom(1e9);
        assert_eq!(c.distance, 20.0);
    }

    #[test]
    fn pan_moves_target_perpendicular_to_view() {
        let mut c = VizCamera::default();
        let f = c.forward();
        let before = c.target;
        c.pan(1.0, 0.0);
        assert!((c.target - before).dot(f).abs() < 1e-9);
        assert!(c.target != before);
    }

    #[test]
    fn walk_keeps_height_and_fly_moves_forward() {
        let mut c = VizCamera {
            target: DVec3::new(0.0, 1.7, 0.0),
            ..Default::default()
        };
        c.walk(2.0, 0.0);
        assert_eq!(c.target.y, 1.7);
        let mut f = VizCamera::default();
        let before = f.target;
        f.fly(1.0, 0.0, 0.0);
        assert!((f.target - before).dot(f.forward()) > 0.99);
    }

    /// Software stand-in for an on-hardware check: millimetre motion about 1000 km from the
    /// origin stays within micrometres in `f64`, and the render-side rebase keeps millimetre
    /// detail in `f32` relative to the eye.
    #[test]
    fn millimetre_steps_survive_1000_km_from_the_origin() {
        use tpt_nova_viz_core::rebase;
        let start = DVec3::new(1.0e6, -2.0e6, 5.0e5);
        let mut cam = VizCamera {
            target: start,
            distance: 2.0,
            ..VizCamera::default()
        };
        // 1000 pans of 0.5 mm each, in world units (pan scales by distance).
        for _ in 0..1000 {
            cam.pan(0.5e-3 / cam.distance, 0.0);
        }
        let moved = (cam.target - start).length();
        assert!(
            (moved - 0.5).abs() < 1e-6,
            "0.5 m of 0.5 mm steps came out as {moved} m"
        );

        // A point 0.5 mm to the right of the eye, rebased into f32 for rendering.
        let eye = cam.eye();
        let (right, _) = cam.basis();
        let p = eye + right * 0.5e-3;
        let rel = rebase(p, eye);
        let err = (f64::from(rel.length()) - 0.5e-3).abs();
        assert!(err < 1e-6, "rebased offset error {err} m");
    }
}
