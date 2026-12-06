// SPDX-License-Identifier: MIT OR Apache-2.0
//! Occlusion culling of point-cloud nodes against solid geometry.
//!
//! Point clouds do not hide things, so only triangles can occlude nodes. [`OcclusionMap`] is a
//! coarse screen grid. A cell counts as an occluder only when one triangle covers all four of its
//! corners, and it stores the farthest depth that triangle reaches within the cell. A node is
//! culled only when its nearest point is behind that surface in every cell its screen box
//! touches. The test is conservative, so it can miss a cull but never hides a visible node.
//!
//! Only perspective views are culled. Under an orthographic projection every depth is equal, so
//! nothing is culled.
use crate::{Aabb, DMat4, DVec2, DVec3, ViewParams};

/// Default grid size per axis.
pub const DEFAULT_GRID: usize = 128;

/// Solid-geometry depth map for one view.
#[derive(Debug, Clone)]
pub struct OcclusionMap {
    n: usize,
    view_proj: DMat4,
    /// Per cell: the farthest depth of the surface covering the whole cell, or infinity when no
    /// single triangle covers it.
    far: Vec<f64>,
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

impl OcclusionMap {
    /// Builds the map from world-space triangles, as seen through `view`.
    pub fn build(triangles: &[[DVec3; 3]], view: &ViewParams, n: usize) -> Self {
        let n = n.max(1);
        let vp = view.view_proj;
        let mut far = vec![f64::INFINITY; n * n];
        for tri in triangles {
            let clip = tri.map(|p| vp * p.extend(1.0));
            if clip.iter().any(|c| c.w <= 1e-12) {
                continue; // touches the eye's near plane or behind it: not counted
            }
            let ndc = clip.map(|c| DVec2::new(c.x / c.w, c.y / c.w));
            // 1/w is affine in NDC, so interpolating it gives exact depths at the corners.
            let inv_w = clip.map(|c| 1.0 / c.w);
            let lo = ndc
                .iter()
                .fold(DVec2::splat(f64::INFINITY), |a, &p| a.min(p));
            let hi = ndc
                .iter()
                .fold(DVec2::splat(f64::NEG_INFINITY), |a, &p| a.max(p));
            let (x0, x1) = (cell_index(lo.x, n), cell_index(hi.x, n));
            let (y0, y1) = (cell_index(lo.y, n), cell_index(hi.y, n));
            for iy in y0..=y1 {
                for ix in x0..=x1 {
                    let (xa, xb) = (cell_edge(ix, n), cell_edge(ix + 1, n));
                    let (ya, yb) = (cell_edge(iy, n), cell_edge(iy + 1, n));
                    let mut worst = 0.0f64;
                    let mut covered = true;
                    for corner in [
                        DVec2::new(xa, ya),
                        DVec2::new(xb, ya),
                        DVec2::new(xa, yb),
                        DVec2::new(xb, yb),
                    ] {
                        let Some(l) = barycentric(corner, ndc[0], ndc[1], ndc[2]) else {
                            covered = false;
                            break;
                        };
                        if l.iter().any(|&v| v < -1e-9) {
                            covered = false;
                            break;
                        }
                        let w_inv = l[0] * inv_w[0] + l[1] * inv_w[1] + l[2] * inv_w[2];
                        worst = worst.max(1.0 / w_inv);
                    }
                    if covered {
                        let cell = &mut far[iy * n + ix];
                        *cell = cell.min(worst);
                    }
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
    use crate::DMat4;

    /// Camera at +Z looking at the origin, 60 degree vertical field of view.
    fn view() -> ViewParams {
        let eye = DVec3::new(0.0, 0.0, 10.0);
        ViewParams {
            eye,
            view_proj: DMat4::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e4)
                * DMat4::look_at_rh(eye, DVec3::ZERO, DVec3::Y),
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
        // Off the triangle seam (the diagonal through the centre), in a fully covered area.
        assert!(map.occludes(&boxed(DVec3::new(1.0, -0.5, -5.0), 0.2)));
    }

    #[test]
    fn cells_crossed_by_a_triangle_seam_are_not_occluders() {
        // Each wall half covers only one side of the diagonal. A cell straddling the seam is
        // covered by neither triangle alone, so it is not an occluder and nothing there is culled.
        // This is conservative: a union-of-triangles test would cull more.
        let v = view();
        let map = OcclusionMap::build(&wall(5.0, 50.0), &v, 64);
        assert!(!map.occludes(&boxed(DVec3::new(0.0, 0.0, -5.0), 0.5)));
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
        v.view_proj = DMat4::orthographic_rh(-10.0, 10.0, -10.0, 10.0, 0.1, 100.0)
            * DMat4::look_at_rh(DVec3::new(0.0, 0.0, 10.0), DVec3::ZERO, DVec3::Y);
        let map = OcclusionMap::build(&wall(5.0, 50.0), &v, 64);
        assert!(!map.occludes(&boxed(DVec3::new(0.0, 0.0, -5.0), 0.5)));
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
