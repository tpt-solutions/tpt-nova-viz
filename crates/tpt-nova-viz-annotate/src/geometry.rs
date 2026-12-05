// SPDX-License-Identifier: MIT OR Apache-2.0
//! Markup geometry on the CPU: line segments for arrows, callouts, polylines and clouds,
//! plus billboard orientation. Drawing these is left to the renderer.
use tpt_nova_viz_core::{DQuat, DVec3};

/// Arrow shaft from `origin` to `target` with a two-segment head at `target`.
/// `head_len` and `head_width` are in world units; the head is clamped to the shaft length.
pub fn arrow_segments(
    origin: DVec3,
    target: DVec3,
    head_len: f64,
    head_width: f64,
    up: DVec3,
) -> Vec<(DVec3, DVec3)> {
    let shaft = target - origin;
    let len = shaft.length();
    if len <= f64::EPSILON {
        return Vec::new();
    }
    let dir = shaft / len;
    let head = head_len.min(len);
    let base = target - dir * head;
    let side = {
        let s = dir.cross(up);
        let s = if s.length_squared() > 1e-18 {
            s
        } else {
            dir.cross(DVec3::X)
        };
        s.normalize_or_zero() * head_width * 0.5
    };
    vec![
        (origin, target),
        (target, base + side),
        (target, base - side),
    ]
}

/// Leader line from a text anchor (`from`) to `target`, returned as a single segment
/// plus a short elbow when `elbow` is non-zero.
pub fn callout_segments(from: DVec3, target: DVec3, elbow: DVec3) -> Vec<(DVec3, DVec3)> {
    if elbow.length_squared() <= f64::EPSILON {
        return vec![(from, target)];
    }
    let corner = from + elbow;
    vec![(from, corner), (corner, target)]
}

/// Consecutive segments through `points`. `closed` adds the closing segment.
pub fn polyline_segments(points: &[DVec3], closed: bool) -> Vec<(DVec3, DVec3)> {
    let mut out: Vec<(DVec3, DVec3)> = points.windows(2).map(|w| (w[0], w[1])).collect();
    if closed && points.len() > 2 {
        out.push((points[points.len() - 1], points[0]));
    }
    out
}

/// Revision-cloud outline: each edge of the closed `points` loop is replaced by an
/// arc-like scallop of `segments` pieces bulging `bulge` outwards from the loop centre.
pub fn cloud_segments(points: &[DVec3], segments: usize, bulge: f64) -> Vec<(DVec3, DVec3)> {
    if points.len() < 2 || segments == 0 {
        return Vec::new();
    }
    let centre = points.iter().copied().sum::<DVec3>() / points.len() as f64;
    let mut out = Vec::new();
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        let mid = (a + b) * 0.5;
        let outward = (mid - centre).normalize_or_zero();
        let mut prev = a;
        for k in 1..=segments {
            let t = k as f64 / segments as f64;
            let on_edge = a + (b - a) * t;
            // Parabolic bulge peaking mid-edge.
            let lift = outward * bulge * 4.0 * t * (1.0 - t);
            let next = on_edge + lift;
            out.push((prev, next));
            prev = next;
        }
    }
    out
}

/// Orientation that turns a billboard's +Z to face the eye, keeping world-up where possible.
pub fn billboard_orientation(position: DVec3, eye: DVec3) -> DQuat {
    let forward = (eye - position).try_normalize().unwrap_or(DVec3::Z);
    let up = if forward.cross(DVec3::Y).length_squared() > 1e-12 {
        DVec3::Y
    } else {
        DVec3::X
    };
    DQuat::from_mat3(&glam_basis(forward, up))
}

fn glam_basis(z: DVec3, up: DVec3) -> tpt_nova_viz_core::DMat3 {
    let x = up.cross(z).normalize();
    let y = z.cross(x);
    tpt_nova_viz_core::DMat3::from_cols(x, y, z)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_head_sits_at_target() {
        let segs = arrow_segments(DVec3::ZERO, DVec3::X * 10.0, 1.0, 0.5, DVec3::Y);
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[0].1, DVec3::X * 10.0);
        assert!((segs[1].0 - DVec3::X * 10.0).length() < 1e-12);
        assert!(arrow_segments(DVec3::ZERO, DVec3::ZERO, 1.0, 1.0, DVec3::Y).is_empty());
    }

    #[test]
    fn cloud_stays_outside_loop_and_closes_each_edge() {
        let square = [
            DVec3::new(-1.0, -1.0, 0.0),
            DVec3::new(1.0, -1.0, 0.0),
            DVec3::new(1.0, 1.0, 0.0),
            DVec3::new(-1.0, 1.0, 0.0),
        ];
        let segs = cloud_segments(&square, 4, 0.2);
        assert_eq!(segs.len(), 16);
        assert!(segs.iter().any(|(_, b)| b.x.abs() > 1.0 || b.y.abs() > 1.0));
    }

    #[test]
    fn billboard_faces_the_eye() {
        let q = billboard_orientation(DVec3::ZERO, DVec3::new(0.0, 0.0, 10.0));
        let z = q * DVec3::Z;
        assert!((z - DVec3::Z).length() < 1e-9, "{z:?}");
        let q2 = billboard_orientation(DVec3::ZERO, DVec3::new(0.0, 10.0, 0.0));
        assert!(q2.is_normalized());
    }
}
