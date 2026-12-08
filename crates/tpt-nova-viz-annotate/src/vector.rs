// SPDX-License-Identifier: MIT OR Apache-2.0
//! Vector label text: the outline of each glyph is flattened and filled with the nonzero rule, so
//! counters (the hole of an `O`) come out of the area, and overlapping contours (a variable font's
//! `H` is three of them) are not counted twice. The triangles are in the same pixel space as
//! [`rasterize`](crate::rasterize), so text can be drawn at any size without a glyph atlas.
use crate::label::{outline_text, LabelFont};
use lyon_tessellation::geom::point;
use lyon_tessellation::math::Point;
use lyon_tessellation::path::Path;
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers,
};
use tpt_nova_viz_core::{DVec2, VizError, VizResult};
use zeno::{Command, Point as ZPoint};

/// Straight segments that each quadratic or cubic curve is cut into.
const CURVE_STEPS: usize = 8;

/// Points closer than this are the same point.
const SAME: f64 = 1e-9;

/// A line of text as triangles, in pixels with y down, from the top-left corner of the line.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VectorText {
    /// Vertices of the triangles.
    pub points: Vec<DVec2>,
    /// Triangles as indices into `points`, each counter-clockwise in the stored coordinates.
    pub triangles: Vec<[usize; 3]>,
    /// Width of the line in pixels, as [`rasterize`](crate::rasterize) reports it.
    pub width: u32,
}

impl VectorText {
    /// Total area of the triangles, in square pixels.
    pub fn area(&self) -> f64 {
        self.triangles
            .iter()
            .map(|t| {
                let (a, b, c) = (self.points[t[0]], self.points[t[1]], self.points[t[2]]);
                cross2(b - a, c - a) / 2.0
            })
            .sum()
    }
}

/// Triangulates `text` at `px` pixels per em. Empty text gives no triangles. The layout is the
/// same as [`rasterize`](crate::rasterize), so the triangles cover the same ink.
pub fn vector_text(font: &LabelFont, text: &str, px: f32) -> VizResult<VectorText> {
    let outline = outline_text(font, text, px)?;
    let contours = flatten(&outline.cmds);
    if contours.is_empty() {
        return Ok(VectorText::default());
    }

    let mut builder = Path::builder();
    for contour in &contours {
        let first = contour[0];
        builder.begin(point(first.x as f32, first.y as f32));
        for p in &contour[1..] {
            builder.line_to(point(p.x as f32, p.y as f32));
        }
        builder.end(true);
    }
    let path = builder.build();

    let mut geometry: VertexBuffers<Point, u32> = VertexBuffers::new();
    FillTessellator::new()
        .tessellate_path(
            &path,
            // Nonzero, so overlapping contours are filled once. Lyon's default is even-odd.
            &FillOptions::default().with_fill_rule(FillRule::NonZero),
            &mut BuffersBuilder::new(&mut geometry, |v: FillVertex| v.position()),
        )
        .map_err(|e| VizError::Format(format!("glyph fill: {e:?}")))?;

    let points: Vec<DVec2> = geometry
        .vertices
        .iter()
        .map(|p| DVec2::new(p.x as f64, p.y as f64))
        .collect();
    let triangles = geometry
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| {
            let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
            // Turn each triangle counter-clockwise in the stored coordinates.
            if cross2(points[b] - points[a], points[c] - points[a]) < 0.0 {
                [a, c, b]
            } else {
                [a, b, c]
            }
        })
        .collect();
    Ok(VectorText {
        points,
        triangles,
        width: outline.width,
    })
}

fn pt(p: ZPoint) -> DVec2 {
    DVec2::new(p.x as f64, p.y as f64)
}

/// The closed contours of a path, with curves cut into straight segments. Repeated points are
/// dropped, and contours with fewer than three distinct points are left out.
fn flatten(cmds: &[Command]) -> Vec<Vec<DVec2>> {
    fn finish(cur: &mut Vec<DVec2>, out: &mut Vec<Vec<DVec2>>) {
        let mut pts: Vec<DVec2> = Vec::with_capacity(cur.len());
        for &p in cur.iter() {
            match pts.last() {
                Some(&q) if (q - p).length() <= SAME => {}
                _ => pts.push(p),
            }
        }
        while pts.len() > 1 && (pts[0] - pts[pts.len() - 1]).length() <= SAME {
            pts.pop();
        }
        if pts.len() >= 3 {
            out.push(pts);
        }
        cur.clear();
    }

    let mut out = Vec::new();
    let mut cur: Vec<DVec2> = Vec::new();
    let mut last = DVec2::ZERO;
    for cmd in cmds {
        match *cmd {
            Command::MoveTo(p) => {
                finish(&mut cur, &mut out);
                last = pt(p);
                cur.push(last);
            }
            Command::LineTo(p) => {
                last = pt(p);
                cur.push(last);
            }
            Command::QuadTo(c, p) => {
                let (c, p) = (pt(c), pt(p));
                for k in 1..=CURVE_STEPS {
                    let t = k as f64 / CURVE_STEPS as f64;
                    let u = 1.0 - t;
                    cur.push(u * u * last + 2.0 * u * t * c + t * t * p);
                }
                last = p;
            }
            Command::CurveTo(c0, c1, p) => {
                let (c0, c1, p) = (pt(c0), pt(c1), pt(p));
                for k in 1..=CURVE_STEPS {
                    let t = k as f64 / CURVE_STEPS as f64;
                    let u = 1.0 - t;
                    cur.push(
                        u * u * u * last
                            + 3.0 * u * u * t * c0
                            + 3.0 * u * t * t * c1
                            + t * t * t * p,
                    );
                }
                last = p;
            }
            Command::Close => finish(&mut cur, &mut out),
        }
    }
    finish(&mut cur, &mut out);
    out
}

fn cross2(a: DVec2, b: DVec2) -> f64 {
    a.x * b.y - a.y * b.x
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::label::rasterize;

    fn font() -> LabelFont {
        LabelFont::bundled().unwrap()
    }

    /// The ink of a rasterised line, in square pixels (each coverage byte is 0 to 255).
    fn ink_area(text: &str, px: f32) -> f64 {
        let label = rasterize(&font(), text, px).unwrap();
        label.coverage.iter().map(|&c| c as f64 / 255.0).sum()
    }

    #[test]
    fn triangles_cover_the_same_ink_as_the_rasterised_text() {
        // "O" has a counter, which must come out of the area as it does in the ink. "H" is three
        // overlapping contours, which must not be counted twice.
        for text in ["O", "H", "Hello", "e", "Wa", "&8g"] {
            let vector = vector_text(&font(), text, 64.0).unwrap();
            let ink = ink_area(text, 64.0);
            let area = vector.area();
            assert!(
                (area - ink).abs() / ink < 0.03,
                "{text}: triangles {area} vs ink {ink}"
            );
        }
    }

    #[test]
    fn every_triangle_is_counter_clockwise() {
        let vector = vector_text(&font(), "Oe&8g", 40.0).unwrap();
        assert!(!vector.triangles.is_empty());
        for t in &vector.triangles {
            let (a, b, c) = (
                vector.points[t[0]],
                vector.points[t[1]],
                vector.points[t[2]],
            );
            assert!(cross2(b - a, c - a) >= 0.0, "{t:?}");
        }
    }

    #[test]
    fn empty_text_has_no_triangles_and_bad_sizes_are_rejected() {
        assert!(vector_text(&font(), "", 20.0).unwrap().triangles.is_empty());
        assert!(vector_text(&font(), "a", 0.0).is_err());
    }
}
