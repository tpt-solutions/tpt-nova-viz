// SPDX-License-Identifier: MIT OR Apache-2.0
//! CPU overlay for annotation markup: arrows, callout leaders, cloud and polyline outlines.
//!
//! Text is not drawn. Drawing it needs a font and a glyph atlas, which this crate does not
//! contain, so `Text` annotations produce no segments.
use crate::components::{Annotation, AnnotationKind};
use crate::geometry::{arrow_segments, callout_segments, cloud_segments, polyline_segments};
use tpt_nova_viz_core::{draw_world_polyline, DMat4, DVec2, DVec3, Dash, OcclusionMap, RgbaImage};

/// World-space line segments that draw `a`. `up` orients arrow heads.
pub fn annotation_segments(a: &Annotation, up: DVec3) -> Vec<(DVec3, DVec3)> {
    match &a.kind {
        AnnotationKind::Text { .. } => Vec::new(),
        AnnotationKind::Arrow { target } => {
            // Head size scales with the shaft so short and long arrows look alike.
            let len = (*target - a.position).length();
            arrow_segments(a.position, *target, len * 0.15, len * 0.15, up)
        }
        AnnotationKind::Callout { target, .. } => {
            // Single leader. Elbow routing is not applied yet.
            callout_segments(a.position, *target, DVec3::ZERO)
        }
        AnnotationKind::Cloud { points } => {
            // Bulge scales with the average edge length of the outline.
            let perimeter: f64 = points
                .windows(2)
                .map(|w| (w[1] - w[0]).length())
                .sum::<f64>()
                + points
                    .first()
                    .zip(points.last())
                    .map_or(0.0, |(f, l)| (*f - *l).length());
            let avg_edge = perimeter / points.len().max(1) as f64;
            cloud_segments(points, 8, avg_edge * 0.25)
        }
        AnnotationKind::Polyline { points } => polyline_segments(points, false),
    }
}

/// Draws `a` into `img`. Hidden annotations draw nothing.
pub fn render_annotation(
    img: &mut RgbaImage,
    view_proj: DMat4,
    a: &Annotation,
    up: DVec3,
    rgba: [u8; 4],
    dash: Option<Dash>,
) {
    if !a.visible {
        return;
    }
    for (p, q) in annotation_segments(a, up) {
        draw_world_polyline(img, view_proj, &[p, q], false, rgba, dash);
    }
}

/// Like [`render_annotation`], but parts of each segment that are behind solid geometry are
/// left out. `occlusion` must be built from the same view as `view_proj`.
///
/// Each segment is sampled about every two pixels of its projected length. Runs of samples that
/// are visible are drawn as pieces. Visibility comes from the conservative
/// [`OcclusionMap`], so a piece can end up slightly too long at a depth edge, never too short.
/// Dash patterns restart at each piece.
pub fn render_annotation_occluded(
    img: &mut RgbaImage,
    view_proj: DMat4,
    a: &Annotation,
    up: DVec3,
    rgba: [u8; 4],
    dash: Option<Dash>,
    occlusion: &OcclusionMap,
) {
    if !a.visible {
        return;
    }
    for (p, q) in annotation_segments(a, up) {
        let steps = sample_count(img, view_proj, p, q);
        let mut run_start: Option<DVec3> = None;
        let mut prev = p;
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let s = p.lerp(q, t);
            let visible = !occlusion.hides_point(s);
            match (visible, run_start) {
                (true, None) => run_start = Some(if i == 0 { s } else { prev }),
                (false, Some(start)) => {
                    draw_world_polyline(img, view_proj, &[start, prev], false, rgba, dash);
                    run_start = None;
                }
                _ => {}
            }
            prev = s;
        }
        if let Some(start) = run_start {
            draw_world_polyline(img, view_proj, &[start, q], false, rgba, dash);
        }
    }
}

/// Number of samples for a segment: about one per two pixels of its projected length.
fn sample_count(img: &RgbaImage, view_proj: DMat4, p: DVec3, q: DVec3) -> usize {
    let project = |v: DVec3| {
        let c = view_proj * v.extend(1.0);
        DVec2::new(c.x / c.w, c.y / c.w)
    };
    let (a, b) = (project(p), project(q));
    let half = DVec2::new(img.width as f64, img.height as f64) * 0.5;
    let px = ((b - a) * half).length();
    if !px.is_finite() {
        return 1;
    }
    ((px / 2.0).ceil() as usize).clamp(1, 1024)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::{AnnotationId, AnnotationStyle};

    fn annotation(kind: AnnotationKind) -> Annotation {
        Annotation {
            id: AnnotationId(1),
            kind,
            position: DVec3::new(1.0, 1.0, 0.0),
            text: String::new(),
            style: AnnotationStyle::default(),
            visible: true,
            locked: false,
        }
    }

    #[test]
    fn text_produces_no_markup() {
        let a = annotation(AnnotationKind::Text { billboard: true });
        assert!(annotation_segments(&a, DVec3::Y).is_empty());
    }

    #[test]
    fn arrow_has_shaft_and_two_head_segments() {
        let mut a = annotation(AnnotationKind::Arrow {
            target: DVec3::new(9.0, 1.0, 0.0),
        });
        let segs = annotation_segments(&a, DVec3::Y);
        assert_eq!(segs.len(), 3);
        assert_eq!(
            segs[0],
            (DVec3::new(1.0, 1.0, 0.0), DVec3::new(9.0, 1.0, 0.0))
        );

        a.visible = false;
        let mut img = RgbaImage::new(10, 10);
        let ortho = tpt_nova_viz_core::compat::orthographic_rh(0.0, 10.0, 0.0, 10.0, -1.0, 1.0);
        render_annotation(&mut img, ortho, &a, DVec3::Y, [255; 4], None);
        assert!(img.pixels.iter().all(|&v| v == 0));
    }

    fn perspective_view() -> (DMat4, tpt_nova_viz_core::ViewParams) {
        let eye = DVec3::new(0.0, 0.0, 10.0);
        let view_proj =
            tpt_nova_viz_core::compat::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e4)
                * tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::ZERO, DVec3::Y);
        let view = tpt_nova_viz_core::ViewParams {
            eye,
            view_proj,
            fov_y: 60f64.to_radians(),
            viewport_height_px: 128.0,
        };
        (view_proj, view)
    }

    #[test]
    fn occluded_line_is_drawn_only_where_it_is_visible() {
        // One wall triangle at z = 0, wide at the bottom and pointing up. At y = 0 it spans
        // x in [-5, 5], and a single triangle covers the cells there, so the occluder is
        // reliable. A line at z = -2 behind it runs from x = -8 to x = 8: hidden in the middle,
        // visible past the wall's edges.
        let (view_proj, view) = perspective_view();
        let wall = [[
            DVec3::new(-10.0, -10.0, 0.0),
            DVec3::new(10.0, -10.0, 0.0),
            DVec3::new(0.0, 10.0, 0.0),
        ]];
        let occ = OcclusionMap::build(&wall, &view, 128);
        let line = annotation(AnnotationKind::Polyline {
            points: vec![DVec3::new(-8.0, 0.0, -2.0), DVec3::new(8.0, 0.0, -2.0)],
        });
        let mut hidden = RgbaImage::new(128, 128);
        render_annotation_occluded(
            &mut hidden,
            view_proj,
            &line,
            DVec3::Y,
            [255; 4],
            None,
            &occ,
        );
        let mut open = RgbaImage::new(128, 128);
        render_annotation(&mut open, view_proj, &line, DVec3::Y, [255; 4], None);

        let drawn = |img: &RgbaImage, x0: u32, x1: u32| {
            (x0..x1)
                .flat_map(|x| (0..128).map(move |y| (x, y)))
                .filter(|&(x, y)| img.pixels[((y * 128 + x) * 4 + 3) as usize] != 0)
                .count()
        };
        // Pixels over the middle of the wall (x 40..88) stay empty; the ends are drawn.
        assert_eq!(drawn(&hidden, 40, 88), 0);
        assert!(drawn(&hidden, 0, 30) > 0);
        assert!(drawn(&hidden, 98, 128) > 0);
        // Without the occluder the whole line is drawn.
        assert!(drawn(&open, 40, 88) > 0);
    }

    #[test]
    fn occluded_line_in_front_of_the_wall_is_drawn_whole() {
        let (view_proj, view) = perspective_view();
        let wall = [
            [
                DVec3::new(-3.0, -3.0, 0.0),
                DVec3::new(3.0, -3.0, 0.0),
                DVec3::new(3.0, 3.0, 0.0),
            ],
            [
                DVec3::new(-3.0, -3.0, 0.0),
                DVec3::new(3.0, 3.0, 0.0),
                DVec3::new(-3.0, 3.0, 0.0),
            ],
        ];
        let occ = OcclusionMap::build(&wall, &view, 128);
        let line = annotation(AnnotationKind::Polyline {
            points: vec![DVec3::new(-2.0, 0.0, 2.0), DVec3::new(2.0, 0.0, 2.0)],
        });
        let mut img = RgbaImage::new(128, 128);
        render_annotation_occluded(&mut img, view_proj, &line, DVec3::Y, [255; 4], None, &occ);
        let mut expected = RgbaImage::new(128, 128);
        render_annotation(&mut expected, view_proj, &line, DVec3::Y, [255; 4], None);
        assert_eq!(img.pixels, expected.pixels);
    }

    #[test]
    fn polyline_and_cloud_draw_pixels() {
        let poly = annotation(AnnotationKind::Polyline {
            points: vec![DVec3::new(1.0, 1.0, 0.0), DVec3::new(8.0, 1.0, 0.0)],
        });
        let cloud = annotation(AnnotationKind::Cloud {
            points: vec![
                DVec3::new(2.0, 5.0, 0.0),
                DVec3::new(5.0, 8.0, 0.0),
                DVec3::new(8.0, 5.0, 0.0),
            ],
        });
        let ortho = tpt_nova_viz_core::compat::orthographic_rh(0.0, 10.0, 0.0, 10.0, -1.0, 1.0);
        let mut img = RgbaImage::new(10, 10);
        render_annotation(&mut img, ortho, &poly, DVec3::Y, [255; 4], None);
        assert!(
            img.pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] != 0)
                .count()
                >= 6
        );
        let mut img2 = RgbaImage::new(10, 10);
        render_annotation(&mut img2, ortho, &cloud, DVec3::Y, [255; 4], None);
        assert!(
            img2.pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] != 0)
                .count()
                > 0
        );
    }
}
