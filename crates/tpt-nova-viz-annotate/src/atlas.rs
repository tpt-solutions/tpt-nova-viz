// SPDX-License-Identifier: MIT OR Apache-2.0
//! A packed atlas of glyph coverage, or of distance fields, for drawing text on the GPU.
//!
//! Each glyph is rasterised once at a pixel size and copied into a shelf of the atlas. Glyphs
//! are never moved or evicted, so a glyph placed for one frame stays valid for the next. When
//! the atlas has no room left, new glyphs fail rather than replacing existing ones.
use crate::label::{rasterize, LabelFont};
use crate::sdf::{distance_field, SPREAD};
use std::collections::HashMap;
use tpt_nova_viz_core::{VizError, VizResult};

/// Empty texels left between glyphs, so neighbours never bleed into one another.
const PAD: u32 = 1;

/// Where a glyph's bitmap is in the atlas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtlasGlyph {
    /// Top-left texel.
    pub x: u32,
    pub y: u32,
    /// Size in texels. Glyphs with no ink, such as spaces, have zero size.
    pub width: u32,
    pub height: u32,
}

/// What a glyph's texels hold: its coverage, or a signed distance field for smooth scaling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GlyphMode {
    #[default]
    Coverage,
    DistanceField,
}

/// A shelf-packed atlas of glyph coverage (or distance fields) at pixel sizes.
#[derive(Debug, Clone)]
pub struct TextAtlas {
    width: u32,
    height: u32,
    mode: GlyphMode,
    coverage: Vec<u8>,
    glyphs: HashMap<(char, u32), AtlasGlyph>,
    /// Where the next glyph on the current shelf starts.
    cursor: (u32, u32),
    /// Tallest glyph on the current shelf.
    shelf_height: u32,
}

impl TextAtlas {
    /// An empty coverage atlas of `width` by `height` texels.
    pub fn new(width: u32, height: u32) -> Self {
        Self::with_mode(width, height, GlyphMode::Coverage)
    }

    /// An empty atlas of `width` by `height` texels that stores glyphs in `mode`.
    pub fn with_mode(width: u32, height: u32, mode: GlyphMode) -> Self {
        Self {
            width,
            height,
            mode,
            coverage: vec![0; width as usize * height as usize],
            glyphs: HashMap::new(),
            cursor: (0, 0),
            shelf_height: 0,
        }
    }

    /// Width in texels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in texels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// What the glyphs hold.
    pub fn mode(&self) -> GlyphMode {
        self.mode
    }

    /// Coverage, or distance field, one byte per texel, row by row.
    pub fn coverage(&self) -> &[u8] {
        &self.coverage
    }

    /// Number of distinct glyphs placed.
    pub fn len(&self) -> usize {
        self.glyphs.len()
    }

    /// Whether no glyph is placed.
    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    /// The place of `ch` at `px` pixels per em. Rasterises and places it on first use. Fails when
    /// the glyph does not fit in the remaining space.
    pub fn glyph(&mut self, font: &LabelFont, ch: char, px: f32) -> VizResult<AtlasGlyph> {
        let key = (ch, px.to_bits());
        if let Some(&g) = self.glyphs.get(&key) {
            return Ok(g);
        }
        let label = rasterize(font, &ch.to_string(), px)?;
        let (w, h) = (label.width, label.height);
        let inked = label.coverage.iter().any(|&c| c > 0);
        if !inked {
            // No ink, such as a space: nothing to store, and the caller skips it.
            let empty = AtlasGlyph {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            };
            self.glyphs.insert(key, empty);
            return Ok(empty);
        }
        if w > self.width || h > self.height {
            return Err(VizError::Format(format!(
                "glyph {ch:?} at {px} px is larger than the atlas"
            )));
        }

        let (mut x, mut y) = self.cursor;
        if x + w > self.width {
            // Start a new shelf below the current one.
            y += self.shelf_height + PAD;
            x = 0;
            self.shelf_height = 0;
        }
        if y + h > self.height {
            return Err(VizError::Format("glyph atlas is full".into()));
        }
        let texels = match self.mode {
            GlyphMode::Coverage => label.coverage,
            GlyphMode::DistanceField => {
                distance_field(&label.coverage, w as usize, h as usize, SPREAD)
            }
        };
        for row in 0..h {
            let src = (row * w) as usize;
            let dst = ((y + row) * self.width + x) as usize;
            self.coverage[dst..dst + w as usize].copy_from_slice(&texels[src..src + w as usize]);
        }
        self.cursor = (x + w + PAD, y);
        self.shelf_height = self.shelf_height.max(h);
        let placed = AtlasGlyph {
            x,
            y,
            width: w,
            height: h,
        };
        self.glyphs.insert(key, placed);
        Ok(placed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font() -> LabelFont {
        LabelFont::bundled().expect("bundled font loads")
    }

    fn overlaps(a: AtlasGlyph, b: AtlasGlyph) -> bool {
        a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
    }

    #[test]
    fn repeated_glyphs_are_placed_once() {
        let f = font();
        let mut atlas = TextAtlas::new(256, 256);
        let first = atlas.glyph(&f, 'a', 16.0).unwrap();
        let again = atlas.glyph(&f, 'a', 16.0).unwrap();
        assert_eq!(first, again);
        assert_eq!(atlas.len(), 1);
        // The same character at another size is a different glyph.
        atlas.glyph(&f, 'a', 32.0).unwrap();
        assert_eq!(atlas.len(), 2);
    }

    #[test]
    fn glyphs_do_not_overlap_and_hold_their_ink() {
        let f = font();
        let mut atlas = TextAtlas::new(256, 256);
        // Each distinct character is placed once, so compare distinct characters only.
        let mut chars: Vec<char> = "Hello, world".chars().collect();
        chars.sort_unstable();
        chars.dedup();
        let placed: Vec<AtlasGlyph> = chars
            .into_iter()
            .map(|c| atlas.glyph(&f, c, 14.0).unwrap())
            .collect();
        for (i, a) in placed.iter().enumerate() {
            for b in &placed[i + 1..] {
                if a.width > 0 && b.width > 0 {
                    assert!(!overlaps(*a, *b), "{a:?} overlaps {b:?}");
                }
            }
        }
        // Each glyph's texels are non-empty, so the bitmap was copied.
        for g in placed.iter().filter(|g| g.width > 0) {
            let inked = (0..g.height).any(|row| {
                let start = ((g.y + row) * atlas.width() + g.x) as usize;
                atlas.coverage()[start..start + g.width as usize]
                    .iter()
                    .any(|&c| c > 0)
            });
            assert!(inked, "glyph {g:?} has no ink in the atlas");
        }
    }

    #[test]
    fn spaces_take_no_room() {
        let f = font();
        let mut atlas = TextAtlas::new(64, 64);
        let space = atlas.glyph(&f, ' ', 14.0).unwrap();
        assert_eq!((space.width, space.height), (0, 0));
    }

    #[test]
    fn a_full_atlas_refuses_new_glyphs_and_keeps_old_ones() {
        let f = font();
        let mut atlas = TextAtlas::new(40, 40);
        let kept = atlas.glyph(&f, 'M', 30.0).unwrap();
        let mut refused = false;
        for c in "WMWMWMWMWMWM".chars() {
            if atlas.glyph(&f, c, 30.0).is_err() {
                refused = true;
                break;
            }
        }
        assert!(refused, "a 40 by 40 atlas should fill");
        assert_eq!(atlas.glyph(&f, 'M', 30.0).unwrap(), kept);
    }

    #[test]
    fn a_glyph_larger_than_the_atlas_is_rejected() {
        let f = font();
        let mut atlas = TextAtlas::new(8, 8);
        assert!(atlas.glyph(&f, 'W', 64.0).is_err());
    }
}
