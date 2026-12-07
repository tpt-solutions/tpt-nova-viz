// SPDX-License-Identifier: MIT OR Apache-2.0
//! GPU overlay for annotations. The segments become scene lines, drawn in the same pass as the
//! scene's triangles, so the renderer's depth buffer hides any part that is behind solid
//! geometry. This replaces the conservative CPU occlusion map for the line overlay.
use crate::components::Annotation;
use crate::render::annotation_segments;
use tpt_nova_viz_core::{Color, DVec3};
use tpt_nova_viz_render::SceneLine;

/// Scene lines for the visible annotations, in each one's style colour (with its opacity). `up`
/// orients arrow heads. Lines are one pixel wide on the GPU, so the style's `line_width` is not
/// applied on this path. Add the result to `Scene::lines`, next to the occluding triangles.
pub fn annotation_scene_lines<'a>(
    annotations: impl IntoIterator<Item = &'a Annotation>,
    up: DVec3,
) -> Vec<SceneLine> {
    let mut lines = Vec::new();
    for a in annotations.into_iter().filter(|a| a.visible) {
        let color = rgba8(a.style.color, a.style.opacity);
        for (p, q) in annotation_segments(a, up) {
            lines.push(SceneLine { a: p, b: q, color });
        }
    }
    lines
}

fn rgba8(c: Color, opacity: f32) -> [u8; 4] {
    let to_byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [
        to_byte(c.r),
        to_byte(c.g),
        to_byte(c.b),
        to_byte(c.a * opacity),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::{AnnotationId, AnnotationKind, AnnotationStyle};
    use tpt_nova_viz_core::{DMat4, ViewParams};
    use tpt_nova_viz_render::{gpu_for_test, Scene, ScenePoint, SceneTriangle};

    fn polyline(points: Vec<DVec3>, visible: bool) -> Annotation {
        Annotation {
            id: AnnotationId(1),
            kind: AnnotationKind::Polyline { points },
            position: DVec3::ZERO,
            text: String::new(),
            style: AnnotationStyle::default(),
            visible,
            locked: false,
        }
    }

    #[test]
    fn hidden_annotations_produce_no_lines() {
        let a = polyline(vec![DVec3::ZERO, DVec3::X], false);
        assert!(annotation_scene_lines([&a], DVec3::Y).is_empty());
    }

    #[test]
    fn polyline_becomes_one_line_per_segment_in_the_style_colour() {
        let a = polyline(vec![DVec3::ZERO, DVec3::X, DVec3::new(1.0, 1.0, 0.0)], true);
        let lines = annotation_scene_lines([&a], DVec3::Y);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].a, DVec3::ZERO);
        assert_eq!(lines[0].b, DVec3::X);
        // Default style: colour (1.0, 0.85, 0.1), opacity 1.
        assert_eq!(lines[0].color, [255, 217, 26, 255]);
    }

    #[test]
    fn opacity_scales_the_alpha() {
        let mut a = polyline(vec![DVec3::ZERO, DVec3::X], true);
        a.style.opacity = 0.5;
        let lines = annotation_scene_lines([&a], DVec3::Y);
        assert_eq!(lines[0].color[3], 128);
    }

    /// The same view as the CPU occlusion test: eye on +z, looking at the origin.
    fn perspective_view() -> ViewParams {
        let eye = DVec3::new(0.0, 0.0, 10.0);
        let view_proj = DMat4::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e4)
            * DMat4::look_at_rh(eye, DVec3::ZERO, DVec3::Y);
        ViewParams {
            eye,
            view_proj,
            fov_y: 60f64.to_radians(),
            viewport_height_px: 128.0,
        }
    }

    /// Counts pixels that carry the annotation colour (bright yellow), so the grey wall and the
    /// black background do not count.
    fn line_pixels(img: &tpt_nova_viz_core::RgbaImage, x0: u32, x1: u32) -> usize {
        (x0..x1)
            .flat_map(|x| (0..128).map(move |y| (x, y)))
            .filter(|&(x, y)| {
                let i = ((y * 128 + x) * 4) as usize;
                let p = &img.pixels[i..i + 4];
                p[0] > 200 && p[1] > 180 && p[2] < 80
            })
            .count()
    }

    #[test]
    fn gpu_depth_hides_the_line_behind_the_wall() {
        let Some(mut renderer) = gpu_for_test("annotation scene lines") else {
            return;
        };
        let view = perspective_view();
        let grey = [90, 90, 90, 255];
        let wall = SceneTriangle {
            corners: [
                DVec3::new(-10.0, -10.0, 0.0),
                DVec3::new(10.0, -10.0, 0.0),
                DVec3::new(0.0, 10.0, 0.0),
            ],
            color: grey,
            metallic: 0.0,
            roughness: 1.0,
        };
        let line = polyline(
            vec![DVec3::new(-8.0, 0.0, -2.0), DVec3::new(8.0, 0.0, -2.0)],
            true,
        );
        let target = renderer.create_render_target(128, 128).unwrap();
        let background = [0, 0, 0, 255];

        // Line alone: drawn across the middle.
        let open = Scene {
            background,
            lines: annotation_scene_lines([&line], DVec3::Y),
            ..Default::default()
        };
        renderer.render_into(&target, &open, &[], &view);
        let open_img = renderer.read_target(&target).unwrap();
        assert!(line_pixels(&open_img, 40, 88) > 0);

        // Same line with the wall in front: the middle is hidden, the ends are not.
        let walled = Scene {
            background,
            triangles: vec![wall],
            lines: annotation_scene_lines([&line], DVec3::Y),
            ..Default::default()
        };
        renderer.render_into(&target, &walled, &[], &view);
        let walled_img = renderer.read_target(&target).unwrap();
        assert_eq!(line_pixels(&walled_img, 40, 88), 0);
        assert!(line_pixels(&walled_img, 0, 30) > 0);
        assert!(line_pixels(&walled_img, 98, 128) > 0);
    }

    #[test]
    fn scene_points_and_lines_share_the_scene_type() {
        // The overlay is a plain `Scene` field, so it combines with points and triangles.
        let line = polyline(vec![DVec3::ZERO, DVec3::X], true);
        let scene = Scene {
            points: vec![ScenePoint {
                position: DVec3::ZERO,
                color: [255; 4],
                size: 1.0,
            }],
            lines: annotation_scene_lines([&line], DVec3::Y),
            ..Default::default()
        };
        assert_eq!(scene.lines.len(), 1);
        assert_eq!(scene.points.len(), 1);
    }
}
