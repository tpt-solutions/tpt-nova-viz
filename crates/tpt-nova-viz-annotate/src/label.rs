// SPDX-License-Identifier: MIT OR Apache-2.0
//! Text labels: rasterised with a bundled font and drawn screen-aligned (billboarded) above a
//! projected 3D anchor.
//!
//! The font is Roboto under the SIL Open Font License (see `assets/`). Labels are drawn on the
//! CPU over a finished image. They ignore depth, so they are not hidden by geometry. That is
//! the depth-tested item still open in TODO.
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use std::borrow::Cow;
use std::collections::HashMap;
use tpt_nova_viz_core::{
    project_to_pixels, DMat4, DVec2, DVec3, OcclusionMap, RgbaImage, VizError, VizResult,
};
use zeno::{Command, Mask, Point as ZPoint};

static BUNDLED: &[u8] = include_bytes!("../assets/Roboto-Variable.ttf");

/// Gap in pixels between a label's bottom edge and its anchor.
pub(crate) const ANCHOR_GAP_PX: f64 = 4.0;

/// A font for labels. Outlines come from `skrifa`, which is maintained; coverage is rasterised
/// with `zeno`.
pub struct LabelFont {
    data: Cow<'static, [u8]>,
}

impl LabelFont {
    /// The bundled Roboto font.
    pub fn bundled() -> VizResult<Self> {
        Self::from_cow(Cow::Borrowed(BUNDLED))
    }

    /// A font from TrueType or OpenType bytes.
    pub fn from_bytes(bytes: &[u8]) -> VizResult<Self> {
        Self::from_cow(Cow::Owned(bytes.to_vec()))
    }

    fn from_cow(data: Cow<'static, [u8]>) -> VizResult<Self> {
        FontRef::new(&data).map_err(|e| VizError::Format(format!("font: {e}")))?;
        Ok(Self { data })
    }

    fn font(&self) -> FontRef<'_> {
        // Validated in `from_cow`, so this parse cannot fail.
        FontRef::new(&self.data).expect("font bytes were validated on construction")
    }
}

/// Collects a glyph outline as path commands in pixel space, y down, origin at the top left of
/// the label. `x` is the pen position of the glyph and `base` the baseline's distance from the
/// top.
struct PathPen {
    cmds: Vec<Command>,
    x: f32,
    base: f32,
}

impl PathPen {
    fn at(&self, x: f32, y: f32) -> ZPoint {
        ZPoint::new(self.x + x, self.base - y)
    }
}

impl OutlinePen for PathPen {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.at(x, y);
        self.cmds.push(Command::MoveTo(p));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.at(x, y);
        self.cmds.push(Command::LineTo(p));
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let (c, p) = (self.at(cx0, cy0), self.at(x, y));
        self.cmds.push(Command::QuadTo(c, p));
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let (c0, c1, p) = (self.at(cx0, cy0), self.at(cx1, cy1), self.at(x, y));
        self.cmds.push(Command::CurveTo(c0, c1, p));
    }
    fn close(&mut self) {
        self.cmds.push(Command::Close);
    }
}

/// A rasterised label: a coverage mask (0 = no ink, 255 = full ink), row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub width: u32,
    pub height: u32,
    pub coverage: Vec<u8>,
}

/// The outline of a line of text, in pixels with y down, before rasterising.
pub(crate) struct Outline {
    pub(crate) cmds: Vec<Command>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// Lays out `text` at `px` pixels per em as path commands, one run of glyphs left to right on one
/// baseline. Empty text gives an empty outline.
pub(crate) fn outline_text(font: &LabelFont, text: &str, px: f32) -> VizResult<Outline> {
    if !(px.is_finite() && px > 0.0) {
        return Err(VizError::InvalidArgument(
            "label size must be positive".into(),
        ));
    }
    if text.is_empty() {
        return Ok(Outline {
            cmds: Vec::new(),
            width: 0,
            height: 0,
        });
    }
    let f = font.font();
    let size = Size::new(px);
    let metrics = f.metrics(size, LocationRef::default());
    let advances = f.glyph_metrics(size, LocationRef::default());
    let charmap = f.charmap();
    let outlines = f.outline_glyphs();

    let base = metrics.ascent.ceil().max(0.0);
    let height = (metrics.ascent - metrics.descent).ceil().max(0.0) as u32;
    let mut pen = PathPen {
        cmds: Vec::new(),
        x: 0.0,
        base,
    };
    let mut cursor = 0.0f32;
    for ch in text.chars() {
        let gid = charmap.map(ch).unwrap_or(GlyphId::NOTDEF);
        if let Some(glyph) = outlines.get(gid) {
            pen.x = cursor;
            glyph
                .draw(
                    DrawSettings::unhinted(size, LocationRef::default()),
                    &mut pen,
                )
                .map_err(|e| VizError::Format(format!("glyph outline: {e}")))?;
        }
        cursor += advances.advance_width(gid).unwrap_or(0.0);
    }
    Ok(Outline {
        cmds: pen.cmds,
        width: cursor.ceil().max(0.0) as u32,
        height,
    })
}

/// Rasterises `text` at `px` pixels per em, with glyphs laid out left to right on one baseline.
/// Kerning is not applied. Empty text gives an empty label.
pub fn rasterize(font: &LabelFont, text: &str, px: f32) -> VizResult<Label> {
    let outline = outline_text(font, text, px)?;
    let (width, height) = (outline.width, outline.height);
    let mut coverage = vec![0u8; (width * height) as usize];
    if !outline.cmds.is_empty() && width > 0 && height > 0 {
        let (buf, _) = Mask::new(&outline.cmds[..]).size(width, height).render();
        if buf.len() != coverage.len() {
            return Err(VizError::Format(
                "rasteriser returned an unexpected size".into(),
            ));
        }
        coverage = buf;
    }
    Ok(Label {
        width,
        height,
        coverage,
    })
}

/// Height in pixels of a label line at `px`, as [`rasterize`] computes it.
#[cfg(feature = "render")]
pub(crate) fn line_height_px(font: &LabelFont, px: f32) -> VizResult<u32> {
    if !(px.is_finite() && px > 0.0) {
        return Err(VizError::InvalidArgument(
            "label size must be positive".into(),
        ));
    }
    let metrics = font.font().metrics(Size::new(px), LocationRef::default());
    Ok((metrics.ascent - metrics.descent).ceil().max(0.0) as u32)
}

/// Advance of `ch` in pixels at `px`, as [`rasterize`] lays it out.
#[cfg(feature = "render")]
pub(crate) fn advance_px(font: &LabelFont, ch: char, px: f32) -> f32 {
    let f = font.font();
    let gid = f.charmap().map(ch).unwrap_or(GlyphId::NOTDEF);
    f.glyph_metrics(Size::new(px), LocationRef::default())
        .advance_width(gid)
        .unwrap_or(0.0)
}

/// Remembers rasterised labels by text and size, so text that repeats between frames, such as a
/// measurement value, is rasterised once. When the cache is full it is cleared, which keeps the
/// code simple and the memory bounded.
#[derive(Debug, Default)]
pub struct LabelCache {
    entries: HashMap<(String, u32), Label>,
    capacity: usize,
}

impl LabelCache {
    /// A cache that holds at most `capacity` labels (at least one).
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            capacity: capacity.max(1),
        }
    }

    /// The label for `text` at `px`, rasterised on the first request.
    pub fn get_or_rasterize(&mut self, font: &LabelFont, text: &str, px: f32) -> VizResult<&Label> {
        let key = (text.to_owned(), px.to_bits());
        if !self.entries.contains_key(&key) {
            let label = rasterize(font, text, px)?;
            if self.entries.len() >= self.capacity {
                self.entries.clear();
            }
            self.entries.insert(key.clone(), label);
        }
        Ok(&self.entries[&key])
    }

    /// Number of cached labels.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no labels are cached.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Blends `label` into `img` with its top-left corner at `at` (pixels, y down). Parts outside
/// the image are skipped.
pub fn draw_label(img: &mut RgbaImage, label: &Label, at: DVec2, rgba: [u8; 4]) {
    let ox = at.x.round() as i64;
    let oy = at.y.round() as i64;
    for y in 0..label.height {
        for x in 0..label.width {
            let c = label.coverage[(y * label.width + x) as usize];
            if c == 0 {
                continue;
            }
            let px = ox + i64::from(x);
            let py = oy + i64::from(y);
            if px < 0 || py < 0 || px >= i64::from(img.width) || py >= i64::from(img.height) {
                continue;
            }
            let a = f32::from(c) / 255.0 * f32::from(rgba[3]) / 255.0;
            let dst = img.get(px as u32, py as u32);
            let mix = |s: u8, d: u8| (f32::from(s) * a + f32::from(d) * (1.0 - a)).round() as u8;
            img.set(
                px as u32,
                py as u32,
                [
                    mix(rgba[0], dst[0]),
                    mix(rgba[1], dst[1]),
                    mix(rgba[2], dst[2]),
                    255,
                ],
            );
        }
    }
}

/// Draws `label` centred above the world point `anchor`, so it stays readable from any view.
/// Returns `false`, and draws nothing, when the anchor is behind the camera or the label would
/// fall entirely outside the image.
pub fn draw_label_at(
    img: &mut RgbaImage,
    view_proj: DMat4,
    anchor: DVec3,
    label: &Label,
    rgba: [u8; 4],
) -> bool {
    let Some(p) = project_to_pixels(view_proj, anchor, img.width, img.height) else {
        return false;
    };
    let at = DVec2::new(
        p.x - f64::from(label.width) / 2.0,
        p.y - f64::from(label.height) - ANCHOR_GAP_PX,
    );
    let (w, h) = (f64::from(img.width), f64::from(img.height));
    let (lw, lh) = (f64::from(label.width), f64::from(label.height));
    if at.x + lw < 0.0 || at.y + lh < 0.0 || at.x >= w || at.y >= h {
        return false;
    }
    draw_label(img, label, at, rgba);
    true
}

/// Like [`draw_label_at`], but draws nothing when the anchor is behind solid geometry in
/// `occluders`. The test is conservative: a label is hidden only when it is certainly behind a
/// nearer surface. `occluders` must be built from the same `view_proj`.
pub fn draw_label_at_depth(
    img: &mut RgbaImage,
    view_proj: DMat4,
    anchor: DVec3,
    label: &Label,
    rgba: [u8; 4],
    occluders: &OcclusionMap,
) -> bool {
    if occluders.hides_point(anchor) {
        return false;
    }
    draw_label_at(img, view_proj, anchor, label, rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font() -> LabelFont {
        LabelFont::bundled().expect("bundled font loads")
    }

    fn ink(label: &Label) -> usize {
        label.coverage.iter().filter(|&&c| c > 0).count()
    }

    fn blank(w: u32, h: u32) -> RgbaImage {
        RgbaImage {
            width: w,
            height: h,
            pixels: vec![0; (w * h * 4) as usize],
        }
    }

    #[test]
    fn bundled_font_rasterises_text() {
        let f = font();
        let l = rasterize(&f, "Hi", 24.0).unwrap();
        assert!(l.width > 0 && l.height > 0);
        assert!(ink(&l) > 50, "too little ink: {}", ink(&l));
        assert_eq!(l.coverage.len(), (l.width * l.height) as usize);
    }

    #[test]
    fn longer_text_is_wider_and_empty_text_is_empty() {
        let f = font();
        let short = rasterize(&f, "ab", 20.0).unwrap();
        let long = rasterize(&f, "abcdefgh", 20.0).unwrap();
        assert!(long.width > short.width);
        let none = rasterize(&f, "", 20.0).unwrap();
        assert_eq!((none.width, none.height), (0, 0));
    }

    #[test]
    fn bad_inputs_are_rejected() {
        assert!(LabelFont::from_bytes(b"not a font").is_err());
        assert!(rasterize(&font(), "x", 0.0).is_err());
        assert!(rasterize(&font(), "x", f32::NAN).is_err());
    }

    #[test]
    fn label_is_drawn_in_its_colour_and_clipped_to_the_image() {
        let f = font();
        let l = rasterize(&f, "Mm", 20.0).unwrap();
        let mut img = blank(60, 40);
        draw_label(&mut img, &l, DVec2::new(10.0, 5.0), [255, 255, 0, 255]);
        let lit: Vec<[u8; 4]> = img
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .filter(|p| *p != [0, 0, 0, 0])
            .collect();
        assert!(!lit.is_empty());
        assert!(
            lit.iter().all(|p| p[0] == p[1] && p[2] == 0),
            "colour must be yellow"
        );
        // Clipping: placing the label off the edge must not panic and must draw less.
        let mut edge = blank(60, 40);
        draw_label(
            &mut edge,
            &l,
            DVec2::new(-30.0, -10.0),
            [255, 255, 255, 255],
        );
        assert!(edge.pixels.iter().any(|&v| v > 0));
    }

    #[test]
    fn anchor_is_projected_and_the_label_stays_upright_above_it() {
        let f = font();
        let l = rasterize(&f, "Tag", 16.0).unwrap();
        // Camera at +Z looking at the origin; the anchor is at the centre of the view.
        let view_proj = tpt_nova_viz_core::compat::perspective_rh_gl(1.0, 1.0, 0.1, 100.0)
            * tpt_nova_viz_core::compat::look_at_rh(
                DVec3::new(0.0, 0.0, 5.0),
                DVec3::ZERO,
                DVec3::Y,
            );
        let mut img = blank(100, 100);
        assert!(draw_label_at(
            &mut img,
            view_proj,
            DVec3::ZERO,
            &l,
            [255, 255, 255, 255]
        ));
        // Every drawn pixel sits above the anchor's pixel row (y = 50).
        let mut lowest = 0;
        for y in 0..100u32 {
            for x in 0..100u32 {
                if img.get(x, y)[3] > 0 {
                    lowest = lowest.max(y);
                }
            }
        }
        assert!(lowest < 50, "label reaches row {lowest}, below the anchor");
    }

    #[test]
    fn anchors_behind_the_camera_draw_nothing() {
        let f = font();
        let l = rasterize(&f, "x", 16.0).unwrap();
        let view_proj = tpt_nova_viz_core::compat::perspective_rh_gl(1.0, 1.0, 0.1, 100.0)
            * tpt_nova_viz_core::compat::look_at_rh(
                DVec3::new(0.0, 0.0, 5.0),
                DVec3::ZERO,
                DVec3::Y,
            );
        let mut img = blank(50, 50);
        assert!(!draw_label_at(
            &mut img,
            view_proj,
            DVec3::new(0.0, 0.0, 50.0),
            &l,
            [255; 4]
        ));
        assert!(img.pixels.iter().all(|&v| v == 0));
    }
    #[test]
    fn a_label_behind_a_wall_is_not_drawn_and_one_in_front_is_drawn() {
        let f = font();
        let l = rasterize(&f, "Tag", 16.0).unwrap();
        let eye = DVec3::new(0.0, 0.0, 5.0);
        let view_proj = tpt_nova_viz_core::compat::perspective_rh_gl(1.0, 1.0, 0.1, 100.0)
            * tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::ZERO, DVec3::Y);
        let view = tpt_nova_viz_core::ViewParams {
            eye,
            view_proj,
            fov_y: 1.0,
            viewport_height_px: 100.0,
        };
        // A wall at z = 2, between the eye (z = 5) and the origin, covering the view.
        let wall = |z: f64| {
            let (a, b, c, d) = (
                DVec3::new(-50.0, -50.0, z),
                DVec3::new(50.0, -50.0, z),
                DVec3::new(50.0, 50.0, z),
                DVec3::new(-50.0, 50.0, z),
            );
            vec![[a, b, c], [a, c, d]]
        };
        let front = OcclusionMap::build(&wall(2.0), &view, 32);
        let mut img = blank(100, 100);
        // Anchors off the wall's diagonal seam. The anchor at z = -1 is behind the wall.
        assert!(!draw_label_at_depth(
            &mut img,
            view_proj,
            DVec3::new(1.0, -0.5, -1.0),
            &l,
            [255; 4],
            &front
        ));
        assert!(img.pixels.iter().all(|&v| v == 0));
        // An anchor in front of the wall (z = 3) is drawn.
        assert!(draw_label_at_depth(
            &mut img,
            view_proj,
            DVec3::new(1.0, -0.5, 3.0),
            &l,
            [255; 4],
            &front
        ));
    }

    #[test]
    fn label_cache_rasterises_each_text_once_and_stays_bounded() {
        let f = font();
        let mut cache = LabelCache::new(2);
        assert!(cache.is_empty());
        let first = cache.get_or_rasterize(&f, "12.3 m", 16.0).unwrap().clone();
        let again = cache.get_or_rasterize(&f, "12.3 m", 16.0).unwrap().clone();
        assert_eq!(first, again);
        assert_eq!(cache.len(), 1);
        assert_eq!(first, rasterize(&f, "12.3 m", 16.0).unwrap());
        // A different size is a different entry.
        cache.get_or_rasterize(&f, "12.3 m", 24.0).unwrap();
        assert_eq!(cache.len(), 2);
        // Past capacity the cache clears, so it never holds more than `capacity`.
        cache.get_or_rasterize(&f, "other", 16.0).unwrap();
        assert_eq!(cache.len(), 1);
        assert!(cache.get_or_rasterize(&f, "x", 0.0).is_err());
    }
}
