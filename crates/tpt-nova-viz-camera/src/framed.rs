// SPDX-License-Identifier: MIT OR Apache-2.0
//! A framed orbit view: a camera around the centre of a box, at a given yaw and pitch, far
//! enough back that the whole box fits. The command line's named views and the viewer's orbit
//! both use it.
use crate::{fit_distance, VizCamera};
use tpt_nova_viz_core::{Aabb, ViewParams};

/// Vertical field of view, in degrees.
const FOV_DEGREES: f64 = 45.0;
/// Extra room around the box, so its corners are not on the edge of the image.
const FIT_MARGIN: f64 = 1.1;

/// View parameters for an orbit around `bounds`. `yaw` and `pitch` are radians. `zoom` scales
/// the framing distance: below 1 is closer, above 1 is further out. The near and far planes
/// follow the distance, so a model of any size stays inside the frustum.
pub fn framed_view(
    bounds: &Aabb,
    yaw: f64,
    pitch: f64,
    zoom: f64,
    width: u32,
    height: u32,
) -> ViewParams {
    let fov = FOV_DEGREES.to_radians();
    let distance = (fit_distance(bounds, fov, FIT_MARGIN) * zoom).max(1e-6);
    let aspect = f64::from(width) / f64::from(height.max(1));
    let camera = VizCamera {
        target: bounds.center(),
        distance,
        yaw,
        pitch,
        fov,
        near: distance * 1e-3,
        far: distance * 1e3,
        ..VizCamera::default()
    };
    ViewParams {
        eye: camera.eye(),
        view_proj: camera.view_proj(aspect),
        fov_y: fov,
        viewport_height_px: height as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tpt_nova_viz_core::DVec3;

    fn unit_box() -> Aabb {
        Aabb {
            min: DVec3::ZERO,
            max: DVec3::splat(1.0),
        }
    }

    #[test]
    fn zoom_moves_the_eye_towards_or_away_from_the_box() {
        let near = framed_view(&unit_box(), 0.0, 0.3, 0.5, 100, 100);
        let far = framed_view(&unit_box(), 0.0, 0.3, 2.0, 100, 100);
        let centre = DVec3::splat(0.5);
        assert!((near.eye - centre).length() < (far.eye - centre).length());
    }

    #[test]
    fn the_viewport_height_is_kept_and_a_zero_height_does_not_divide_by_zero() {
        let view = framed_view(&unit_box(), 0.0, 0.0, 1.0, 640, 0);
        assert_eq!(view.viewport_height_px, 0.0);
        assert!(view.view_proj.is_finite());
    }
}
