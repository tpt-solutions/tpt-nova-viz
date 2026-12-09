// SPDX-License-Identifier: MIT OR Apache-2.0
//! Occlusion culling of point-cloud nodes against solid geometry.
//!
//! Point clouds do not hide things, so only triangles can occlude nodes. [`OcclusionMap`] is a
//! coarse screen grid. A cell counts as an occluder when the triangles together cover all of it,
//! so a cell crossed by a seam between two triangles of one surface still counts. Coverage is
//! exact: the cell is cut by each triangle in turn, and the cell is covered only when no part of
//! it is left. Its depth bound is the farthest depth of any candidate triangle's plane over the
//! cell. A node is culled only when its nearest point is behind that surface in every cell its
//! screen box touches. The test is conservative, so it can miss a cull but never hides a visible
//! node.
//!
//! Only perspective views are culled. Under an orthographic projection every depth is equal, so
//! nothing is culled.
use crate::{Aabb, DMat4, DVec2, DVec3, ViewParams};

/// Default grid size per axis.
pub const DEFAULT_GRID: usize = 128;

/// A cell piece with less area than this share of the cell is treated as nothing. It is far
/// below a pixel, and it absorbs rounding where two triangles share an edge exactly.
const SLIVER_SHARE: f64 = 1e-12;

/// Most convex pieces a cell may split into while it is tested. Past this the cell is treated as
/// not covered, which only costs a missed cull.
const MAX_PIECES: usize = 256;

/// Solid-geometry depth map for one view.
#[derive(Debug, Clone)]
pub struct OcclusionMap {
    n: usize,
    view_proj: DMat4,
    /// Per cell: the farthest depth of the surface covering the whole cell, or infinity when the
    /// cell is not covered.
    far: Vec<f64>,
}

/// A triangle that is in front of the eye, in screen space.
struct ScreenTriangle {
    ndc: [DVec2; 3],
    /// `1/w` at each corner. It is affine in NDC, so it interpolates exactly.
    inv_w: [f64; 3],
}

/// Barycentric coordinates of `p` in triangle `(a, b, c)`, or `None` if degenerate.
fn barycentric(p: DVec2, a: DVec2, b: DVec2, c: DVec2) -> Option<[f64; 3]> {
    let denom = (b.y - c.y) * (a.x - c.x) + (c.x - b.x) * (a.y - c.y);
    if denom.abs() < 1e-15 {
        return None;
    }
    let l0 = ((b.y - c.y) * (p.x - c.x) + (c.x - b.x) * (p.y - c.y)) / denom;
    let l1 = ((c.y - a.y) * (p.x - c.x) + (a.x - c.x) * (p.y - c.y)) / denom;
    Some([l0, l1, 1.0 - l0 - l1])
}

fn box_corners(b: &Aabb) -> [DVec3; 8] {
    let (lo, hi) = (b.min, b.max);
    [
        DVec3::new(lo.x, lo.y, lo.z),
        DVec3::new(hi.x, lo.y, lo.z),
        DVec3::new(lo.x, hi.y, lo.z),
        DVec3::new(hi.x, hi.y, lo.z),
        DVec3::new(lo.x, lo.y, hi.z),
        DVec3::new(hi.x, lo.y, hi.z),
        DVec3::new(lo.x, hi.y, hi.z),
        DVec3::new(hi.x, hi.y, hi.z),
    ]
}

/// Signed area of a polygon (shoelace), positive when counter-clockwise.
fn signed_area(poly: &[DVec2]) -> f64 {
    let n = poly.len();
    let twice: f64 = (0..n)
        .map(|i| {
            let (p, q) = (poly[i], poly[(i + 1) % n]);
            p.x * q.y - q.x * p.y
        })
        .sum();
    twice * 0.5
}

/// Splits a convex polygon by the line through `a` and `b`. `side` is `1.0` or `-1.0` and picks
/// which side counts as inside. Returns `(inside, outside)`, each possibly empty.
fn split_by_line(poly: &[DVec2], a: DVec2, b: DVec2, side: f64) -> (Vec<DVec2>, Vec<DVec2>) {
    let value = |p: DVec2| side * ((b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x));
    let mut inside = Vec::new();
    let mut outside = Vec::new();
    let n = poly.len();
    for i in 0..n {
        let (p, q) = (poly[i], poly[(i + 1) % n]);
        let (vp, vq) = (value(p), value(q));
        if vp >= 0.0 {
            inside.push(p);
        } else {
            outside.push(p);
        }
        if (vp >= 0.0) != (vq >= 0.0) {
            let x = p + (q - p) * (vp / (vp - vq));
            inside.push(x);
            outside.push(x);
        }
    }
    (inside, outside)
}

/// The parts of convex `poly` that lie outside `tri`, as convex pieces. Their union is
/// `poly` minus `tri`. A degenerate triangle removes nothing.
fn subtract_triangle(poly: &[DVec2], tri: &[DVec2; 3]) -> Vec<Vec<DVec2>> {
    let area2 = signed_area(tri);
    if area2.abs() < 1e-15 {
        return vec![poly.to_vec()];
    }
    let side = area2.signum();
    let mut rest = poly.to_vec();
    let mut pieces = Vec::new();
    for i in 0..3 {
        if rest.len() < 3 {
            break;
        }
        let (a, b) = (tri[i], tri[(i + 1) % 3]);
        let (inside, outside) = split_by_line(&rest, a, b, side);
        if outside.len() >= 3 {
            pieces.push(outside);
        }
        rest = inside;
    }
    pieces
}

/// Depth bound for cell `(ix, iy)` if the candidate triangles together cover it, or `None`.
fn cover_cell(
    ix: usize,
    iy: usize,
    n: usize,
    tris: &[ScreenTriangle],
    candidates: &[usize],
) -> Option<f64> {
    let (xa, xb) = (cell_edge(ix, n), cell_edge(ix + 1, n));
    let (ya, yb) = (cell_edge(iy, n), cell_edge(iy + 1, n));
    let corners = [
        DVec2::new(xa, ya),
        DVec2::new(xb, ya),
        DVec2::new(xb, yb),
        DVec2::new(xa, yb),
    ];
    let cell_area = (xb - xa) * (yb - ya);

    // Cut the cell by each candidate. Whatever is left is not covered.
    let mut pieces = vec![corners.to_vec()];
    for &k in candidates {
        let tri = tris[k].ndc;
        pieces = pieces
            .iter()
            .flat_map(|p| subtract_triangle(p, &tri))
            .filter(|p| signed_area(p).abs() > SLIVER_SHARE * cell_area)
            .collect();
        if pieces.len() > MAX_PIECES {
            return None;
        }
        if pieces.is_empty() {
            break;
        }
    }
    if !pieces.is_empty() {
        return None;
    }

    // Every covering point lies on some candidate's plane, and that plane's depth is monotone
    // over the cell, so its extreme is at a corner. The worst corner bounds the whole cell.
    let mut worst = 0.0f64;
    for &k in candidates {
        let t = &tris[k];
        for c in corners {
            let Some(l) = barycentric(c, t.ndc[0], t.ndc[1], t.ndc[2]) else {
                continue;
            };
            let w_inv = l[0] * t.inv_w[0] + l[1] * t.inv_w[1] + l[2] * t.inv_w[2];
            if w_inv <= 0.0 {
                // A plane point at or behind the eye: no safe bound, so no cull here.
                return None;
            }
            worst = worst.max(1.0 / w_inv);
        }
    }
    Some(worst)
}

impl OcclusionMap {
    /// Builds the map from world-space triangles, as seen through `view`.
    pub fn build(triangles: &[[DVec3; 3]], view: &ViewParams, n: usize) -> Self {
        let n = n.max(1);
        let vp = view.view_proj;
        let mut tris = Vec::new();
        for tri in triangles {
            let clip = tri.map(|p| vp * p.extend(1.0));
            if clip.iter().any(|c| c.w <= 1e-12) {
                continue; // touches the eye's near plane or behind it: not counted
            }
            tris.push(ScreenTriangle {
                ndc: clip.map(|c| DVec2::new(c.x / c.w, c.y / c.w)),
                inv_w: clip.map(|c| 1.0 / c.w),
            });
        }

        // Each cell lists the triangles whose screen box touches it.
        let mut cells: Vec<Vec<usize>> = vec![Vec::new(); n * n];
        for (k, t) in tris.iter().enumerate() {
            let lo = t
                .ndc
                .iter()
                .fold(DVec2::splat(f64::INFINITY), |a, &p| a.min(p));
            let hi = t
                .ndc
                .iter()
                .fold(DVec2::splat(f64::NEG_INFINITY), |a, &p| a.max(p));
            for iy in cell_index(lo.y, n)..=cell_index(hi.y, n) {
                for ix in cell_index(lo.x, n)..=cell_index(hi.x, n) {
                    cells[iy * n + ix].push(k);
                }
            }
        }

        let mut far = vec![f64::INFINITY; n * n];
        for iy in 0..n {
            for ix in 0..n {
                let candidates = &cells[iy * n + ix];
                if candidates.is_empty() {
                    continue;
                }
                if let Some(depth) = cover_cell(ix, iy, n, &tris, candidates) {
                    far[iy * n + ix] = depth;
                }
            }
        }
        Self {
            n,
            view_proj: vp,
            far,
        }
    }

    /// Whether the point `p` is behind solid geometry. This is conservative: it is `true` only
    /// when the cell at `p` is fully covered by a surface nearer than `p`. A point off screen,
    /// or behind the eye, is never hidden.
    pub fn hides_point(&self, p: DVec3) -> bool {
        let c = self.view_proj * p.extend(1.0);
        if c.w <= 1e-12 {
            return false;
        }
        let (x, y) = (c.x / c.w, c.y / c.w);
        if !(-1.0..=1.0).contains(&x) || !(-1.0..=1.0).contains(&y) {
            return false;
        }
        let n = self.n;
        let far = self.far[cell_index(y, n) * n + cell_index(x, n)];
        far.partial_cmp(&c.w) == Some(std::cmp::Ordering::Less)
    }

    /// Whether the box is hidden by the occluders. Boxes that reach behind the eye, or that
    /// lie wholly off screen, are never culled.
    pub fn occludes(&self, bounds: &Aabb) -> bool {
        let n = self.n;
        let mut near = f64::INFINITY;
        let mut lo = DVec2::splat(f64::INFINITY);
        let mut hi = DVec2::splat(f64::NEG_INFINITY);
        for corner in box_corners(bounds) {
            let c = self.view_proj * corner.extend(1.0);
            if c.w <= 1e-12 {
                return false;
            }
            near = near.min(c.w);
            let p = DVec2::new(c.x / c.w, c.y / c.w);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        if hi.x < -1.0 || hi.y < -1.0 || lo.x > 1.0 || lo.y > 1.0 {
            return false;
        }
        for iy in cell_index(lo.y, n)..=cell_index(hi.y, n) {
            for ix in cell_index(lo.x, n)..=cell_index(hi.x, n) {
                // Every cell the box touches must be covered by a surface nearer than the box.
                // NaN never compares as nearer, so it never culls.
                if self.far[iy * n + ix].partial_cmp(&near) != Some(std::cmp::Ordering::Less) {
                    return false;
                }
            }
        }
        true
    }
}

/// Grid index of an NDC coordinate, clamped to the grid.
fn cell_index(v: f64, n: usize) -> usize {
    let i = ((v + 1.0) * 0.5 * n as f64).floor();
    (i.max(0.0) as usize).min(n - 1)
}

/// NDC coordinate of a grid edge.
fn cell_edge(i: usize, n: usize) -> f64 {
    -1.0 + 2.0 * i as f64 / n as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Camera at +Z looking at the origin, 60 degree vertical field of view.
    fn view() -> ViewParams {
        let eye = DVec3::new(0.0, 0.0, 10.0);
        ViewParams {
            eye,
            view_proj: crate::compat::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e4)
                * crate::compat::look_at_rh(eye, DVec3::ZERO, DVec3::Y),
            fov_y: 60f64.to_radians(),
            viewport_height_px: 512.0,
        }
    }

    /// A square wall in the plane `z = z`, spanning `[-half, half]` in x and y.
    fn wall(z: f64, half: f64) -> Vec<[DVec3; 3]> {
        let a = DVec3::new(-half, -half, z);
        let b = DVec3::new(half, -half, z);
        let c = DVec3::new(half, half, z);
        let d = DVec3::new(-half, half, z);
        vec![[a, b, c], [a, c, d]]
    }

    fn boxed(center: DVec3, half: f64) -> Aabb {
        Aabb::new(center - DVec3::splat(half), center + DVec3::splat(half))
    }

    #[test]
    fn a_wall_hides_what_is_behind_it() {
        let v = view();
        let map = OcclusionMap::build(&wall(5.0, 50.0), &v, 64);
        assert!(map.occludes(&boxed(DVec3::new(1.0, -0.5, -5.0), 0.2)));
    }

    #[test]
    fn a_seam_between_two_triangles_of_one_wall_is_covered() {
        // The two wall halves share the diagonal. A cell straddling it is covered by their union,
        // so a box behind it is culled.
        let v = view();
        let map = OcclusionMap::build(&wall(5.0, 50.0), &v, 64);
        assert!(map.occludes(&boxed(DVec3::new(0.0, 0.0, -5.0), 0.5)));
    }

    #[test]
    fn a_gap_between_two_panels_is_not_covered() {
        // Two panels with a gap between them at x in [-2, 2]. A box directly behind the gap sees
        // no surface, so it must not be culled.
        let v = view();
        let panel = |x0: f64, x1: f64| {
            let a = DVec3::new(x0, -50.0, 5.0);
            let b = DVec3::new(x1, -50.0, 5.0);
            let c = DVec3::new(x1, 50.0, 5.0);
            let d = DVec3::new(x0, 50.0, 5.0);
            [[a, b, c], [a, c, d]]
        };
        let mut tris = panel(-50.0, -2.0).to_vec();
        tris.extend(panel(2.0, 50.0));
        let map = OcclusionMap::build(&tris, &v, 64);
        assert!(!map.occludes(&boxed(DVec3::new(0.0, 0.0, -5.0), 0.5)));
        // A box behind one of the panels is still culled. At depth 15 the box at x = -7 projects
        // to about -0.81 NDC, inside the left panel's span (which ends at about -0.69 NDC).
        assert!(map.occludes(&boxed(DVec3::new(-7.0, 0.0, -5.0), 0.5)));
    }

    #[test]
    fn nothing_is_hidden_in_front_of_the_wall() {
        let v = view();
        let map = OcclusionMap::build(&wall(0.0, 50.0), &v, 64);
        assert!(!map.occludes(&boxed(DVec3::new(0.0, 0.0, 3.0), 0.5)));
    }

    #[test]
    fn a_partial_wall_does_not_hide_the_uncovered_side() {
        let v = view();
        // Only x in [-50, 0] is covered: a box on the right stays visible.
        let a = DVec3::new(-50.0, -50.0, 5.0);
        let b = DVec3::new(0.0, -50.0, 5.0);
        let c = DVec3::new(0.0, 50.0, 5.0);
        let d = DVec3::new(-50.0, 50.0, 5.0);
        let map = OcclusionMap::build(&[[a, b, c], [a, c, d]], &v, 64);
        assert!(!map.occludes(&boxed(DVec3::new(1.5, 0.0, -5.0), 0.5)));
        assert!(map.occludes(&boxed(DVec3::new(-1.5, 0.0, -5.0), 0.5)));
    }

    #[test]
    fn boxes_reaching_behind_the_eye_are_never_culled() {
        let v = view();
        let map = OcclusionMap::build(&wall(5.0, 50.0), &v, 64);
        assert!(!map.occludes(&boxed(DVec3::new(0.0, 0.0, 12.0), 3.0)));
    }

    #[test]
    fn an_orthographic_view_culls_nothing() {
        let mut v = view();
        v.view_proj = crate::compat::orthographic_rh(-10.0, 10.0, -10.0, 10.0, 0.1, 100.0)
            * crate::compat::look_at_rh(DVec3::new(0.0, 0.0, 10.0), DVec3::ZERO, DVec3::Y);
        let map = OcclusionMap::build(&wall(5.0, 50.0), &v, 64);
        assert!(!map.occludes(&boxed(DVec3::new(0.0, 0.0, -5.0), 0.5)));
    }

    /// Brute force: is screen point `p` (a world point) behind some triangle that covers its
    /// pixel? Triangles with a vertex at or behind the eye are skipped, as the map skips them.
    fn brute_force_hidden(p: DVec3, tris: &[[DVec3; 3]], v: &ViewParams) -> bool {
        let pc = v.view_proj * p.extend(1.0);
        if pc.w <= 1e-12 {
            return false;
        }
        let pn = DVec2::new(pc.x / pc.w, pc.y / pc.w);
        for tri in tris {
            let clip = tri.map(|q| v.view_proj * q.extend(1.0));
            if clip.iter().any(|c| c.w <= 1e-12) {
                continue;
            }
            let ndc = clip.map(|c| DVec2::new(c.x / c.w, c.y / c.w));
            let inv_w = clip.map(|c| 1.0 / c.w);
            let Some(l) = barycentric(pn, ndc[0], ndc[1], ndc[2]) else {
                continue;
            };
            if l.iter().any(|&x| x < -1e-9) {
                continue;
            }
            let surface_w = 1.0 / (l[0] * inv_w[0] + l[1] * inv_w[1] + l[2] * inv_w[2]);
            if surface_w < pc.w - 1e-9 {
                return true;
            }
        }
        false
    }

    #[test]
    fn culled_boxes_are_hidden_for_every_sampled_point() {
        // Random triangles in front of random boxes. Any box the map culls must be hidden at
        // every sampled point by the brute-force check. Fixed seed, so the test is repeatable.
        let v = view();
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = move || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut culled = 0;
        for _ in 0..40 {
            let tris: Vec<[DVec3; 3]> = (0..30)
                .map(|_| {
                    let mut corner =
                        || DVec3::new(rnd() * 40.0 - 20.0, rnd() * 40.0 - 20.0, rnd() * 4.0 - 2.0);
                    [corner(), corner(), corner()]
                })
                .collect();
            let map = OcclusionMap::build(&tris, &v, 32);
            for _ in 0..30 {
                let center = DVec3::new(rnd() * 16.0 - 8.0, rnd() * 16.0 - 8.0, -4.0 - rnd() * 4.0);
                let bounds = boxed(center, 0.6 + rnd());
                if !map.occludes(&bounds) {
                    continue;
                }
                culled += 1;
                for i in 0..3 {
                    for j in 0..3 {
                        for k in 0..3 {
                            let t = |m: usize| m as f64 / 2.0;
                            let p = bounds.min
                                + (bounds.max - bounds.min) * DVec3::new(t(i), t(j), t(k));
                            assert!(
                                brute_force_hidden(p, &tris, &v),
                                "culled box {bounds:?} has a visible point {p:?}"
                            );
                        }
                    }
                }
            }
        }
        assert!(culled > 0, "the random scenes culled nothing to check");
    }

    #[test]
    fn degenerate_and_empty_inputs_are_safe() {
        let v = view();
        let map = OcclusionMap::build(&[], &v, 0);
        assert!(!map.occludes(&boxed(DVec3::ZERO, 1.0)));
        let line = [DVec3::ZERO, DVec3::X, DVec3::X * 2.0];
        let map = OcclusionMap::build(&[line], &v, 8);
        assert!(!map.occludes(&boxed(DVec3::new(0.0, 0.0, -5.0), 0.5)));
    }
}
