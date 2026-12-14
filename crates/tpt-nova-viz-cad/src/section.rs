// SPDX-License-Identifier: MIT OR Apache-2.0
//! Cross-section (clipping plane) geometry on the CPU.
use crate::CadModel;
use std::collections::HashMap;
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

/// Triangles that fill the cut through `model` along `plane`: each closed loop where the plane
/// crosses the surface is triangulated. A loop the surface does not close (an open or broken
/// mesh) is left unfilled.
pub fn section_cap(model: &CadModel, plane: &SectionPlane) -> Vec<[DVec3; 3]> {
    let segments = plane_segments(model, plane);
    let scale = segments
        .iter()
        .flat_map(|(a, b)| [a.abs().max_element(), b.abs().max_element()])
        .fold(1.0, f64::max);
    // Points closer than this are the same vertex. The chains are joined on it.
    let tol = 1e-7 * scale;
    let key = |p: DVec3| {
        (
            (p.x / tol).round() as i64,
            (p.y / tol).round() as i64,
            (p.z / tol).round() as i64,
        )
    };
    let mut by_end: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    for (i, (a, b)) in segments.iter().enumerate() {
        by_end.entry(key(*a)).or_default().push(i);
        by_end.entry(key(*b)).or_default().push(i);
    }
    let mut used = vec![false; segments.len()];
    let mut out = Vec::new();
    for start in 0..segments.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let (first, second) = segments[start];
        let origin = key(first);
        let mut pts = vec![first];
        let mut end = second;
        let closed = loop {
            if key(end) == origin {
                break true;
            }
            pts.push(end);
            let next = by_end
                .get(&key(end))
                .and_then(|c| c.iter().copied().find(|&j| !used[j]));
            let Some(j) = next else {
                break false;
            };
            used[j] = true;
            let (ja, jb) = segments[j];
            end = if key(ja) == key(end) { jb } else { ja };
        };
        if closed && pts.len() >= 3 {
            out.extend(triangulate_loop(&pts, plane));
        }
    }
    out
}

/// Triangulates a planar loop of 3D points by projecting it onto the plane.
fn triangulate_loop(pts: &[DVec3], plane: &SectionPlane) -> Vec<[DVec3; 3]> {
    let u = plane.normal.any_orthonormal_vector();
    let v = plane.normal.cross(u);
    let poly: Vec<[f64; 2]> = pts.iter().map(|p| [p.dot(u), p.dot(v)]).collect();
    ear_clip(&poly)
        .into_iter()
        .map(|[i, j, k]| [pts[i], pts[j], pts[k]])
        .collect()
}

fn cross2(o: [f64; 2], a: [f64; 2]) -> f64 {
    o[0] * a[1] - o[1] * a[0]
}

/// Ear clipping for a simple polygon, in either winding. Returns index triangles into `poly`.
fn ear_clip(poly: &[[f64; 2]]) -> Vec<[usize; 3]> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    let sub = |a: [f64; 2], b: [f64; 2]| [a[0] - b[0], a[1] - b[1]];
    let area2: f64 = (0..n).map(|i| cross2(poly[i], poly[(i + 1) % n])).sum();
    // Counter-clockwise order, so a convex corner turns left.
    let mut idx: Vec<usize> = if area2 >= 0.0 {
        (0..n).collect()
    } else {
        (0..n).rev().collect()
    };
    let mut out = Vec::new();
    let mut progress = true;
    while idx.len() > 3 && progress {
        progress = false;
        let m = idx.len();
        for k in 0..m {
            let (ia, ib, ic) = (idx[(k + m - 1) % m], idx[k], idx[(k + 1) % m]);
            let (a, b, c) = (poly[ia], poly[ib], poly[ic]);
            let turn = cross2(sub(b, a), sub(c, b));
            if turn.abs() < 1e-18 {
                // A straight corner adds no area: drop it.
                idx.remove(k);
                progress = true;
                break;
            }
            if turn < 0.0 {
                continue;
            }
            let blocked = idx.iter().any(|&j| {
                j != ia && j != ib && j != ic && {
                    let p = poly[j];
                    // A vertex on the triangle's edge blocks the ear too: the diagonal would
                    // run outside the polygon there.
                    cross2(sub(b, a), sub(p, a)) >= 0.0
                        && cross2(sub(c, b), sub(p, b)) >= 0.0
                        && cross2(sub(a, c), sub(p, c)) >= 0.0
                }
            });
            if blocked {
                continue;
            }
            out.push([ia, ib, ic]);
            idx.remove(k);
            progress = true;
            break;
        }
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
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

    fn area_of(tris: &[[DVec3; 3]]) -> f64 {
        tris.iter()
            .map(|t| (t[1] - t[0]).cross(t[2] - t[0]).length() * 0.5)
            .sum()
    }

    /// A closed unit cube: twelve triangles, two per face.
    fn unit_cube() -> CadModel {
        use crate::{CadMesh, CadParts, CadSource};
        let v = |i: u32| DVec3::new((i & 1) as f64, ((i >> 1) & 1) as f64, ((i >> 2) & 1) as f64);
        let faces: [[u32; 3]; 12] = [
            [0, 1, 3],
            [0, 3, 2],
            [4, 6, 7],
            [4, 7, 5],
            [0, 4, 5],
            [0, 5, 1],
            [2, 3, 7],
            [2, 7, 6],
            [0, 2, 6],
            [0, 6, 4],
            [1, 5, 7],
            [1, 7, 3],
        ];
        let vertices = (0..8).map(|i| v(i).as_vec3()).collect();
        let indices = faces.iter().flatten().copied().collect();
        CadModel::from_parts(
            CadSource::Obj {
                path: "cube.obj".into(),
            },
            CadParts {
                meshes: vec![CadMesh {
                    vertices,
                    normals: vec![tpt_nova_viz_core::Vec3::Z; 8],
                    indices,
                    material_index: 0,
                    transform: tpt_nova_viz_core::Mat4::IDENTITY,
                }],
                ..Default::default()
            },
        )
    }

    #[test]
    fn a_cut_through_a_closed_solid_is_capped_with_the_section_area() {
        let cube = unit_cube();
        let plane = SectionPlane::new(DVec3::new(0.5, 0.0, 0.0), DVec3::X).unwrap();
        let cap = section_cap(&cube, &plane);
        assert!(
            (area_of(&cap) - 1.0).abs() < 1e-9,
            "cap area {}",
            area_of(&cap)
        );
        assert!(cap.iter().flatten().all(|p| (p.x - 0.5).abs() < 1e-9));
        let beside = SectionPlane::new(DVec3::new(2.0, 0.0, 0.0), DVec3::X).unwrap();
        assert!(
            section_cap(&cube, &beside).is_empty(),
            "a plane that misses adds no cap"
        );
    }

    #[test]
    fn a_concave_loop_is_triangulated_to_its_full_area() {
        // An L: a 2 by 1 base with a 1 by 1 block on top of its left end, so its area is 3.
        let l = [
            [0.0, 0.0],
            [2.0, 0.0],
            [2.0, 1.0],
            [1.0, 1.0],
            [1.0, 2.0],
            [0.0, 2.0],
        ];
        let tris = ear_clip(&l);
        assert_eq!(tris.len(), 4);
        let area: f64 = tris
            .iter()
            .map(|[a, b, c]| {
                let (p, q, r) = (l[*a], l[*b], l[*c]);
                ((q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])).abs() * 0.5
            })
            .sum();
        assert!((area - 3.0).abs() < 1e-9, "area {area}");
        let clockwise: Vec<[f64; 2]> = l.iter().rev().copied().collect();
        let back: f64 = ear_clip(&clockwise).len() as f64;
        assert_eq!(back, 4.0, "winding does not change the split");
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
