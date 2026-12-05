// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::calc::closest_point_on_triangle;
use tpt_nova_viz_core::DVec3;

/// Snaps `point` to the surface: the nearest triangle vertex within `radius` wins; otherwise
/// the nearest point on any triangle within `radius`. `None` if nothing is close enough.
pub fn snap_to_surface(point: DVec3, surface: &[[DVec3; 3]], radius: f64) -> Option<DVec3> {
    let mut best_vertex: Option<(f64, DVec3)> = None;
    for tri in surface {
        for &v in tri {
            let d = (v - point).length();
            if d <= radius && best_vertex.is_none_or(|(bd, _)| d < bd) {
                best_vertex = Some((d, v));
            }
        }
    }
    if let Some((_, v)) = best_vertex {
        return Some(v);
    }
    let mut best_face: Option<(f64, DVec3)> = None;
    for tri in surface {
        let q = closest_point_on_triangle(point, tri[0], tri[1], tri[2]);
        let d = (q - point).length();
        if d <= radius && best_face.is_none_or(|(bd, _)| d < bd) {
            best_face = Some((d, q));
        }
    }
    best_face.map(|(_, q)| q)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertex_beats_face_and_radius_limits() {
        let tri = [
            DVec3::ZERO,
            DVec3::new(10.0, 0.0, 0.0),
            DVec3::new(0.0, 10.0, 0.0),
        ];
        let s = snap_to_surface(DVec3::new(0.1, 0.1, 0.05), &[tri], 0.5).unwrap();
        assert_eq!(s, DVec3::ZERO);
        let face = snap_to_surface(DVec3::new(3.0, 3.0, 0.2), &[tri], 0.5).unwrap();
        assert!((face - DVec3::new(3.0, 3.0, 0.0)).length() < 1e-9);
        assert!(snap_to_surface(DVec3::new(50.0, 50.0, 0.0), &[tri], 0.5).is_none());
    }
}
