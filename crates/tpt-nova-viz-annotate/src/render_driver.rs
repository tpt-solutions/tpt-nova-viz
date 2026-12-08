// SPDX-License-Identifier: MIT OR Apache-2.0
//! Chooses how glyphs are stored for the GPU: as coverage, or as signed distance fields.
//!
//! Like [`AnnotationLayoutDriver`](crate::AnnotationLayoutDriver), this is a trait, not a
//! registered `Driver`: the choice is made when an atlas is created, and no per-frame work
//! depends on it. A coverage atlas is exact at the size it was rasterised. A distance-field atlas
//! keeps its edges smooth when a glyph is drawn larger or smaller than that size.
use crate::atlas::{GlyphMode, TextAtlas};

/// How text reaches the GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextPath {
    /// Glyphs are rasterised into an atlas and drawn as textured quads.
    Atlas,
    /// Glyph outlines are triangulated and drawn directly, at any size, with no atlas.
    Vector,
}

/// Decides how glyphs are stored in a text atlas, and whether text is drawn from an atlas at all.
pub trait AnnotationRenderDriver: Send + Sync {
    /// Name used in logs and in the docs.
    fn name(&self) -> &'static str;

    /// What each glyph's texels hold.
    fn glyph_mode(&self) -> GlyphMode;

    /// Whether text is drawn from the atlas or as vector outlines. Atlas text by default.
    fn text_path(&self) -> TextPath {
        TextPath::Atlas
    }

    /// An empty atlas of `width` by `height` texels that stores glyphs as this driver chooses.
    fn new_atlas(&self, width: u32, height: u32) -> TextAtlas {
        TextAtlas::with_mode(width, height, self.glyph_mode())
    }
}

/// Stores glyph coverage, as drawn at one texel per pixel.
#[derive(Debug, Clone, Copy, Default)]
pub struct CoverageGlyphDriver;

impl AnnotationRenderDriver for CoverageGlyphDriver {
    fn name(&self) -> &'static str {
        "annotation_glyph_coverage"
    }

    fn glyph_mode(&self) -> GlyphMode {
        GlyphMode::Coverage
    }
}

/// Stores signed distance fields, so glyphs keep smooth edges when scaled.
#[derive(Debug, Clone, Copy, Default)]
pub struct DistanceFieldGlyphDriver;

impl AnnotationRenderDriver for DistanceFieldGlyphDriver {
    fn name(&self) -> &'static str {
        "annotation_glyph_sdf"
    }

    fn glyph_mode(&self) -> GlyphMode {
        GlyphMode::DistanceField
    }
}

/// Draws text as vector outlines. Its atlas is never used, so it is left at the coverage mode.
#[derive(Debug, Clone, Copy, Default)]
pub struct VectorGlyphDriver;

impl AnnotationRenderDriver for VectorGlyphDriver {
    fn name(&self) -> &'static str {
        "annotation_glyph_vector"
    }

    fn glyph_mode(&self) -> GlyphMode {
        GlyphMode::Coverage
    }

    fn text_path(&self) -> TextPath {
        TextPath::Vector
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_vector_driver_draws_text_as_outlines() {
        assert_eq!(CoverageGlyphDriver.text_path(), TextPath::Atlas);
        assert_eq!(DistanceFieldGlyphDriver.text_path(), TextPath::Atlas);
        assert_eq!(VectorGlyphDriver.text_path(), TextPath::Vector);
        assert_eq!(VectorGlyphDriver.name(), "annotation_glyph_vector");
    }
}
