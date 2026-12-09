// SPDX-License-Identifier: MIT OR Apache-2.0
//! CPU overlay for measurements: the defining points joined by lines.
//!
//! Angles draw their two legs and an arc at the vertex; areas draw the closed outline; distance
//! draws the points as an open polyline; radius and diameter draw the circle through their three
//! points. [`render_measurement_label`] draws the value as text.
use crate::components::{format_value, Measurement, MeasurementKind};
use tpt_nova_ecs::World;
use tpt_nova_viz_annotate::{draw_label_at, draw_label_at_depth, LabelCache, LabelFont};
use tpt_nova_viz_core::{
    draw_world_polyline, DMat4, DVec3, Dash, OcclusionMap, RgbaImage, VizResult,
};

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

/// ECS system that draws every visible [`Measurement`] in `world` onto `img`: its lines, and its
/// value as a label. Returns how many labels were drawn. Labels are rasterised at `px` pixels
/// with `precision` decimal places, and repeated values come from `cache`.
///
/// This is a CPU overlay. It runs after the frame is rendered, so it is not hidden by geometry;
/// use [`render_measurement_label`] with occluders for that.
#[allow(clippy::too_many_arguments)]
pub fn measurement_render_system(
    world: &World,
    img: &mut RgbaImage,
    view_proj: DMat4,
    font: &LabelFont,
    cache: &mut LabelCache,
    px: f32,
    precision: u32,
    rgba: [u8; 4],
) -> VizResult<usize> {
    let mut labels = 0;
    for (_, m) in world.query_1::<Measurement>() {
        render_measurement(img, view_proj, m, rgba, None);
        if render_measurement_label(img, view_proj, m, font, cache, px, precision, rgba, None)? {
            labels += 1;
        }
    }
    Ok(labels)
}

/// The point the value text is centred on: the midpoint of a distance, the vertex of an angle,
/// and the centroid of the defining points for area, radius and diameter. `None` when there
/// are no points.
pub fn label_anchor(m: &Measurement) -> Option<DVec3> {
    let pts = &m.points;
    match m.kind {
        MeasurementKind::Distance => {
            let (first, last) = (pts.first()?, pts.last()?);
            Some((*first + *last) * 0.5)
        }
        MeasurementKind::Angle => pts.get(1).copied(),
        _ => {
            if pts.is_empty() {
                return None;
            }
            Some(pts.iter().copied().sum::<DVec3>() / pts.len() as f64)
        }
    }
}

/// Draws the value of `m` as text, centred above [`label_anchor`]. The text is the value
/// formatted to `precision` decimal places with its unit. The text is rasterised with `font`
/// at `px` pixels, or taken from `cache` when it was drawn before.
/// Hidden measurements draw nothing. With `occluders`, a label whose anchor is behind solid
/// geometry is skipped, as in [`draw_label_at_depth`].
#[allow(clippy::too_many_arguments)]
pub fn render_measurement_label(
    img: &mut RgbaImage,
    view_proj: DMat4,
    m: &Measurement,
    font: &LabelFont,
    cache: &mut LabelCache,
    px: f32,
    precision: u32,
    rgba: [u8; 4],
    occluders: Option<&OcclusionMap>,
) -> VizResult<bool> {
    if !m.visible || !m.value.is_finite() {
        return Ok(false);
    }
    let Some(anchor) = label_anchor(m) else {
        return Ok(false);
    };
    let text = format_value(m.value, m.unit, precision);
    let label = cache.get_or_rasterize(font, &text, px)?;
    let drawn = match occluders {
        Some(occ) => draw_label_at_depth(img, view_proj, anchor, label, rgba, occ),
        None => draw_label_at(img, view_proj, anchor, label, rgba),
    };
    Ok(drawn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::MeasurementUnit;
    use tpt_nova_viz_core::{DMat4, DVec3};

    fn ortho() -> DMat4 {
        tpt_nova_viz_core::compat::orthographic_rh(0.0, 10.0, 0.0, 10.0, -1.0, 1.0)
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

    fn label_font() -> LabelFont {
        LabelFont::bundled().expect("bundled font loads")
    }

    #[test]
    fn label_anchor_is_the_midpoint_of_a_distance_and_the_vertex_of_an_angle() {
        let d = Measurement::new(
            MeasurementKind::Distance,
            MeasurementUnit::Meters,
            vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(4.0, 2.0, 0.0)],
        );
        assert_eq!(label_anchor(&d), Some(DVec3::new(2.0, 1.0, 0.0)));
        let a = Measurement::new(
            MeasurementKind::Angle,
            MeasurementUnit::Degrees,
            vec![
                DVec3::new(1.0, 0.0, 0.0),
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(0.0, 1.0, 0.0),
            ],
        );
        assert_eq!(label_anchor(&a), Some(DVec3::ZERO));
        let empty = Measurement::new(MeasurementKind::Area, MeasurementUnit::SquareMeters, vec![]);
        assert_eq!(label_anchor(&empty), None);
    }

    #[test]
    fn value_text_is_drawn_above_the_measured_span() {
        let m = Measurement::new(
            MeasurementKind::Distance,
            MeasurementUnit::Meters,
            vec![DVec3::new(16.0, 32.0, 0.0), DVec3::new(48.0, 32.0, 0.0)],
        );
        let ortho = tpt_nova_viz_core::compat::orthographic_rh(0.0, 64.0, 0.0, 64.0, -1.0, 1.0);
        let mut img = RgbaImage::new(64, 64);
        let drawn = render_measurement_label(
            &mut img,
            ortho,
            &m,
            &label_font(),
            &mut LabelCache::new(4),
            12.0,
            2,
            [255, 255, 255, 255],
            None,
        )
        .unwrap();
        assert!(drawn);
        // The anchor is at row 32. Image rows grow downwards, so text above it has smaller rows.
        let rows_with_ink: Vec<u32> = (0..64)
            .filter(|&y| (0..64).any(|x| img.get(x, y)[3] != 0))
            .collect();
        assert!(!rows_with_ink.is_empty());
        assert!(rows_with_ink.iter().all(|&y| y < 32), "{rows_with_ink:?}");
    }

    #[test]
    fn hidden_measurements_draw_no_text() {
        let mut m = Measurement::new(
            MeasurementKind::Distance,
            MeasurementUnit::Meters,
            vec![DVec3::new(16.0, 32.0, 0.0), DVec3::new(48.0, 32.0, 0.0)],
        );
        m.visible = false;
        let ortho = tpt_nova_viz_core::compat::orthographic_rh(0.0, 64.0, 0.0, 64.0, -1.0, 1.0);
        let mut img = RgbaImage::new(64, 64);
        let drawn = render_measurement_label(
            &mut img,
            ortho,
            &m,
            &label_font(),
            &mut LabelCache::new(4),
            12.0,
            2,
            [255; 4],
            None,
        )
        .unwrap();
        assert!(!drawn);
        assert!(img.pixels.iter().all(|&v| v == 0));
    }

    #[test]
    fn label_behind_solid_geometry_is_skipped() {
        use tpt_nova_viz_core::{OcclusionMap, ViewParams};
        let eye = DVec3::new(0.0, 0.0, 10.0);
        let view_proj =
            tpt_nova_viz_core::compat::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e4)
                * tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::ZERO, DVec3::Y);
        let view = ViewParams {
            eye,
            view_proj,
            fov_y: 60f64.to_radians(),
            viewport_height_px: 128.0,
        };
        // A wall at z = 0 covers the middle of the view. The measured span is at z = -2.
        let wall = [[
            DVec3::new(-10.0, -10.0, 0.0),
            DVec3::new(10.0, -10.0, 0.0),
            DVec3::new(0.0, 10.0, 0.0),
        ]];
        let occ = OcclusionMap::build(&wall, &view, 128);
        let m = Measurement::new(
            MeasurementKind::Distance,
            MeasurementUnit::Meters,
            vec![DVec3::new(-1.0, 0.0, -2.0), DVec3::new(1.0, 0.0, -2.0)],
        );
        let mut img = RgbaImage::new(128, 128);
        let drawn = render_measurement_label(
            &mut img,
            view_proj,
            &m,
            &label_font(),
            &mut LabelCache::new(4),
            12.0,
            2,
            [255; 4],
            Some(&occ),
        )
        .unwrap();
        assert!(!drawn);
        assert!(img.pixels.iter().all(|&v| v == 0));
    }
}
