// SPDX-License-Identifier: MIT OR Apache-2.0
//! Chooses how glyphs are stored for the GPU: as coverage, or as signed distance fields.
//!
//! Like [`AnnotationLayoutDriver`](crate::AnnotationLayoutDriver), this is a trait, not a
//! registered `Driver`: the choice is made when an atlas is created, and no per-frame work
//! depends on it. A coverage atlas is exact at the size it was rasterised. A distance-field atlas
//! keeps its edges smooth when a glyph is drawn larger or smaller than that size.
use crate::atlas::{GlyphMode, TextAtlas};

/// Decides how glyphs are stored in a text atlas.
pub trait AnnotationRenderDriver: Send + Sync {
    /// Name used in logs and in the docs.
    fn name(&self) -> &'static str;

    /// What each glyph's texels hold.
    fn glyph_mode(&self) -> GlyphMode;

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
