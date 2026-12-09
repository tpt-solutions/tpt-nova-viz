// SPDX-License-Identifier: MIT OR Apache-2.0
//! Projection drivers (`viz_camera_projection_driver`).
use tpt_nova_viz_core::{DMat4, DVec2, DVec3};

/// Maps camera-space directions to normalised device coordinates in `[-1, 1]`.
pub trait ProjectionDriver: Send + Sync {
    fn name(&self) -> &'static str;
    /// Clip-space matrix for rasterisers, if the projection is expressible as one.
    fn matrix(
        &self,
        aspect: f64,
        near: f64,
        far: f64,
        fov_y: f64,
        half_height: f64,
    ) -> Option<DMat4>;
    /// NDC of a camera-space direction (`-Z` forward). `None` when outside the projection.
    fn project_dir(&self, dir: DVec3, fov_y: f64, aspect: f64) -> Option<DVec2>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PerspectiveProjection;

#[derive(Debug, Clone, Copy, Default)]
pub struct OrthographicProjection;

/// Equidistant fisheye: radius on the image is proportional to the angle from the axis.
#[derive(Debug, Clone, Copy, Default)]
pub struct FisheyeProjection;

impl ProjectionDriver for PerspectiveProjection {
    fn name(&self) -> &'static str {
        "perspective"
    }

    fn matrix(
        &self,
        aspect: f64,
        near: f64,
        far: f64,
        fov_y: f64,
        _half_height: f64,
    ) -> Option<DMat4> {
        Some(tpt_nova_viz_core::compat::perspective_rh_gl(
            fov_y, aspect, near, far,
        ))
    }

    fn project_dir(&self, dir: DVec3, fov_y: f64, aspect: f64) -> Option<DVec2> {
        if dir.z >= 0.0 {
            return None;
        }
        let t = (fov_y * 0.5).tan();
        Some(DVec2::new(
            dir.x / (-dir.z * t * aspect),
            dir.y / (-dir.z * t),
        ))
    }
}

impl ProjectionDriver for OrthographicProjection {
    fn name(&self) -> &'static str {
        "orthographic"
    }

    fn matrix(
        &self,
        aspect: f64,
        near: f64,
        far: f64,
        _fov_y: f64,
        half_height: f64,
    ) -> Option<DMat4> {
        let hw = half_height * aspect;
        Some(tpt_nova_viz_core::compat::orthographic_rh_gl(
            -hw,
            hw,
            -half_height,
            half_height,
            near,
            far,
        ))
    }

    fn project_dir(&self, dir: DVec3, _fov_y: f64, _aspect: f64) -> Option<DVec2> {
        // Orthographic projection drops depth; points behind the camera are still visible.
        Some(DVec2::new(dir.x, dir.y))
    }
}

impl ProjectionDriver for FisheyeProjection {
    fn name(&self) -> &'static str {
        "fisheye"
    }

    fn matrix(
        &self,
        _aspect: f64,
        _near: f64,
        _far: f64,
        _fov_y: f64,
        _half_height: f64,
    ) -> Option<DMat4> {
        None
    }

    fn project_dir(&self, dir: DVec3, fov_y: f64, aspect: f64) -> Option<DVec2> {
        let d = dir.normalize();
        let theta = (-d.z).clamp(-1.0, 1.0).acos();
        let planar = DVec2::new(d.x, d.y);
        let len = planar.length();
        if len < 1e-12 {
            return Some(DVec2::ZERO);
        }
        // Radius 1 at the half-field-of-view angle.
        let r = theta / (fov_y * 0.5);
        let dirn = planar / len;
        let p = dirn * r;
        Some(DVec2::new(p.x / aspect.max(1e-9), p.y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perspective_axis_maps_to_centre_and_edges_map_to_unit() {
        let p = PerspectiveProjection;
        let fov = 60f64.to_radians();
        assert_eq!(p.project_dir(DVec3::NEG_Z, fov, 1.0).unwrap(), DVec2::ZERO);
        let edge = p
            .project_dir(DVec3::new(0.0, (fov * 0.5).tan(), -1.0), fov, 1.0)
            .unwrap();
        assert!((edge.y - 1.0).abs() < 1e-12);
        assert!(p.project_dir(DVec3::Z, fov, 1.0).is_none());
    }

    #[test]
    fn fisheye_edge_of_field_has_unit_radius() {
        let f = FisheyeProjection;
        let fov = 180f64.to_radians();
        let edge = f.project_dir(DVec3::new(1.0, 0.0, 0.0), fov, 1.0).unwrap();
        assert!((edge.length() - 1.0).abs() < 1e-9, "edge={edge:?}");
        assert!(f.matrix(1.0, 0.1, 10.0, fov, 1.0).is_none());
    }
}
