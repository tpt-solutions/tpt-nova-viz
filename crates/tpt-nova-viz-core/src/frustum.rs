// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::{Aabb, DMat4, DVec3, DVec4};

/// View frustum as six inward-facing planes (`normal.xyz · p + normal.w >= 0` is inside).
#[derive(Debug, Clone, Copy)]
pub struct Frustum {
    planes: [DVec4; 6],
}

impl Frustum {
    /// Extracts the planes from a combined view-projection matrix (OpenGL clip space,
    /// depth in `-1..=1`, Gribb–Hartmann method).
    pub fn from_view_proj(m: DMat4) -> Self {
        let (r0, r1, r2, r3) = (m.row(0), m.row(1), m.row(2), m.row(3));
        let raw = [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r3 + r2, r3 - r2];
        let planes = raw.map(|p| {
            let len = p.truncate().length();
            if len > 0.0 {
                p / len
            } else {
                p
            }
        });
        Self { planes }
    }

    pub fn contains_point(&self, p: DVec3) -> bool {
        self.planes
            .iter()
            .all(|pl| pl.truncate().dot(p) + pl.w >= 0.0)
    }

    /// Conservative test: `false` only if the box is entirely outside one plane.
    pub fn intersects_aabb(&self, b: &Aabb) -> bool {
        self.planes.iter().all(|pl| {
            let n = pl.truncate();
            // Most positive corner along the plane normal.
            let p = DVec3::new(
                if n.x >= 0.0 { b.max.x } else { b.min.x },
                if n.y >= 0.0 { b.max.y } else { b.min.y },
                if n.z >= 0.0 { b.max.z } else { b.min.z },
            );
            n.dot(p) + pl.w >= 0.0
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orthographic_box_culls_outside() {
        // Ortho box x,y,z in [-1,1] => identity clip volume.
        let f = Frustum::from_view_proj(DMat4::IDENTITY);
        assert!(f.contains_point(DVec3::ZERO));
        assert!(!f.contains_point(DVec3::new(2.0, 0.0, 0.0)));
        let inside = Aabb::new(DVec3::splat(-0.5), DVec3::splat(0.5));
        let outside = Aabb::new(DVec3::splat(3.0), DVec3::splat(4.0));
        let straddling = Aabb::new(DVec3::new(0.5, 0.0, 0.0), DVec3::new(2.0, 0.5, 0.5));
        assert!(f.intersects_aabb(&inside));
        assert!(!f.intersects_aabb(&outside));
        assert!(f.intersects_aabb(&straddling));
    }
}
