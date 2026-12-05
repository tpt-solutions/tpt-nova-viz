// SPDX-License-Identifier: MIT OR Apache-2.0
//! Fitting and damping helpers.
use tpt_nova_viz_core::Aabb;

/// Distance at which a sphere of radius `radius` exactly fills a view with vertical field
/// of view `fov_y`, scaled by `margin` (1.0 = touching the edges; 1.1 leaves a 10% border).
pub fn fit_distance(bounds: &Aabb, fov_y: f64, margin: f64) -> f64 {
    let radius = (bounds.diagonal() * 0.5).max(f64::EPSILON);
    radius * margin / (fov_y * 0.5).sin()
}

/// Exponential damping of `current` towards `goal`. `lambda` is the convergence rate per
/// second; the same `lambda` gives the same settling time regardless of frame rate.
pub fn damp(current: f64, goal: f64, lambda: f64, dt: f64) -> f64 {
    goal + (current - goal) * (-lambda * dt).exp()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tpt_nova_viz_core::DVec3;

    #[test]
    fn fit_distance_frames_the_sphere() {
        let b = Aabb::new(DVec3::splat(-1.0), DVec3::splat(1.0));
        let fov = 60f64.to_radians();
        let d = fit_distance(&b, fov, 1.0);
        let radius = b.diagonal() * 0.5;
        assert!((radius / d - (fov * 0.5).sin()).abs() < 1e-12);
    }

    #[test]
    fn damping_converges_independent_of_frame_rate() {
        let mut a = 10.0;
        for _ in 0..60 {
            a = damp(a, 0.0, 5.0, 1.0 / 60.0);
        }
        let mut b = 10.0;
        // Same total time (1 s) in 10 coarse steps.
        for _ in 0..10 {
            b = damp(b, 0.0, 5.0, 0.1);
        }
        assert!((a - b).abs() < 1e-9);
        assert!(a < 0.1);
    }
}
