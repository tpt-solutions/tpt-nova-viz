// SPDX-License-Identifier: MIT OR Apache-2.0
//! Signed distance fields for glyph bitmaps.
//!
//! A distance field stores, at each texel, how far the texel is from the glyph's edge. Drawing
//! thresholds it with a smooth edge, so a glyph drawn at another size keeps a clean outline. The
//! field is remapped to bytes: 128 lies on the edge, values above it are inside, and the field
//! reaches 0 or 255 at `spread` texels from the edge.

/// Texels over which the field ramps from the edge to fully inside or outside.
pub const SPREAD: usize = 4;

/// Computes the distance field of a coverage bitmap, one byte per texel, row by row.
///
/// A texel is inside when its coverage is at least 128. Its distance is taken to the nearest
/// texel of the other state, searched within `spread` texels, and sits half a texel inside the
/// edge between the two. A texel with no opposite texel within reach is fully inside or outside.
pub fn distance_field(coverage: &[u8], width: usize, height: usize, spread: usize) -> Vec<u8> {
    let mut out = vec![0u8; width * height];
    let reach = spread as isize;
    let spread_f = spread.max(1) as f32;
    for y in 0..height {
        for x in 0..width {
            let inside = coverage[y * width + x] >= 128;
            let mut best = f32::INFINITY;
            for dy in -reach..=reach {
                let ny = y as isize + dy;
                if ny < 0 || ny >= height as isize {
                    continue;
                }
                for dx in -reach..=reach {
                    let nx = x as isize + dx;
                    if nx < 0 || nx >= width as isize {
                        continue;
                    }
                    let other = coverage[ny as usize * width + nx as usize] >= 128;
                    if other != inside {
                        let d2 = (dx * dx + dy * dy) as f32;
                        best = best.min(d2);
                    }
                }
            }
            // Signed distance to the edge, in texels: positive inside, negative outside.
            let signed = if best.is_finite() {
                let d = best.sqrt() - 0.5;
                if inside {
                    d
                } else {
                    -d
                }
            } else if inside {
                spread_f
            } else {
                -spread_f
            };
            let v = 0.5 + 0.5 * signed / spread_f;
            out[y * width + x] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 16 by 16 bitmap with a solid 12 by 12 square from (2, 2) to (14, 14). Its middle is
    /// more than the spread from every edge, so the field saturates there.
    fn square() -> Vec<u8> {
        let mut c = vec![0u8; 256];
        for y in 2..14 {
            for x in 2..14 {
                c[y * 16 + x] = 255;
            }
        }
        c
    }

    #[test]
    fn field_is_high_inside_low_outside_and_crosses_half_on_the_edge() {
        let field = distance_field(&square(), 16, 16, SPREAD);
        assert_eq!(field[8 * 16 + 8], 255, "middle is fully inside");
        assert!(field[0] < 64, "the corner is outside");
        // Just inside the left edge is above the midpoint, just outside is below it.
        assert!(field[8 * 16 + 2] > 128);
        assert!(field[8 * 16 + 1] < 128);
    }

    #[test]
    fn field_falls_monotonically_walking_outward_from_the_edge() {
        let field = distance_field(&square(), 16, 16, SPREAD);
        // Row 8, from the left edge outward: x = 2, 1, 0.
        let row: Vec<u8> = (0..3).rev().map(|x| field[8 * 16 + x]).collect();
        assert!(row.windows(2).all(|w| w[0] >= w[1]), "row {row:?}");
    }

    #[test]
    fn empty_and_full_bitmaps_have_no_edge() {
        assert!(distance_field(&[0u8; 16], 4, 4, SPREAD)
            .iter()
            .all(|&v| v == 0));
        assert!(distance_field(&[255u8; 16], 4, 4, SPREAD)
            .iter()
            .all(|&v| v == 255));
    }
}
