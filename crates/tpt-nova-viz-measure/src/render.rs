// SPDX-License-Identifier: MIT OR Apache-2.0
//! CPU overlay for measurements: the defining points joined by lines.
//!
//! Angles draw their two legs and an arc at the vertex; areas draw the closed outline; distance
//! draws the points as an open polyline; radius and diameter draw the circle through their three
//! points. Text labels are not drawn yet: they need a font.
use crate::components::{Measurement, MeasurementKind};
use tpt_nova_viz_core::{draw_world_polyline, DMat4, DVec3, Dash, RgbaImage};

/// Segments used to approximate an arc or circle.
const ARC_SEGMENTS: usize = 48;

/// Points along the shorter arc from `a` to `c` around `vertex`, at a quarter of the shorter arm.
/// Empty when an arm has zero length.
pub fn angle_arc(a: DVec3, vertex: DVec3, c: DVec3) -> Vec<DVec3> {
    let (arm_a, arm_c) = (a - vertex, c - vertex);
    let (Some(u), Some(w)) = (arm_a.try_normalize(), arm_c.try_normalize()) else {
        return Vec::new();
    };
    let radius = 0.25 * arm_a.length().min(arm_c.length());
    let cos = u.dot(w).clamp(-1.0, 1.0);
    let theta = cos.acos();
    // Unit vector in the arm plane, perpendicular to `u`, pointing toward `w`.
    let Some(perp) = (w - u * cos).try_normalize() else {
        return Vec::new(); // straight angle or no angle: nothing to draw
    };
    (0..=ARC_SEGMENTS)
        .map(|i| {
            let t = theta * i as f64 / ARC_SEGMENTS as f64;
            vertex + (u * t.cos() + perp * t.sin()) * radius
        })
        .collect()
}

/// Closed polyline of the circle through `a`, `b` and `c`. Empty when the points are collinear.
pub fn circle_through(a: DVec3, b: DVec3, c: DVec3) -> Vec<DVec3> {
    let (ab, ac) = (b - a, c - a);
    let n = ab.cross(ac);
    let n2 = n.length_squared();
    if n2 <= f64::EPSILON {
        return Vec::new();
    }
    // Circumcentre offset from `a`: (|ab|² ac - |ac|² ab) × n / (2 |n|²).
    let q = (ac * ab.length_squared() - ab * ac.length_squared()).cross(n) / (2.0 * n2);
    let centre = a + q;
    let radius = q.length();
    let Some(u) = q.try_normalize() else {
        return Vec::new();
    };
    let v = n.normalize().cross(u);
    (0..ARC_SEGMENTS)
        .map(|i| {
            let t = std::f64::consts::TAU * i as f64 / ARC_SEGMENTS as f64;
            centre + (u * t.cos() + v * t.sin()) * radius
        })
        .collect()
}

/// Draws one measurement into `img`. Hidden measurements and volumes (no overlay) are skipped.
pub fn render_measurement(
    img: &mut RgbaImage,
    view_proj: DMat4,
    m: &Measurement,
    rgba: [u8; 4],
    dash: Option<Dash>,
) {
    if !m.visible {
        return;
    }
    match m.kind {
        MeasurementKind::Volume => {}
        MeasurementKind::Area => {
            draw_world_polyline(img, view_proj, &m.points, true, rgba, dash);
        }
        MeasurementKind::Distance => {
            draw_world_polyline(img, view_proj, &m.points, false, rgba, dash);
        }
        MeasurementKind::Angle => {
            draw_world_polyline(img, view_proj, &m.points, false, rgba, dash);
            if let [a, v, c] = m.points[..] {
                let arc = angle_arc(a, v, c);
                draw_world_polyline(img, view_proj, &arc, false, rgba, dash);
            }
        }
        MeasurementKind::Radius | MeasurementKind::Diameter => {
            draw_world_polyline(img, view_proj, &m.points, false, rgba, dash);
            if let [a, b, c] = m.points[..] {
                let circle = circle_through(a, b, c);
                draw_world_polyline(img, view_proj, &circle, true, rgba, dash);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::MeasurementUnit;
    use tpt_nova_viz_core::DVec3;

    fn ortho() -> DMat4 {
        DMat4::orthographic_rh(0.0, 10.0, 0.0, 10.0, -1.0, 1.0)
    }

    fn count_set(img: &RgbaImage) -> usize {
        img.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] != 0)
            .count()
    }

    #[test]
    fn distance_draws_a_line_between_its_points() {
        let m = Measurement::new(
            MeasurementKind::Distance,
            MeasurementUnit::Meters,
            vec![DVec3::new(1.0, 5.0, 0.0), DVec3::new(9.0, 5.0, 0.0)],
        );
        let mut img = RgbaImage::new(10, 10);
        render_measurement(&mut img, ortho(), &m, [255, 255, 0, 255], None);
        // Row for world y = 5 is pixel row 5 (y flipped: 10 - 5 = 5).
        assert_eq!(img.get(3, 5), [255, 255, 0, 255]);
        assert!(count_set(&img) >= 8);
    }

    #[test]
    fn circle_through_right_triangle_has_hypotenuse_as_diameter() {
        // Right angle at the origin: the circumcentre is the hypotenuse midpoint, radius 5.
        let a = DVec3::new(0.0, 0.0, 0.0);
        let b = DVec3::new(6.0, 0.0, 0.0);
        let c = DVec3::new(0.0, 8.0, 0.0);
        let circle = circle_through(a, b, c);
        assert!(!circle.is_empty());
        let centre = DVec3::new(3.0, 4.0, 0.0);
        for p in &circle {
            assert!(
                ((*p - centre).length() - 5.0).abs() < 1e-9,
                "point {p:?} is on the circle"
            );
        }
    }

    #[test]
    fn right_angle_arc_spans_ninety_degrees() {
        let arc = angle_arc(DVec3::X * 4.0, DVec3::ZERO, DVec3::Y * 4.0);
        let first = arc[0];
        let last = *arc.last().unwrap();
        assert!(
            (first - DVec3::X).length() < 1e-9,
            "starts on the first arm"
        );
        assert!((last - DVec3::Y).length() < 1e-9, "ends on the second arm");
    }

    #[test]
    fn angle_and_radius_overlays_draw_their_arcs() {
        let angle = Measurement::new(
            MeasurementKind::Angle,
            MeasurementUnit::Meters,
            vec![
                DVec3::new(9.0, 1.0, 0.0),
                DVec3::new(1.0, 1.0, 0.0),
                DVec3::new(1.0, 9.0, 0.0),
            ],
        );
        let mut img = RgbaImage::new(10, 10);
        render_measurement(&mut img, ortho(), &angle, [255; 4], None);
        let legs_only = {
            let mut i = RgbaImage::new(10, 10);
            draw_world_polyline(&mut i, ortho(), &angle.points, false, [255; 4], None);
            count_set(&i)
        };
        assert!(
            count_set(&img) > legs_only,
            "the arc adds pixels beyond the legs"
        );

        let radius = Measurement::new(
            MeasurementKind::Radius,
            MeasurementUnit::Meters,
            vec![
                DVec3::new(2.0, 5.0, 0.0),
                DVec3::new(5.0, 8.0, 0.0),
                DVec3::new(8.0, 5.0, 0.0),
            ],
        );
        let mut img = RgbaImage::new(10, 10);
        render_measurement(&mut img, ortho(), &radius, [255; 4], None);
        assert!(count_set(&img) > 20, "the circle is drawn");
    }

    #[test]
    fn hidden_and_volume_measurements_draw_nothing() {
        let mut hidden = Measurement::new(
            MeasurementKind::Distance,
            MeasurementUnit::Meters,
            vec![DVec3::new(1.0, 5.0, 0.0), DVec3::new(9.0, 5.0, 0.0)],
        );
        hidden.visible = false;
        let mut img = RgbaImage::new(10, 10);
        render_measurement(&mut img, ortho(), &hidden, [255; 4], None);
        assert_eq!(count_set(&img), 0);

        let volume = Measurement::new(
            MeasurementKind::Volume,
            MeasurementUnit::Meters,
            vec![DVec3::ZERO, DVec3::X, DVec3::Y],
        );
        render_measurement(&mut img, ortho(), &volume, [255; 4], None);
        assert_eq!(count_set(&img), 0);
    }
}
