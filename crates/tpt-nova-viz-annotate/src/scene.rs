// SPDX-License-Identifier: MIT OR Apache-2.0
//! GPU overlay for annotations. The segments become scene lines, drawn in the same pass as the
//! scene's triangles, so the renderer's depth buffer hides any part that is behind solid
//! geometry. This replaces the conservative CPU occlusion map for the line overlay.
use crate::atlas::{GlyphMode, TextAtlas};
use crate::components::{Annotation, AnnotationKind};
use crate::label::{advance_px, line_height_px, LabelFont, ANCHOR_GAP_PX};
use crate::ops::AnnotationState;
use crate::render::annotation_segments;
use crate::render_driver::{AnnotationRenderDriver, TextPath};
use crate::vector::vector_text;
use tpt_nova_ecs::World;
use tpt_nova_viz_core::{Color, DVec3, RgbaImage, ViewParams, VizResult};
use tpt_nova_viz_render::{GlyphAtlas, GpuRenderer, Scene, SceneLine, ScreenGlyph, ScreenTriangle};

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

/// Screen glyphs that draw `text` at `px` pixels per em, centred above `anchor` in `color`. The
/// placement matches `draw_label_at`, so GPU and CPU text sit in the same place. Glyphs are
/// appended to `out`, and text with no ink adds nothing. Glyphs are placed in `atlas` as needed.
pub fn text_glyphs(
    atlas: &mut TextAtlas,
    font: &LabelFont,
    text: &str,
    px: f32,
    anchor: DVec3,
    color: [u8; 4],
    out: &mut Vec<ScreenGlyph>,
) -> VizResult<()> {
    let height = line_height_px(font, px)? as f32;
    let mut placed = Vec::new();
    let mut cursor = 0.0f32;
    for ch in text.chars() {
        placed.push((cursor, atlas.glyph(font, ch, px)?));
        cursor += advance_px(font, ch, px);
    }
    // The CPU label is as wide as its advances rounded up, and centred on that width.
    let half = cursor.ceil() / 2.0;
    let top = -(ANCHOR_GAP_PX as f32 + height);
    for (x, g) in placed {
        if g.width == 0 {
            continue;
        }
        out.push(ScreenGlyph {
            anchor,
            offset: [x - half, top],
            size: [g.width as f32, g.height as f32],
            atlas_origin: [g.x as f32, g.y as f32],
            color,
        });
    }
    Ok(())
}

/// Screen triangles that draw `text` as vector outlines, placed as [`text_glyphs`] places glyphs.
/// Each triangle is in `color`, and text with no ink adds nothing.
pub fn text_triangles(
    font: &LabelFont,
    text: &str,
    px: f32,
    anchor: DVec3,
    color: [u8; 4],
    out: &mut Vec<ScreenTriangle>,
) -> VizResult<()> {
    let line = vector_text(font, text, px)?;
    let height = line_height_px(font, px)? as f32;
    // The same placement as `text_glyphs`: centred on the line's width, above the anchor.
    let half = line.width as f32 / 2.0;
    let top = -(ANCHOR_GAP_PX as f32 + height);
    for t in &line.triangles {
        let corner = |i: usize| {
            let p = line.points[t[i]];
            [p.x as f32 - half, p.y as f32 + top]
        };
        out.push(ScreenTriangle {
            anchor,
            corners: [corner(0), corner(1), corner(2)],
            color,
        });
    }
    Ok(())
}

/// Screen triangles for the visible text annotations, drawn as vector outlines. The vector
/// counterpart of [`annotation_text_glyphs`]; it needs no atlas.
pub fn annotation_text_triangles<'a>(
    annotations: impl IntoIterator<Item = &'a Annotation>,
    font: &LabelFont,
) -> VizResult<Vec<ScreenTriangle>> {
    let mut out = Vec::new();
    for a in annotations.into_iter().filter(|a| a.visible) {
        if !matches!(a.kind, AnnotationKind::Text { .. }) || a.text.is_empty() {
            continue;
        }
        let color = rgba8(a.style.color, a.style.opacity);
        text_triangles(
            font,
            &a.text,
            a.style.font_size,
            a.position,
            color,
            &mut out,
        )?;
    }
    Ok(out)
}

/// Screen glyphs for the visible text annotations: each one's text, drawn at its position in its
/// style colour (with its opacity) and `font_size` pixels per em. Text is drawn screen-aligned,
/// whatever its `billboard` flag.
pub fn annotation_text_glyphs<'a>(
    annotations: impl IntoIterator<Item = &'a Annotation>,
    atlas: &mut TextAtlas,
    font: &LabelFont,
) -> VizResult<Vec<ScreenGlyph>> {
    let mut out = Vec::new();
    for a in annotations.into_iter().filter(|a| a.visible) {
        if !matches!(a.kind, AnnotationKind::Text { .. }) || a.text.is_empty() {
            continue;
        }
        let color = rgba8(a.style.color, a.style.opacity);
        text_glyphs(
            atlas,
            font,
            &a.text,
            a.style.font_size,
            a.position,
            color,
            &mut out,
        )?;
    }
    Ok(out)
}

/// ECS system that draws the visible annotations over `scene` on the GPU and returns the frame.
///
/// `scene` is what the frame draws without annotations: its triangles hide the annotation lines
/// and text that are behind them, because they share the depth buffer. Annotation lines and text
/// are added to `scene`, which is then rendered through `view` at `width` x `height`. Only
/// annotations shown by [`annotation_layer_system`](crate::annotation_layer_system) are drawn:
/// when its [`AnnotationState`] resource is missing, each annotation's own `visible` flag decides.
/// Glyphs are placed in `atlas`, which the caller keeps between frames.
#[allow(clippy::too_many_arguments)]
pub fn annotation_render_system(
    world: &World,
    renderer: &mut GpuRenderer,
    mut scene: Scene,
    atlas: &mut TextAtlas,
    font: &LabelFont,
    view: &ViewParams,
    width: u32,
    height: u32,
    up: DVec3,
) -> VizResult<RgbaImage> {
    let shown = visible_annotations(world);

    scene
        .lines
        .extend(annotation_scene_lines(shown.iter().copied(), up));
    let glyphs = annotation_text_glyphs(shown.iter().copied(), atlas, font)?;
    if !glyphs.is_empty() {
        scene.glyphs.extend(glyphs);
        scene.glyph_atlas = Some(render_glyph_atlas(atlas));
    }
    renderer.render(&scene, view, width, height)
}

/// Draws the visible annotations through `driver`: its [`TextPath`] decides whether the text comes
/// from `atlas` (the usual case, with the atlas made by `driver.new_atlas`) or as vector outlines.
#[allow(clippy::too_many_arguments)]
pub fn annotation_render_with_driver(
    world: &World,
    renderer: &mut GpuRenderer,
    scene: Scene,
    driver: &dyn AnnotationRenderDriver,
    atlas: &mut TextAtlas,
    font: &LabelFont,
    view: &ViewParams,
    width: u32,
    height: u32,
    up: DVec3,
) -> VizResult<RgbaImage> {
    match driver.text_path() {
        TextPath::Atlas => {
            annotation_render_system(world, renderer, scene, atlas, font, view, width, height, up)
        }
        TextPath::Vector => {
            annotation_render_vector_system(world, renderer, scene, font, view, width, height, up)
        }
    }
}

/// As [`annotation_render_system`], but the text is drawn as vector outlines
/// ([`annotation_text_triangles`]), so it needs no glyph atlas and stays sharp at any size.
#[allow(clippy::too_many_arguments)]
pub fn annotation_render_vector_system(
    world: &World,
    renderer: &mut GpuRenderer,
    mut scene: Scene,
    font: &LabelFont,
    view: &ViewParams,
    width: u32,
    height: u32,
    up: DVec3,
) -> VizResult<RgbaImage> {
    let shown = visible_annotations(world);
    scene
        .lines
        .extend(annotation_scene_lines(shown.iter().copied(), up));
    scene
        .screen_triangles
        .extend(annotation_text_triangles(shown.iter().copied(), font)?);
    renderer.render(&scene, view, width, height)
}

/// The annotations the frame shows: those in the [`AnnotationState`] visible set when it exists,
/// and otherwise those whose own `visible` flag is set.
fn visible_annotations(world: &World) -> Vec<&Annotation> {
    let state = world.resource::<AnnotationState>();
    world
        .query_1::<Annotation>()
        .into_iter()
        .map(|(_, a)| a)
        .filter(|a| match state {
            Some(s) => s.visible.contains(&a.id),
            None => a.visible,
        })
        .collect()
}

/// The atlas as the render crate's coverage image. Set it as `Scene::glyph_atlas` along with the
/// glyphs that read it.
pub fn render_glyph_atlas(atlas: &TextAtlas) -> GlyphAtlas {
    GlyphAtlas {
        width: atlas.width(),
        height: atlas.height(),
        coverage: atlas.coverage().to_vec(),
        distance_field: atlas.mode() == GlyphMode::DistanceField,
    }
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
    use crate::atlas::TextAtlas;
    use crate::components::{AnnotationId, AnnotationKind, AnnotationStyle};
    use crate::label::LabelFont;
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
        let view_proj =
            tpt_nova_viz_core::compat::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e4)
                * tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::ZERO, DVec3::Y);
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
    fn text_is_drawn_on_the_gpu_and_hidden_by_a_wall() {
        let Some(mut renderer) = gpu_for_test("annotation text") else {
            return;
        };
        let view = perspective_view();
        let font = LabelFont::bundled().unwrap();
        let mut atlas = TextAtlas::new(256, 256);
        let red = [255, 0, 0, 255];
        let mut glyphs = Vec::new();
        text_glyphs(&mut atlas, &font, "Hi", 24.0, DVec3::ZERO, red, &mut glyphs).unwrap();
        assert!(!glyphs.is_empty());
        let mut scene = Scene {
            background: [0, 0, 0, 255],
            glyphs,
            glyph_atlas: Some(render_glyph_atlas(&atlas)),
            ..Default::default()
        };
        let target = renderer.create_render_target(128, 128).unwrap();
        // Red text blends over black, so its pixels have red and no green. The grey wall has
        // equal channels, so it does not count.
        let red_text = |img: &tpt_nova_viz_core::RgbaImage| {
            img.pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 0 && p[1] == 0 && p[2] == 0)
                .count()
        };

        renderer.render_into(&target, &scene, &[], &view);
        let shown = red_text(&renderer.read_target(&target).unwrap());
        assert!(shown > 0, "the text was not drawn");

        // A wall at z = 5 lies between the eye (z = 10) and the anchor at the origin.
        let grey = [90, 90, 90, 255];
        for corners in [
            [
                DVec3::new(-50.0, -50.0, 5.0),
                DVec3::new(50.0, -50.0, 5.0),
                DVec3::new(50.0, 50.0, 5.0),
            ],
            [
                DVec3::new(-50.0, -50.0, 5.0),
                DVec3::new(50.0, 50.0, 5.0),
                DVec3::new(-50.0, 50.0, 5.0),
            ],
        ] {
            scene.triangles.push(SceneTriangle {
                corners,
                color: grey,
                metallic: 0.0,
                roughness: 1.0,
            });
        }
        renderer.render_into(&target, &scene, &[], &view);
        let hidden = red_text(&renderer.read_target(&target).unwrap());
        assert_eq!(hidden, 0, "the wall did not hide the text");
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
