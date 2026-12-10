// SPDX-License-Identifier: MIT OR Apache-2.0
//! CPU software renderer for tpt-nova-viz.
//!
//! [`SoftRenderer`] draws a [`Scene`] of points, one-pixel lines, depth-tested triangles, screen
//! triangles and text glyphs into an [`RgbaImage`] on the CPU. It replaced the wgpu renderer
//! (removed in M7), so it has no GPU driver, no shader compiler and no unsafe code.
//!
//! Conventions (the same as the GPU renderer had, when it was tested against this one):
//! - Positions are world-space `DVec3`. Projection runs in `f64`, so large scenes keep precision.
//! - The projection in [`ViewParams`] uses GL depth (-1..1). It is remapped to 0..1, with 0 the
//!   near plane and 1 the far plane. The nearer surface wins the depth test.
//! - Points of size 1 or less are one pixel. Larger points are discs of that diameter.
//! - Triangles are two-sided and shaded with [`Shading`]. Points, lines and glyphs are never lit.
//! - Pixel values are straight alpha. Glyphs and screen triangles blend over what is drawn.

mod font;
mod frame;
mod raster;
mod raycast;
mod shade;

use tpt_nova_viz_core::{DMat4, DVec3, DVec4, RgbaImage, ViewParams, VizError, VizResult};

pub use font::{atlas_origin, basic_atlas, bitmap, GLYPHS_PER_ROW, GLYPH_SIZE};
pub use raycast::{RayView, RaycastParams};

/// A point in world space. `size` is the edge of its square in pixels; 1 draws a single pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScenePoint {
    pub position: DVec3,
    pub color: [u8; 4],
    pub size: f32,
}

/// A one-pixel line segment, in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneLine {
    pub a: DVec3,
    pub b: DVec3,
    pub color: [u8; 4],
}

/// A triangle in world space. It is shaded flat (one normal from its winding) and drawn
/// two-sided.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneTriangle {
    pub corners: [DVec3; 3],
    pub color: [u8; 4],
    /// Metallic and roughness in `0..=1`. Used when the scene's shading is [`Shading::Pbr`].
    pub metallic: f32,
    pub roughness: f32,
}

/// Everything one frame draws.
#[derive(Debug, Clone, Default)]
pub struct Scene {
    /// Clear colour, as RGBA8.
    pub background: [u8; 4],
    pub points: Vec<ScenePoint>,
    pub lines: Vec<SceneLine>,
    pub triangles: Vec<SceneTriangle>,
    /// How triangles are shaded. Points and lines are never lit.
    pub shading: Shading,
    /// Text glyphs, drawn after the geometry. Not drawn unless `glyph_atlas` is set.
    pub glyphs: Vec<ScreenGlyph>,
    /// The atlas the glyphs read.
    pub glyph_atlas: Option<GlyphAtlas>,
    /// Screen-space triangles, such as vector text. Drawn after the geometry and before the glyphs.
    pub screen_triangles: Vec<ScreenTriangle>,
}

/// Coverage for text glyphs: one byte per texel, row by row. A glyph reads the texels of its
/// bitmap, so it is drawn at one texel per pixel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlyphAtlas {
    pub width: u32,
    pub height: u32,
    /// One byte per texel, row by row. With `distance_field` set, the byte is a signed distance
    /// remapped so that 128 lies on the glyph's edge, and the glyph is drawn with a smooth edge.
    pub coverage: Vec<u8>,
    /// Whether `coverage` holds a distance field rather than coverage.
    pub distance_field: bool,
}

/// One glyph, drawn screen-aligned over a world point. It is depth-tested like the scene's
/// geometry, so it is hidden by solid triangles in front of its anchor, and it does not write
/// depth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenGlyph {
    pub anchor: DVec3,
    /// Offset from the projected anchor in pixels, with y down.
    pub offset: [f32; 2],
    /// Size in pixels. The glyph's bitmap in the atlas has the same size.
    pub size: [f32; 2],
    /// Top-left texel of the glyph's bitmap in the atlas.
    pub atlas_origin: [f32; 2],
    pub color: [u8; 4],
}

/// One triangle drawn screen-aligned over a world point, such as a piece of vector text. Its corners
/// are pixel offsets from the projected anchor (y down), so the triangle keeps its size on screen.
/// Like a glyph, it is depth-tested and does not write depth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenTriangle {
    pub anchor: DVec3,
    pub corners: [[f32; 2]; 3],
    pub color: [u8; 4],
}

/// Triangle shading.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Shading {
    /// Two-sided Lambert with a fixed light and ambient term.
    #[default]
    Lambert,
    /// Cook-Torrance GGX, the same model as the CPU `PbrModel` in `tpt-nova-viz-cad`, with a
    /// fixed directional light and no ambient term. Each triangle's `metallic` and `roughness`
    /// apply to its own surface. The triangle colour is the base colour.
    Pbr,
}

/// Draws [`Scene`]s on the CPU. It holds no state between frames.
#[derive(Debug, Clone, Copy, Default)]
pub struct SoftRenderer;

impl SoftRenderer {
    pub fn new() -> Self {
        Self
    }

    /// Draws `scene` as seen through `view` into a new `width` x `height` image.
    pub fn render(
        &self,
        scene: &Scene,
        view: &ViewParams,
        width: u32,
        height: u32,
    ) -> VizResult<RgbaImage> {
        let mut image = new_image(width, height)?;
        self.render_into(scene, view, &mut image)?;
        Ok(image)
    }

    /// Draws `scene` into `image`, replacing its pixels. The image's size sets the frame size.
    pub fn render_into(
        &self,
        scene: &Scene,
        view: &ViewParams,
        image: &mut RgbaImage,
    ) -> VizResult<()> {
        check_size(image.width, image.height)?;
        let mut frame = frame::Frame::new(image.width, image.height, scene.background);
        let m = clip_matrix(view);
        draw_geometry(&mut frame, scene, view, &m);
        for st in &scene.screen_triangles {
            draw_screen_triangle(&mut frame, st, &m);
        }
        if let Some(atlas) = &scene.glyph_atlas {
            for g in &scene.glyphs {
                draw_glyph(&mut frame, g, atlas, &m);
            }
        }
        frame.write_to(image);
        Ok(())
    }
}

/// Composites a premultiplied layer over `dst` (straight alpha) in place. This is how a volume
/// image from [`SoftRenderer::render_volume`] goes over geometry (TODO M3.5):
/// `out = src + dst * (1 - src_alpha)` in premultiplied space, then converted back to straight
/// alpha. Over an opaque `dst` the result is opaque. Both images must be the same size.
pub fn composite_premultiplied_over(dst: &mut RgbaImage, src: &RgbaImage) -> VizResult<()> {
    if (dst.width, dst.height) != (src.width, src.height) {
        return Err(VizError::InvalidArgument(format!(
            "layers differ in size: {} x {} over {} x {}",
            src.width, src.height, dst.width, dst.height
        )));
    }
    let (dst_px, _) = dst.pixels.as_chunks_mut::<4>();
    let (src_px, _) = src.pixels.as_chunks::<4>();
    for (d, s) in dst_px.iter_mut().zip(src_px) {
        let sa = s[3] as f32 / 255.0;
        let da = d[3] as f32 / 255.0;
        let out_a = sa + da * (1.0 - sa);
        if out_a <= 0.0 {
            d.copy_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        for c in 0..3 {
            let premul = s[c] as f32 / 255.0 + (d[c] as f32 / 255.0) * da * (1.0 - sa);
            d[c] = (premul / out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        d[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    Ok(())
}

/// Creates an empty RGBA image, rejecting zero sizes.
pub fn new_image(width: u32, height: u32) -> VizResult<RgbaImage> {
    check_size(width, height)?;
    Ok(RgbaImage::new(width, height))
}

fn check_size(width: u32, height: u32) -> VizResult<()> {
    if width == 0 || height == 0 {
        return Err(VizError::InvalidArgument(format!(
            "render size must be non-zero, got {width} x {height}"
        )));
    }
    Ok(())
}

/// The view-projection with depth remapped from GL (-1..1) to 0..1: `z' = 0.5 z + 0.5 w`.
fn clip_matrix(view: &ViewParams) -> DMat4 {
    let depth_fix = DMat4::from_cols(
        DVec4::X,
        DVec4::Y,
        DVec4::new(0.0, 0.0, 0.5, 0.0),
        DVec4::new(0.0, 0.0, 0.5, 1.0),
    );
    depth_fix * view.view_proj
}

fn draw_geometry(frame: &mut frame::Frame, scene: &Scene, view: &ViewParams, m: &DMat4) {
    for p in &scene.points {
        raster::draw_point(
            frame,
            m * p.position.extend(1.0),
            frame::unit(p.color),
            p.size,
        );
    }
    for l in &scene.lines {
        raster::draw_line(
            frame,
            m * l.a.extend(1.0),
            m * l.b.extend(1.0),
            frame::unit(l.color),
        );
    }
    for t in &scene.triangles {
        let normal = (t.corners[1] - t.corners[0]).cross(t.corners[2] - t.corners[0]);
        let base = frame::unit(t.color);
        let verts = t.corners.map(|c| raster::ClipVert {
            clip: m * c.extend(1.0),
            world: c,
        });
        match scene.shading {
            Shading::Lambert => {
                let shaded = shade::lambert(base, normal);
                raster::fill_triangle(frame, verts, |_| shaded);
            }
            Shading::Pbr => {
                raster::fill_triangle(frame, verts, |world| {
                    shade::pbr(base, normal, world - view.eye, t.metallic, t.roughness)
                });
            }
        }
    }
}

fn draw_screen_triangle(frame: &mut frame::Frame, st: &ScreenTriangle, m: &DMat4) {
    let Some((sx, sy, depth)) = raster::project_anchor(frame, m, st.anchor) else {
        return;
    };
    let pts = st
        .corners
        .map(|c| (sx + f64::from(c[0]), sy + f64::from(c[1])));
    let colour = frame::unit(st.color);
    raster::blend_triangle(frame, pts, depth, colour);
}

fn draw_glyph(frame: &mut frame::Frame, g: &ScreenGlyph, atlas: &GlyphAtlas, m: &DMat4) {
    if atlas.width == 0 || atlas.height == 0 {
        return;
    }
    let Some((sx, sy, depth)) = raster::project_anchor(frame, m, g.anchor) else {
        return;
    };
    raster::blend_glyph(frame, g, atlas, (sx, sy, depth));
}

#[cfg(test)]
mod composite_tests {
    use super::*;

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> RgbaImage {
        let mut img = RgbaImage::new(w, h);
        for p in img.pixels.as_chunks_mut::<4>().0.iter_mut() {
            *p = rgba;
        }
        img
    }

    #[test]
    fn premultiplied_half_red_over_opaque_white_is_pink() {
        // Premultiplied half-opaque red: colour (0.5, 0, 0) with alpha 0.5.
        let src = solid(2, 2, [128, 0, 0, 128]);
        let mut dst = solid(2, 2, [255, 255, 255, 255]);
        composite_premultiplied_over(&mut dst, &src).unwrap();
        let px = dst.get(0, 0);
        assert_eq!(px[3], 255, "opaque destination stays opaque");
        assert!((px[0] as i32 - 255).abs() <= 1, "red {}", px[0]);
        assert!((px[1] as i32 - 127).abs() <= 1, "green {}", px[1]);
        assert!((px[2] as i32 - 127).abs() <= 1, "blue {}", px[2]);
    }

    #[test]
    fn transparent_source_leaves_destination_unchanged() {
        let src = solid(2, 2, [0, 0, 0, 0]);
        let mut dst = solid(2, 2, [10, 20, 30, 255]);
        composite_premultiplied_over(&mut dst, &src).unwrap();
        assert_eq!(dst.get(1, 1), [10, 20, 30, 255]);
    }

    #[test]
    fn mismatched_sizes_are_rejected() {
        let src = solid(2, 2, [0, 0, 0, 0]);
        let mut dst = solid(3, 2, [0, 0, 0, 255]);
        assert!(composite_premultiplied_over(&mut dst, &src).is_err());
    }
}
