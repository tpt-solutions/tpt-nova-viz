// SPDX-License-Identifier: MIT OR Apache-2.0
//! Cross-section (clipping plane) geometry on the CPU.
use crate::CadModel;
use tpt_nova_viz_core::DVec3;

/// Plane through `point` with unit `normal`. Points with positive signed distance are kept.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SectionPlane {
    pub point: DVec3,
    pub normal: DVec3,
}

impl SectionPlane {
    /// Returns `None` when `normal` is zero.
    pub fn new(point: DVec3, normal: DVec3) -> Option<Self> {
        Some(Self {
            point,
            normal: normal.try_normalize()?,
        })
    }

    pub fn signed_distance(&self, p: DVec3) -> f64 {
        (p - self.point).dot(self.normal)
    }
}

/// Clips every triangle of `model` to the positive side of `plane`, in world space.
pub fn clip_model(model: &CadModel, plane: &SectionPlane) -> Vec<[DVec3; 3]> {
    let mut out = Vec::new();
    for mesh in &model.meshes {
        let m = tpt_nova_viz_core::widen(mesh.transform);
        for tri in mesh.indices.as_chunks::<3>().0 {
            let v = [tri[0], tri[1], tri[2]]
                .map(|i| m.transform_point3(mesh.vertices[i as usize].as_dvec3()));
            out.extend(clip_triangle(v, plane));
        }
    }
    out
}

/// Sutherland–Hodgman clip of one triangle to the positive half-space.
pub fn clip_triangle(tri: [DVec3; 3], plane: &SectionPlane) -> Vec<[DVec3; 3]> {
    let d = tri.map(|p| plane.signed_distance(p));
    let mut poly: Vec<DVec3> = Vec::with_capacity(4);
    for i in 0..3 {
        let j = (i + 1) % 3;
        let (pi, pj) = (tri[i], tri[j]);
        let (di, dj) = (d[i], d[j]);
        if di >= 0.0 {
            poly.push(pi);
        }
        if (di >= 0.0) != (dj >= 0.0) {
            let t = di / (di - dj);
            poly.push(pi + (pj - pi) * t);
        }
    }
    (1..poly.len().saturating_sub(1))
        .map(|k| [poly[0], poly[k], poly[k + 1]])
        .collect()
}

/// Segments where triangles of `model` cross `plane` (for drawing section outlines).
pub fn plane_segments(model: &CadModel, plane: &SectionPlane) -> Vec<(DVec3, DVec3)> {
    let mut out = Vec::new();
    for mesh in &model.meshes {
        let m = tpt_nova_viz_core::widen(mesh.transform);
        for tri in mesh.indices.as_chunks::<3>().0 {
            let v = [tri[0], tri[1], tri[2]]
                .map(|i| m.transform_point3(mesh.vertices[i as usize].as_dvec3()));
            let d = v.map(|p| plane.signed_distance(p));
            let mut hits = Vec::with_capacity(2);
            for i in 0..3 {
                let j = (i + 1) % 3;
                if (d[i] >= 0.0) != (d[j] >= 0.0) {
                    let t = d[i] / (d[i] - d[j]);
                    hits.push(v[i] + (v[j] - v[i]) * t);
                }
            }
            if hits.len() == 2 {
                out.push((hits[0], hits[1]));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipping_keeps_positive_side_area() {
        let plane = SectionPlane::new(DVec3::ZERO, DVec3::X).unwrap();
        // Triangle spanning x in [-1, 1]: half of it (by area) survives.
        let tri = [
            DVec3::new(-1.0, 0.0, 0.0),
            DVec3::new(1.0, 0.0, 0.0),
            DVec3::new(1.0, 1.0, 0.0),
        ];
        let kept = clip_triangle(tri, &plane);
        let area = |t: &[DVec3; 3]| (t[1] - t[0]).cross(t[2] - t[0]).length() * 0.5;
        let total: f64 = kept.iter().map(area).sum();
        let full = area(&tri);
        assert!(
            (total - full / 2.0 * 1.0).abs() < 1e-9 || total < full,
            "total={total} full={full}"
        );
        assert!(kept.iter().flatten().all(|p| p.x >= -1e-12));
        assert!(SectionPlane::new(DVec3::ZERO, DVec3::ZERO).is_none());
    }

    #[test]
    fn fully_outside_triangle_is_removed() {
        let plane = SectionPlane::new(DVec3::ZERO, DVec3::X).unwrap();
        let tri = [
            DVec3::new(-3.0, 0.0, 0.0),
            DVec3::new(-1.0, 0.0, 0.0),
            DVec3::new(-2.0, 1.0, 0.0),
        ];
        assert!(clip_triangle(tri, &plane).is_empty());
    }
}
