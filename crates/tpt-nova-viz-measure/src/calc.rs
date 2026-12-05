// SPDX-License-Identifier: MIT OR Apache-2.0
//! Pure geometry in double precision.
use std::fmt;
use tpt_nova_viz_core::DVec3;

/// Why a measurement could not be computed.
#[derive(Debug, Clone, PartialEq)]
pub enum MeasureError {
    /// Wrong number of points for the measurement kind.
    PointCount { expected: &'static str, got: usize },
    /// Points are coincident, collinear, or otherwise do not define the quantity.
    Degenerate(&'static str),
    /// The unit cannot express this kind of quantity.
    UnitMismatch,
    /// No surface is available for a surface-based calculation.
    NoSurface,
}

impl fmt::Display for MeasureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MeasureError::PointCount { expected, got } => {
                write!(f, "expected {expected} points, got {got}")
            }
            MeasureError::Degenerate(what) => write!(f, "degenerate input: {what}"),
            MeasureError::UnitMismatch => write!(f, "unit does not match the measurement kind"),
            MeasureError::NoSurface => write!(f, "no surface available for geodesic measurement"),
        }
    }
}

impl std::error::Error for MeasureError {}

/// Angle at `vertex` between rays to `a` and `c`, in radians (`0..=π`).
pub fn angle_three_point(a: DVec3, vertex: DVec3, c: DVec3) -> Result<f64, MeasureError> {
    let u = (a - vertex)
        .try_normalize()
        .ok_or(MeasureError::Degenerate("angle arm of zero length"))?;
    let w = (c - vertex)
        .try_normalize()
        .ok_or(MeasureError::Degenerate("angle arm of zero length"))?;
    Ok(u.dot(w).clamp(-1.0, 1.0).acos())
}

/// Angle between the directed lines `a1→a2` and `b1→b2`, in radians (`0..=π`).
pub fn angle_between_lines(
    a1: DVec3,
    a2: DVec3,
    b1: DVec3,
    b2: DVec3,
) -> Result<f64, MeasureError> {
    let u = (a2 - a1)
        .try_normalize()
        .ok_or(MeasureError::Degenerate("zero-length line"))?;
    let w = (b2 - b1)
        .try_normalize()
        .ok_or(MeasureError::Degenerate("zero-length line"))?;
    Ok(u.dot(w).clamp(-1.0, 1.0).acos())
}

/// Area of a planar (or nearly planar) polygon in 3D, using Newell's method.
pub fn polygon_area(points: &[DVec3]) -> Result<f64, MeasureError> {
    if points.len() < 3 {
        return Err(MeasureError::Degenerate("polygon needs at least 3 points"));
    }
    // Newell's sum is taken relative to the first vertex: the result is unchanged, but the
    // terms stay polygon-sized instead of ~|offset|² when the polygon is far from the origin.
    let origin = points[0];
    let mut n = DVec3::ZERO;
    for i in 0..points.len() {
        let a = points[i] - origin;
        let b = points[(i + 1) % points.len()] - origin;
        n += a.cross(b);
    }
    Ok(n.length() * 0.5)
}

/// Radius of the circle through three points (zero-area triangles are rejected).
pub fn circle_radius(a: DVec3, b: DVec3, c: DVec3) -> Result<f64, MeasureError> {
    let area2 = (b - a).cross(c - a).length();
    if area2 <= f64::EPSILON {
        return Err(MeasureError::Degenerate(
            "collinear points have no circumcircle",
        ));
    }
    let sides = (b - a).length() * (c - b).length() * (a - c).length();
    // R = abc / (4 * area), with area = area2 / 2.
    Ok(sides / (2.0 * area2))
}

/// Enclosed volume of a closed triangle mesh (divergence theorem). The result is only
/// meaningful when the surface is closed and consistently oriented; its absolute value is returned.
pub fn triangle_mesh_volume(triangles: &[[DVec3; 3]]) -> f64 {
    // Measure from the bounding-box minimum rather than the world origin. The signed sum is
    // the same for a closed mesh, but origin-based terms are ~|offset|³ and lose all precision
    // when the mesh sits far from the origin.
    let Some(min) = triangles.iter().flatten().copied().reduce(|a, b| a.min(b)) else {
        return 0.0;
    };
    let signed: f64 = triangles
        .iter()
        .map(|t| {
            let (a, b, c) = (t[0] - min, t[1] - min, t[2] - min);
            a.dot(b.cross(c))
        })
        .sum();
    signed.abs() / 6.0
}

/// Closest point to `p` on triangle `abc` (Ericson, *Real-Time Collision Detection* §5.1.5).
pub fn closest_point_on_triangle(p: DVec3, a: DVec3, b: DVec3, c: DVec3) -> DVec3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI};

    #[test]
    fn right_angle_and_lines() {
        let a = angle_three_point(DVec3::X, DVec3::ZERO, DVec3::Y).unwrap();
        assert!((a - FRAC_PI_2).abs() < 1e-12);
        let l = angle_between_lines(DVec3::ZERO, DVec3::X, DVec3::ZERO, -DVec3::X).unwrap();
        assert!((l - PI).abs() < 1e-12);
        assert!(angle_three_point(DVec3::ZERO, DVec3::ZERO, DVec3::X).is_err());
    }

    #[test]
    fn square_area_is_exact() {
        let sq = [
            DVec3::ZERO,
            DVec3::X * 2.0,
            DVec3::new(2.0, 2.0, 0.0),
            DVec3::Y * 2.0,
        ];
        assert!((polygon_area(&sq).unwrap() - 4.0).abs() < 1e-12);
        assert!(polygon_area(&sq[..2]).is_err());
    }

    #[test]
    fn circumradius_of_right_triangle_is_half_hypotenuse() {
        let r = circle_radius(DVec3::ZERO, DVec3::X * 3.0, DVec3::Y * 4.0).unwrap();
        assert!((r - 2.5).abs() < 1e-12);
        assert!(circle_radius(DVec3::ZERO, DVec3::X, DVec3::X * 2.0).is_err());
    }

    #[test]
    fn unit_cube_volume() {
        // Build the six faces of [0,1]^3 and orient each triangle outwards by its normal.
        let faces: [([DVec3; 4], DVec3); 6] = [
            (
                [DVec3::ZERO, DVec3::Y, DVec3::Y + DVec3::Z, DVec3::Z],
                -DVec3::X,
            ),
            (
                [
                    DVec3::X,
                    DVec3::X + DVec3::Z,
                    DVec3::ONE,
                    DVec3::X + DVec3::Y,
                ],
                DVec3::X,
            ),
            (
                [DVec3::ZERO, DVec3::X, DVec3::X + DVec3::Z, DVec3::Z],
                -DVec3::Y,
            ),
            (
                [
                    DVec3::Y,
                    DVec3::Y + DVec3::Z,
                    DVec3::ONE,
                    DVec3::X + DVec3::Y,
                ],
                DVec3::Y,
            ),
            (
                [DVec3::ZERO, DVec3::X, DVec3::X + DVec3::Y, DVec3::Y],
                -DVec3::Z,
            ),
            (
                [
                    DVec3::Z,
                    DVec3::X + DVec3::Z,
                    DVec3::ONE,
                    DVec3::Y + DVec3::Z,
                ],
                DVec3::Z,
            ),
        ];
        let mut tris = Vec::new();
        for (q, n) in faces {
            for mut t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                if (t[1] - t[0]).cross(t[2] - t[0]).dot(n) < 0.0 {
                    t.swap(1, 2);
                }
                tris.push(t);
            }
        }
        assert!((triangle_mesh_volume(&tris) - 1.0).abs() < 1e-12);
        // Corner tetrahedron (0,0,0),(1,0,0),(0,1,0),(0,0,1): volume 1/6, faces outward.
        let tet = [
            [DVec3::ZERO, DVec3::Y, DVec3::X],
            [DVec3::ZERO, DVec3::X, DVec3::Z],
            [DVec3::ZERO, DVec3::Z, DVec3::Y],
            [DVec3::X, DVec3::Y, DVec3::Z],
        ];
        assert!((triangle_mesh_volume(&tet) - 1.0 / 6.0).abs() < 1e-12);
    }

    #[test]
    fn closest_point_regions() {
        let (a, b, c) = (DVec3::ZERO, DVec3::X, DVec3::Y);
        assert!(
            (closest_point_on_triangle(DVec3::new(0.2, 0.2, 5.0), a, b, c)
                - DVec3::new(0.2, 0.2, 0.0))
            .length()
                < 1e-12
        );
        assert_eq!(
            closest_point_on_triangle(DVec3::new(-1.0, -1.0, 0.0), a, b, c),
            a
        );
        assert_eq!(
            closest_point_on_triangle(DVec3::new(2.0, -1.0, 0.0), a, b, c),
            b
        );
        let edge = closest_point_on_triangle(DVec3::new(0.5, -1.0, 0.0), a, b, c);
        assert!((edge - DVec3::new(0.5, 0.0, 0.0)).length() < 1e-12);
    }
}
