// SPDX-License-Identifier: MIT OR Apache-2.0
//! CPU overlay for annotation markup: arrows, callout leaders, cloud and polyline outlines.
//!
//! Text is not drawn. Drawing it needs a font and a glyph atlas, which this crate does not
//! contain, so `Text` annotations produce no segments.
use crate::components::{Annotation, AnnotationKind};
use crate::geometry::{arrow_segments, callout_segments, cloud_segments, polyline_segments};
use tpt_nova_viz_core::{draw_world_polyline, DMat4, DVec3, Dash, RgbaImage};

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
        let ortho = DMat4::orthographic_rh(0.0, 10.0, 0.0, 10.0, -1.0, 1.0);
        render_annotation(&mut img, ortho, &a, DVec3::Y, [255; 4], None);
        assert!(img.pixels.iter().all(|&v| v == 0));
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
        let ortho = DMat4::orthographic_rh(0.0, 10.0, 0.0, 10.0, -1.0, 1.0);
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
