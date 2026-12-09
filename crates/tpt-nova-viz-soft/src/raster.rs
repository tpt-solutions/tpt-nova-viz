// SPDX-License-Identifier: MIT OR Apache-2.0
//! Rasterisation: clipping against the near and far planes, points, lines, depth-tested triangles,
//! screen-space triangles and glyphs.
//!
//! Pixel `(x, y)` is sampled at its centre `(x + 0.5, y + 0.5)`. Screen space has y down, and the
//! depth is `z / w` in `0..=1`, so the nearer surface has the smaller value.
use crate::frame::Frame;
use crate::GlyphAtlas;
use crate::ScreenGlyph;
use tpt_nova_viz_core::{DMat4, DVec3, DVec4};

/// Below this clip `w` a point is treated as being at or behind the eye.
const W_EPS: f64 = 1e-12;

/// A vertex in clip space, carrying its world position for shading. Clipping interpolates both.
#[derive(Clone, Copy)]
pub(crate) struct ClipVert {
    pub clip: DVec4,
    pub world: DVec3,
}

/// Whether a clip-space point lies inside the near and far planes and in front of the eye.
fn in_front(clip: DVec4) -> bool {
    clip.w > W_EPS && clip.z >= 0.0 && clip.w - clip.z >= 0.0
}

/// Screen position `(x, y)` in pixels and depth, for a clip-space point that is in front.
fn to_screen(frame: &Frame, clip: DVec4) -> (f64, f64, f64) {
    let ndc = clip / clip.w;
    (
        (ndc.x + 1.0) * 0.5 * frame.width as f64,
        (1.0 - ndc.y) * 0.5 * frame.height as f64,
        ndc.z,
    )
}

/// Projects a world point to screen as `(x, y, depth)`, or `None` when it is not in front of
/// the eye. Glyphs and screen triangles use it to find their anchor.
pub(crate) fn project_anchor(frame: &Frame, m: &DMat4, anchor: DVec3) -> Option<(f64, f64, f64)> {
    let clip = *m * anchor.extend(1.0);
    in_front(clip).then(|| to_screen(frame, clip))
}

/// Clips a polygon against the near plane (`z >= 0`), the far plane (`w - z >= 0`) and the
/// near-zero `w` edge, interpolating each new vertex.
fn clip_polygon(mut poly: Vec<ClipVert>) -> Vec<ClipVert> {
    let planes: [fn(DVec4) -> f64; 3] = [|c| c.z, |c| c.w - c.z, |c| c.w - W_EPS];
    for plane in planes {
        if poly.is_empty() {
            break;
        }
        let mut out = Vec::with_capacity(poly.len() + 2);
        for i in 0..poly.len() {
            let cur = poly[i];
            let next = poly[(i + 1) % poly.len()];
            let fc = plane(cur.clip);
            let fnext = plane(next.clip);
            if fc >= 0.0 {
                out.push(cur);
            }
            if (fc >= 0.0) != (fnext >= 0.0) {
                out.push(lerp_vert(cur, next, fc / (fc - fnext)));
            }
        }
        poly = out;
    }
    poly
}

fn lerp_vert(a: ClipVert, b: ClipVert, t: f64) -> ClipVert {
    ClipVert {
        clip: a.clip + (b.clip - a.clip) * t,
        world: a.world + (b.world - a.world) * t,
    }
}

/// Clips a segment to the near and far planes. `None` when nothing of it is in front.
fn clip_segment(mut a: DVec4, mut b: DVec4) -> Option<(DVec4, DVec4)> {
    let planes: [fn(DVec4) -> f64; 3] = [|c| c.z, |c| c.w - c.z, |c| c.w - W_EPS];
    for plane in planes {
        let fa = plane(a);
        let fb = plane(b);
        if fa < 0.0 && fb < 0.0 {
            return None;
        }
        if fa < 0.0 {
            a += (b - a) * (fa / (fa - fb));
        } else if fb < 0.0 {
            b += (a - b) * (fb / (fb - fa));
        }
    }
    Some((a, b))
}

/// The parameter range `[t0, t1]` of the segment `(x0, y0) + t (dx, dy)` inside `0..w` by `0..h`,
/// by Liang-Barsky clipping. `None` when the segment misses the frame.
fn clip_to_frame(x0: f64, y0: f64, dx: f64, dy: f64, w: f64, h: f64) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [(-dx, x0), (dx, w - x0), (-dy, y0), (dy, h - y0)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
            continue;
        }
        let r = q / p;
        if p < 0.0 {
            if r > t1 {
                return None;
            }
            t0 = t0.max(r);
        } else {
            if r < t0 {
                return None;
            }
            t1 = t1.min(r);
        }
    }
    Some((t0, t1))
}

/// Draws a point. Size 1 or less is one pixel. Larger sizes are discs whose diameter is `size`
/// pixels, centred on the projected point.
pub(crate) fn draw_point(frame: &mut Frame, clip: DVec4, rgba: [f32; 4], size: f32) {
    if !in_front(clip) {
        return;
    }
    let (sx, sy, depth) = to_screen(frame, clip);
    let depth = depth as f32;
    if size <= 1.0 {
        let (px, py) = (sx.floor(), sy.floor());
        if let Some((x, y)) = pixel_in_frame(frame, px, py) {
            if depth < frame.depth[frame.index(x, y)] {
                frame.put(x, y, depth, rgba);
            }
        }
        return;
    }
    let size = f64::from(size);
    let half = size / 2.0;
    let (xs, xe) = span(sx - half, sx + half, frame.width);
    let (ys, ye) = span(sy - half, sy + half, frame.height);
    for y in ys..ye {
        for x in xs..xe {
            let cx = x as f64 + 0.5;
            let cy = y as f64 + 0.5;
            // The shader discards fragments outside the inscribed circle of the square.
            let corner = ((cx - sx) / size, (cy - sy) / size);
            if corner.0.hypot(corner.1) > 0.5 {
                continue;
            }
            if depth < frame.depth[frame.index(x, y)] {
                frame.put(x, y, depth, rgba);
            }
        }
    }
}

/// Draws a one-pixel line between two clip-space points, one pixel per step along the major axis.
pub(crate) fn draw_line(frame: &mut Frame, a: DVec4, b: DVec4, rgba: [f32; 4]) {
    let Some((a, b)) = clip_segment(a, b) else {
        return;
    };
    let (ax, ay, az) = to_screen(frame, a);
    let (bx, by, bz) = to_screen(frame, b);
    let (dx, dy) = (bx - ax, by - ay);
    let Some((t0, t1)) = clip_to_frame(ax, ay, dx, dy, frame.width as f64, frame.height as f64)
    else {
        return;
    };
    let steps = (dx.abs().max(dy.abs()) * (t1 - t0)).ceil().max(1.0) as usize;
    for k in 0..=steps {
        let t = t0 + (t1 - t0) * k as f64 / steps as f64;
        let depth = (az + (bz - az) * t) as f32;
        let (px, py) = ((ax + dx * t).floor(), (ay + dy * t).floor());
        if let Some((x, y)) = pixel_in_frame(frame, px, py) {
            if depth < frame.depth[frame.index(x, y)] {
                frame.put(x, y, depth, rgba);
            }
        }
    }
}

/// Fills a world-space triangle, replacing pixels that pass the depth test. `shade` gets the
/// world position of each pixel, so it can light the surface per pixel.
pub(crate) fn fill_triangle(
    frame: &mut Frame,
    verts: [ClipVert; 3],
    mut shade: impl FnMut(DVec3) -> [f32; 4],
) {
    let poly = clip_polygon(verts.to_vec());
    if poly.len() < 3 {
        return;
    }
    for i in 1..poly.len() - 1 {
        fill_clipped(frame, [poly[0], poly[i], poly[i + 1]], &mut shade);
    }
}

fn fill_clipped(frame: &mut Frame, v: [ClipVert; 3], shade: &mut impl FnMut(DVec3) -> [f32; 4]) {
    let screen = v.map(|p| to_screen(frame, p.clip));
    let pts = screen.map(|(x, y, _)| (x, y));
    let w = v.map(|p| p.clip.w);
    let (width, height) = (frame.width, frame.height);
    for_each_covered(width, height, pts, |x, y, bary| {
        let depth = bary[0] * screen[0].2 + bary[1] * screen[1].2 + bary[2] * screen[2].2;
        let depth = depth as f32;
        if depth >= frame.depth[frame.index(x, y)] {
            return;
        }
        // Perspective-correct weights: barycentrics divided by w, renormalised.
        let q = [bary[0] / w[0], bary[1] / w[1], bary[2] / w[2]];
        let sum = q[0] + q[1] + q[2];
        let world = (v[0].world * q[0] + v[1].world * q[1] + v[2].world * q[2]) / sum;
        frame.put(x, y, depth, shade(world));
    });
}

/// Blends a flat colour over a screen-space triangle, depth-tested and without writing depth.
pub(crate) fn blend_triangle(frame: &mut Frame, pts: [(f64, f64); 3], depth: f64, rgba: [f32; 4]) {
    let depth = depth as f32;
    let (width, height) = (frame.width, frame.height);
    for_each_covered(width, height, pts, |x, y, _| {
        if depth < frame.depth[frame.index(x, y)] {
            frame.blend(x, y, rgba);
        }
    });
}

/// Blends a glyph. Each pixel centre inside the glyph's rectangle reads the atlas texel under it,
/// one texel per pixel, and the glyph is depth-tested without writing depth.
pub(crate) fn blend_glyph(
    frame: &mut Frame,
    g: &ScreenGlyph,
    atlas: &GlyphAtlas,
    (sx, sy, depth): (f64, f64, f64),
) {
    let x0 = sx + f64::from(g.offset[0]);
    let y0 = sy + f64::from(g.offset[1]);
    let x1 = x0 + f64::from(g.size[0]);
    let y1 = y0 + f64::from(g.size[1]);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let depth = depth as f32;
    let colour = crate::frame::unit(g.color);
    let (xs, xe) = span(x0, x1, frame.width);
    let (ys, ye) = span(y0, y1, frame.height);
    let origin = (f64::from(g.atlas_origin[0]), f64::from(g.atlas_origin[1]));
    for y in ys..ye {
        for x in xs..xe {
            let cx = x as f64 + 0.5;
            let cy = y as f64 + 0.5;
            if cx < x0 || cx >= x1 || cy < y0 || cy >= y1 {
                continue;
            }
            if depth >= frame.depth[frame.index(x, y)] {
                continue;
            }
            let tx = (origin.0 + (cx - x0)).floor() as i64;
            let ty = (origin.1 + (cy - y0)).floor() as i64;
            let cov = glyph_coverage(atlas, tx, ty);
            frame.blend(x, y, [colour[0], colour[1], colour[2], colour[3] * cov]);
        }
    }
}

/// Coverage of one texel. Coverage is the texel value. A distance field is smoothed over about
/// one screen pixel, the way the shader's `fwidth` smoothing worked. Texels outside the atlas
/// read as zero.
fn glyph_coverage(atlas: &GlyphAtlas, x: i64, y: i64) -> f32 {
    let texel = |x: i64, y: i64| -> f32 {
        if x < 0 || y < 0 || x >= i64::from(atlas.width) || y >= i64::from(atlas.height) {
            return 0.0;
        }
        let i = y as usize * atlas.width as usize + x as usize;
        atlas.coverage.get(i).map_or(0.0, |v| f32::from(*v) / 255.0)
    };
    let d = texel(x, y);
    if !atlas.distance_field {
        return d;
    }
    let dx = texel(x + 1, y) - d;
    let dy = texel(x, y + 1) - d;
    let aa = (dx.abs() + dy.abs()).max(1e-4);
    smoothstep(0.5 - aa, 0.5 + aa, d)
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Calls `f(x, y, barycentric)` for every pixel whose centre lies inside the triangle `pts`.
/// The barycentrics are in screen space, and are all non-negative inside.
fn for_each_covered(
    width: usize,
    height: usize,
    pts: [(f64, f64); 3],
    mut f: impl FnMut(usize, usize, [f64; 3]),
) {
    let [a, b, c] = pts;
    let den = edge(a, b, c);
    if den == 0.0 || !den.is_finite() {
        return;
    }
    let min_x = a.0.min(b.0).min(c.0);
    let max_x = a.0.max(b.0).max(c.0);
    let min_y = a.1.min(b.1).min(c.1);
    let max_y = a.1.max(b.1).max(c.1);
    let (xs, xe) = span(min_x, max_x + 1.0, width);
    let (ys, ye) = span(min_y, max_y + 1.0, height);
    for y in ys..ye {
        for x in xs..xe {
            let p = (x as f64 + 0.5, y as f64 + 0.5);
            let w0 = edge(b, c, p) / den;
            let w1 = edge(c, a, p) / den;
            let w2 = edge(a, b, p) / den;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            f(x, y, [w0, w1, w2]);
        }
    }
}

/// Signed doubled area of the triangle `(a, b, p)`.
fn edge(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> f64 {
    (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
}

/// The pixel index range `[start, end)` covering `[lo, hi)` within `0..len`. Empty when the
/// range misses the frame.
fn span(lo: f64, hi: f64, len: usize) -> (usize, usize) {
    if !(lo.is_finite() && hi.is_finite()) || hi <= 0.0 || lo >= len as f64 {
        return (0, 0);
    }
    let start = lo.floor().max(0.0) as usize;
    let end = (hi.ceil().min(len as f64)) as usize;
    (start, end.max(start))
}

/// The pixel containing `(px, py)` if it is inside the frame.
fn pixel_in_frame(frame: &Frame, px: f64, py: f64) -> Option<(usize, usize)> {
    if px < 0.0 || py < 0.0 {
        return None;
    }
    let (x, y) = (px as usize, py as usize);
    (x < frame.width && y < frame.height).then_some((x, y))
}
