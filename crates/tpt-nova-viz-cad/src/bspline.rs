// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tessellation of B-spline faces, read from `B_SPLINE_SURFACE_WITH_KNOTS`.
//!
//! An untrimmed face, whose single outer loop runs through the four corners of the parameter
//! domain, is evaluated on a regular grid over that domain and split into the grid's triangles.
//!
//! A trimmed face (any face with holes, or an outer loop that cuts into the domain) works in the
//! surface's (u, v) parameters. Each loop is sampled in 3D (lines, circles and B-spline edge
//! curves), and each sample is mapped back to (u, v) by a seeded Gauss-Newton search. The
//! region the loops bound in (u, v) is triangulated with the tessellator, and that triangulation
//! is split against a coarse grid so the surface is sampled across the face, not only along its
//! boundary. Rational surfaces, written as complex entities with `RATIONAL_B_SPLINE_SURFACE`
//! weights, use those weights throughout.
//!
//! A loop whose samples do not lie on the surface (for example straight edges that are chords of
//! a curved patch) cannot be mapped, so its face is skipped and counted.
use crate::assembly::placement;
use crate::brep::{
    bridge_holes, is_true, ref_arg, ref_of, vertex_point, CadTessellationDriver, Face,
};
use crate::step::{Entity, Param, StepFile};
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};
use tpt_nova_viz_core::{DVec2, DVec3};

/// Grid cells along each parameter direction of an untrimmed face.
const CELLS: usize = 24;
/// Grid cells along each parameter direction when splitting a trimmed region.
const TRIM_CELLS: usize = 12;
/// Seed grid, per parameter direction, for the inverse projection of a point onto the surface.
const SEED_CELLS: usize = 32;
/// Samples taken along each B-spline edge curve.
const CURVE_SAMPLES: usize = 32;
/// Largest angle between sampled points on a circular edge, in radians.
const ARC_STEP: f64 = 5.0 * PI / 180.0;
/// Newton iterations allowed for one inverse projection.
const NEWTON_STEPS: usize = 50;

/// Reads a B-spline face and returns its triangles, or `None` when the face cannot be tessellated.
pub(crate) fn bspline_face(
    file: &StepFile,
    args: &[Param],
    tessellator: &dyn CadTessellationDriver,
) -> Option<Face> {
    let name = args.first()?.as_str().unwrap_or("").to_owned();
    let same_sense = is_true(args.get(3));
    let (surface_args, weights) = surface_parts(file, ref_arg(args, 2)?)?;
    let spline = BSpline::read(file, &surface_args, weights)?;
    let bounds = face_bounds(file, args)?;
    let (outer, holes) = bounds.split_first()?;

    let scale = spline.scale();
    let tol = 1e-6 * scale;
    let corners = spline.corners();
    let untrimmed = holes.is_empty()
        && outer_loop_vertices(file, outer.0).is_some_and(|outer| {
            let near = |a: &DVec3, b: &DVec3| (*a - *b).length() <= tol;
            outer.iter().all(|p| corners.iter().any(|c| near(c, p)))
                && corners.iter().all(|c| outer.iter().any(|p| near(c, p)))
        });
    if untrimmed {
        return Some(untrimmed_grid(&spline, name, same_sense));
    }
    trimmed_face(file, &spline, name, same_sense, &bounds, tol, tessellator)
}

/// The face's bounds as `(loop id, orientation)`, outer bound first. Any other bound kind rejects
/// the face.
fn face_bounds(file: &StepFile, args: &[Param]) -> Option<Vec<(u32, bool)>> {
    let mut outer = None;
    let mut holes = Vec::new();
    for bound in args.get(1)?.as_list()? {
        let entity = file.entity(ref_of(bound)?)?;
        let item = (ref_arg(&entity.args, 1)?, is_true(entity.args.get(2)));
        match entity.name.as_str() {
            "FACE_OUTER_BOUND" if outer.is_none() => outer = Some(item),
            "FACE_BOUND" => holes.push(item),
            _ => return None,
        }
    }
    let mut out = vec![outer?];
    out.extend(holes);
    Some(out)
}

/// Splits the untrimmed domain into a regular grid of triangles.
fn untrimmed_grid(spline: &BSpline, name: String, same_sense: bool) -> Face {
    let (u0, u1) = spline.u.domain();
    let (v0, v1) = spline.v.domain();
    let n = CELLS;
    let mut points = Vec::with_capacity((n + 1) * (n + 1));
    for j in 0..=n {
        let v = v0 + (v1 - v0) * j as f64 / n as f64;
        for i in 0..=n {
            let u = u0 + (u1 - u0) * i as f64 / n as f64;
            points.push(spline.eval(u, v));
        }
    }
    // Each cell is two triangles, counter-clockwise in (u, v). That faces along S_u x S_v, which
    // is the surface's normal when `same_sense` holds.
    let at = |i: usize, j: usize| j * (n + 1) + i;
    let mut tris = Vec::with_capacity(2 * n * n);
    for j in 0..n {
        for i in 0..n {
            let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
            for t in [[a, b, c], [a, c, d]] {
                let t = if same_sense { t } else { [t[0], t[2], t[1]] };
                tris.push(t.map(|k| k as i64 + 1));
            }
        }
    }
    (name, points, tris)
}

/// Tessellates a trimmed face: its loops are mapped into (u, v), and the region they bound is
/// triangulated there and mapped back onto the surface.
fn trimmed_face(
    file: &StepFile,
    spline: &BSpline,
    name: String,
    same_sense: bool,
    bounds: &[(u32, bool)],
    tol: f64,
    tessellator: &dyn CadTessellationDriver,
) -> Option<Face> {
    let seeds = spline.seeds();
    let mut loops = Vec::with_capacity(bounds.len());
    for &(loop_id, orientation) in bounds {
        let samples = trim_loop(file, loop_id, orientation, tol)?;
        let uv = samples
            .iter()
            .map(|&p| {
                let (u, v) = spline.inverse(p, &seeds, tol)?;
                Some(DVec3::new(u, v, 0.0))
            })
            .collect::<Option<Vec<_>>>()?;
        loops.push(uv);
    }
    let outer = loops.remove(0);
    let poly = if loops.is_empty() {
        outer
    } else {
        bridge_holes(&outer, loops, DVec3::Z)?
    };
    let triangles = tessellator.triangulate(&poly, DVec3::Z)?;

    // Triangles of the trimmed region, counter-clockwise in (u, v).
    let region: Vec<[DVec2; 3]> = triangles
        .iter()
        .filter_map(|t| {
            let p = t.map(|i| DVec2::new(poly[i].x, poly[i].y));
            let a = cross2(p[1] - p[0], p[2] - p[0]);
            if a.abs() <= 1e-18 {
                None
            } else if a > 0.0 {
                Some(p)
            } else {
                Some([p[0], p[2], p[1]])
            }
        })
        .collect();

    let (u0, u1) = spline.u.domain();
    let (v0, v1) = spline.v.domain();
    let mut points: Vec<DVec3> = Vec::new();
    let mut index: HashMap<(u64, u64), i64> = HashMap::new();
    let mut tris: Vec<[i64; 3]> = Vec::new();
    let mut vertex = |q: DVec2| -> i64 {
        // Adding 0.0 turns -0.0 into 0.0, so equal points share a key.
        let key = ((q.x + 0.0).to_bits(), (q.y + 0.0).to_bits());
        *index.entry(key).or_insert_with(|| {
            points.push(spline.eval(q.x.clamp(u0, u1), q.y.clamp(v0, v1)));
            points.len() as i64
        })
    };
    let steps = TRIM_CELLS as f64;
    for i in 0..TRIM_CELLS {
        for j in 0..TRIM_CELLS {
            let x0 = u0 + (u1 - u0) * i as f64 / steps;
            let x1 = u0 + (u1 - u0) * (i + 1) as f64 / steps;
            let y0 = v0 + (v1 - v0) * j as f64 / steps;
            let y1 = v0 + (v1 - v0) * (j + 1) as f64 / steps;
            let cell = [
                DVec2::new(x0, y0),
                DVec2::new(x1, y0),
                DVec2::new(x1, y1),
                DVec2::new(x0, y1),
            ];
            for tri in &region {
                let (min, max) = bounds_2d(tri);
                if max.x <= x0 || min.x >= x1 || max.y <= y0 || min.y >= y1 {
                    continue;
                }
                let piece = clip_convex(&cell, tri);
                for k in 1..piece.len().saturating_sub(1) {
                    let corners = [piece[0], piece[k], piece[k + 1]];
                    if cross2(corners[1] - corners[0], corners[2] - corners[0]).abs() <= 1e-18 {
                        continue;
                    }
                    let ids = corners.map(&mut vertex);
                    tris.push(if same_sense {
                        ids
                    } else {
                        [ids[0], ids[2], ids[1]]
                    });
                }
            }
        }
    }
    if tris.is_empty() {
        return None;
    }
    Some((name, points, tris))
}

/// Samples one loop of the face in 3D, in the order the bound runs. Lines contribute their start
/// point, circles their arc, and B-spline edge curves their samples.
fn trim_loop(file: &StepFile, loop_id: u32, orientation: bool, tol: f64) -> Option<Vec<DVec3>> {
    let edge_loop = file.entity(loop_id)?;
    if edge_loop.name != "EDGE_LOOP" {
        return None;
    }
    let mut points = Vec::new();
    for oe in edge_loop.args.get(1)?.as_list()? {
        let oriented = file.entity(ref_of(oe)?)?;
        if oriented.name != "ORIENTED_EDGE" {
            return None;
        }
        let forward = is_true(oriented.args.get(4));
        let edge = file.entity(ref_arg(&oriented.args, 3)?)?;
        if edge.name != "EDGE_CURVE" {
            return None;
        }
        let v1 = vertex_point(file, ref_arg(&edge.args, 1)?)?;
        let v2 = vertex_point(file, ref_arg(&edge.args, 2)?)?;
        let (start, end) = if forward { (v1, v2) } else { (v2, v1) };
        let curve = curve_entity(file, ref_arg(&edge.args, 3)?, 0)?;
        match curve.name.as_str() {
            "LINE" => points.push(start),
            "CIRCLE" => points.extend(circle_arc(file, curve, v1, v2, forward)?),
            "B_SPLINE_CURVE_WITH_KNOTS" => {
                points.extend(curve_edge(file, curve, start, end, forward, tol)?)
            }
            _ => return None,
        }
    }
    if !orientation {
        points.reverse();
    }
    (points.len() >= 3).then_some(points)
}

/// The curve of an edge, with `SURFACE_CURVE` and `SEAM_CURVE` wrappers removed.
fn curve_entity(file: &StepFile, id: u32, depth: usize) -> Option<&Entity> {
    let entity = file.entity(id)?;
    match entity.name.as_str() {
        "SURFACE_CURVE" | "SEAM_CURVE" if depth < 4 => {
            curve_entity(file, ref_arg(&entity.args, 1)?, depth + 1)
        }
        _ => Some(entity),
    }
}

/// Samples the arc of a `CIRCLE` edge from `v1` to `v2`, in the order the edge is traversed. It
/// runs counter-clockwise about the circle's axis when the edge is forward, as the edge does.
fn circle_arc(
    file: &StepFile,
    curve: &Entity,
    v1: DVec3,
    v2: DVec3,
    forward: bool,
) -> Option<Vec<DVec3>> {
    let frame = placement(file, ref_arg(&curve.args, 1)?)?;
    let radius = curve.args.get(2)?.as_f64()?;
    let (c, x, y) = (
        frame.col(3).truncate(),
        frame.col(0).truncate(),
        frame.col(1).truncate(),
    );
    let angle = |p: DVec3| {
        let d = p - c;
        d.dot(y).atan2(d.dot(x))
    };
    let ccw = (angle(v2) - angle(v1)).rem_euclid(TAU);
    let ccw = if ccw < 1e-9 { TAU } else { ccw };
    let (from, sweep) = if forward {
        (angle(v1), ccw)
    } else {
        (angle(v2), -ccw)
    };
    let steps = ((sweep.abs() / ARC_STEP).ceil() as usize).max(2);
    Some(
        (0..steps)
            .map(|k| {
                let t = from + sweep * k as f64 / steps as f64;
                c + (x * t.cos() + y * t.sin()) * radius
            })
            .collect(),
    )
}

/// Samples a `B_SPLINE_CURVE_WITH_KNOTS` edge over its full parameter range. The range must start
/// and end at the edge's vertices, which is how an edge curve is written.
fn curve_edge(
    file: &StepFile,
    curve: &Entity,
    start: DVec3,
    end: DVec3,
    forward: bool,
    tol: f64,
) -> Option<Vec<DVec3>> {
    let c = BCurve::read(file, &curve.args)?;
    let (t0, t1) = c.axis.domain();
    let (from, to) = if forward { (t0, t1) } else { (t1, t0) };
    if (c.eval(from) - start).length() > tol || (c.eval(to) - end).length() > tol {
        return None;
    }
    Some(
        (0..CURVE_SAMPLES)
            .map(|k| c.eval(from + (to - from) * k as f64 / CURVE_SAMPLES as f64))
            .collect(),
    )
}

/// The vertices of a face's single outer loop, in loop order, when every edge is a straight line
/// or curve with a vertex at each end.
fn outer_loop_vertices(file: &StepFile, loop_id: u32) -> Option<Vec<DVec3>> {
    let edge_loop = file.entity(loop_id)?;
    if edge_loop.name != "EDGE_LOOP" {
        return None;
    }
    let mut points = Vec::new();
    for oe in edge_loop.args.get(1)?.as_list()? {
        let oriented = file.entity(ref_of(oe)?)?;
        if oriented.name != "ORIENTED_EDGE" {
            return None;
        }
        let forward = is_true(oriented.args.get(4));
        let edge = file.entity(ref_arg(&oriented.args, 3)?)?;
        if edge.name != "EDGE_CURVE" {
            return None;
        }
        let (v1, v2) = (ref_arg(&edge.args, 1)?, ref_arg(&edge.args, 2)?);
        points.push(vertex_point(file, if forward { v1 } else { v2 })?);
    }
    Some(points)
}

/// The argument list of a B-spline surface, in the order of `B_SPLINE_SURFACE_WITH_KNOTS`, and its
/// weights when it is rational. A complex entity's parts are joined into one list.
/// Surface weights: one row per `u` control point, with one weight per `v` control point.
type Weights = Vec<Vec<f64>>;

fn surface_parts(file: &StepFile, id: u32) -> Option<(Vec<Param>, Option<Weights>)> {
    let entity = file.entity(id)?;
    if entity.name == "B_SPLINE_SURFACE_WITH_KNOTS" {
        return Some((entity.args.clone(), None));
    }
    if !entity.name.is_empty() {
        return None;
    }
    let part = |name: &str| {
        entity.args.iter().find_map(|p| match p {
            Param::Typed(n, args) if n == name => Some(args),
            _ => None,
        })
    };
    let base = part("B_SPLINE_SURFACE")?;
    let knots = part("B_SPLINE_SURFACE_WITH_KNOTS")?;
    let weights = match part("RATIONAL_B_SPLINE_SURFACE") {
        Some(args) => Some(
            args.first()?
                .as_list()?
                .iter()
                .map(|row| {
                    row.as_list()?
                        .iter()
                        .map(Param::as_f64)
                        .collect::<Option<Vec<_>>>()
                })
                .collect::<Option<Vec<_>>>()?,
        ),
        None => None,
    };
    let args = base.iter().chain(knots.iter()).cloned().collect();
    Some((args, weights))
}

/// The coordinates of `CARTESIAN_POINT` `id`.
fn cartesian(file: &StepFile, id: u32) -> Option<DVec3> {
    let point = file.entity(id)?;
    if point.name != "CARTESIAN_POINT" {
        return None;
    }
    let c: Vec<f64> = point
        .args
        .get(1)?
        .as_list()?
        .iter()
        .map(Param::as_f64)
        .collect::<Option<_>>()?;
    match c[..] {
        [x, y, z] => Some(DVec3::new(x, y, z)),
        _ => None,
    }
}

/// The knots of one parameter direction: a degree, and the knot vector with multiplicities
/// expanded.
struct Axis {
    degree: usize,
    knots: Vec<f64>,
}

impl Axis {
    /// Number of control points (basis functions) in this direction.
    fn count(&self) -> usize {
        self.knots.len() - self.degree - 1
    }

    /// The parameter range of the surface in this direction.
    fn domain(&self) -> (f64, f64) {
        let k = &self.knots;
        (k[self.degree], k[k.len() - self.degree - 1])
    }

    /// Values of all B-spline basis functions at `t` (Cox-de Boor). The last knot span includes
    /// the end of the domain.
    fn basis(&self, t: f64) -> Vec<f64> {
        let k = &self.knots;
        let (_, end) = self.domain();
        let mut n: Vec<f64> = (0..k.len() - 1)
            .map(|i| {
                let (a, b) = (k[i], k[i + 1]);
                let inside = (a <= t && t < b) || (t == end && b == end && a < b);
                if inside {
                    1.0
                } else {
                    0.0
                }
            })
            .collect();
        for d in 1..=self.degree {
            let len = k.len() - 1 - d;
            n = (0..len)
                .map(|i| {
                    let left = match k[i + d] - k[i] {
                        den if den > 0.0 => (t - k[i]) / den * n[i],
                        _ => 0.0,
                    };
                    let right = match k[i + d + 1] - k[i + 1] {
                        den if den > 0.0 => (k[i + d + 1] - t) / den * n[i + 1],
                        _ => 0.0,
                    };
                    left + right
                })
                .collect();
        }
        n
    }
}

/// A B-spline surface: one axis per parameter direction, control points indexed `[u][v]`, and
/// weights of the same shape when the surface is rational.
struct BSpline {
    u: Axis,
    v: Axis,
    control: Vec<Vec<DVec3>>,
    weights: Option<Weights>,
}

impl BSpline {
    /// Reads the arguments of `B_SPLINE_SURFACE_WITH_KNOTS`: name, degrees, control points,
    /// surface form, closure and self-intersection flags, multiplicities, knots, and knot spec.
    fn read(file: &StepFile, args: &[Param], weights: Option<Weights>) -> Option<Self> {
        let u = Axis {
            degree: args.get(1)?.as_f64()? as usize,
            knots: expand(args.get(8)?, args.get(10)?)?,
        };
        let v = Axis {
            degree: args.get(2)?.as_f64()? as usize,
            knots: expand(args.get(9)?, args.get(11)?)?,
        };
        if u.knots.len() < u.degree + 2 || v.knots.len() < v.degree + 2 {
            return None;
        }
        let control: Vec<Vec<DVec3>> = args
            .get(3)?
            .as_list()?
            .iter()
            .map(|row| {
                row.as_list()?
                    .iter()
                    .map(|p| cartesian(file, ref_of(p)?))
                    .collect::<Option<Vec<_>>>()
            })
            .collect::<Option<_>>()?;
        if control.len() != u.count() || control.iter().any(|r| r.len() != v.count()) {
            return None;
        }
        if let Some(w) = &weights {
            if w.len() != u.count() || w.iter().any(|r| r.len() != v.count()) {
                return None;
            }
        }
        Some(Self {
            u,
            v,
            control,
            weights,
        })
    }

    /// The surface point at (u, v). A rational surface divides by the weighted sum of its basis
    /// functions.
    fn eval(&self, u: f64, v: f64) -> DVec3 {
        let (bu, bv) = (self.u.basis(u), self.v.basis(v));
        let mut p = DVec3::ZERO;
        let mut total = 0.0;
        for (i, row) in self.control.iter().enumerate() {
            for (j, c) in row.iter().enumerate() {
                let w = self.weights.as_ref().map_or(1.0, |w| w[i][j]);
                let b = bu[i] * bv[j] * w;
                p += *c * b;
                total += b;
            }
        }
        if self.weights.is_some() && total != 0.0 {
            p / total
        } else {
            p
        }
    }

    /// The four corners of the parameter domain, as points on the surface.
    fn corners(&self) -> [DVec3; 4] {
        let (u0, u1) = self.u.domain();
        let (v0, v1) = self.v.domain();
        [
            self.eval(u0, v0),
            self.eval(u1, v0),
            self.eval(u1, v1),
            self.eval(u0, v1),
        ]
    }

    /// A length scale for tolerances: the largest coordinate at the domain's corners, at least 1.
    fn scale(&self) -> f64 {
        self.corners()
            .iter()
            .flat_map(|c| [c.x.abs(), c.y.abs(), c.z.abs()])
            .fold(1.0, f64::max)
    }

    /// Surface points on a regular grid over the domain, with their (u, v), for seeding the
    /// inverse projection.
    fn seeds(&self) -> Vec<(f64, f64, DVec3)> {
        let (u0, u1) = self.u.domain();
        let (v0, v1) = self.v.domain();
        let n = SEED_CELLS;
        let mut out = Vec::with_capacity((n + 1) * (n + 1));
        for j in 0..=n {
            let v = v0 + (v1 - v0) * j as f64 / n as f64;
            for i in 0..=n {
                let u = u0 + (u1 - u0) * i as f64 / n as f64;
                out.push((u, v, self.eval(u, v)));
            }
        }
        out
    }

    /// The (u, v) whose surface point is `p`, found by a Gauss-Newton search from the nearest seed.
    /// Returns `None` when the closest point is further than `tol`, meaning `p` is not on the
    /// surface.
    fn inverse(&self, p: DVec3, seeds: &[(f64, f64, DVec3)], tol: f64) -> Option<(f64, f64)> {
        let &(mut u, mut v, _) = seeds.iter().min_by(|a, b| {
            (a.2 - p)
                .length_squared()
                .total_cmp(&(b.2 - p).length_squared())
        })?;
        let (u0, u1) = self.u.domain();
        let (v0, v1) = self.v.domain();
        let hu = (u1 - u0) * 1e-6;
        let hv = (v1 - v0) * 1e-6;
        for _ in 0..NEWTON_STEPS {
            let r = self.eval(u, v) - p;
            let (ua, ub) = ((u + hu).min(u1), (u - hu).max(u0));
            let (va, vb) = ((v + hv).min(v1), (v - hv).max(v0));
            let su = (self.eval(ua, v) - self.eval(ub, v)) / (ua - ub).max(f64::MIN_POSITIVE);
            let sv = (self.eval(u, va) - self.eval(u, vb)) / (va - vb).max(f64::MIN_POSITIVE);
            let (a, b, c) = (su.dot(su), su.dot(sv), sv.dot(sv));
            let (g0, g1) = (su.dot(r), sv.dot(r));
            let det = a * c - b * b;
            if det <= 1e-24 * (a * c).max(1e-300) {
                break;
            }
            let du = -(c * g0 - b * g1) / det;
            let dv = -(a * g1 - b * g0) / det;
            u = (u + du).clamp(u0, u1);
            v = (v + dv).clamp(v0, v1);
            if du.abs() + dv.abs() <= 1e-13 * ((u1 - u0) + (v1 - v0)) {
                break;
            }
        }
        ((self.eval(u, v) - p).length() <= tol).then_some((u, v))
    }
}

/// A B-spline edge curve: one axis, and control points. Rational curves are not read.
struct BCurve {
    axis: Axis,
    control: Vec<DVec3>,
}

impl BCurve {
    /// Reads the arguments of `B_SPLINE_CURVE_WITH_KNOTS`: name, degree, control points, curve
    /// form, closure and self-intersection flags, multiplicities, knots, and knot spec.
    fn read(file: &StepFile, args: &[Param]) -> Option<Self> {
        let axis = Axis {
            degree: args.get(1)?.as_f64()? as usize,
            knots: expand(args.get(6)?, args.get(7)?)?,
        };
        if axis.knots.len() < axis.degree + 2 {
            return None;
        }
        let control = args
            .get(2)?
            .as_list()?
            .iter()
            .map(|p| cartesian(file, ref_of(p)?))
            .collect::<Option<Vec<_>>>()?;
        if control.len() != axis.count() {
            return None;
        }
        Some(Self { axis, control })
    }

    fn eval(&self, t: f64) -> DVec3 {
        self.axis
            .basis(t)
            .iter()
            .zip(&self.control)
            .fold(DVec3::ZERO, |acc, (b, c)| acc + *c * *b)
    }
}

/// The knot vector given by `multiplicities` and `knots`, with each knot repeated as often as its
/// multiplicity says.
fn expand(multiplicities: &Param, knots: &Param) -> Option<Vec<f64>> {
    let m = multiplicities.as_list()?;
    let k = knots.as_list()?;
    if m.len() != k.len() {
        return None;
    }
    let mut out = Vec::new();
    for (mi, ki) in m.iter().zip(k) {
        let count = mi.as_f64()? as usize;
        let value = ki.as_f64()?;
        out.extend(std::iter::repeat_n(value, count));
    }
    Some(out)
}

/// Twice the signed area of the triangle (a, b, c) is `cross2(b - a, c - a)`; this is the cross
/// product's z component.
fn cross2(a: DVec2, b: DVec2) -> f64 {
    a.x * b.y - a.y * b.x
}

fn bounds_2d(tri: &[DVec2; 3]) -> (DVec2, DVec2) {
    let min = tri[0].min(tri[1]).min(tri[2]);
    let max = tri[0].max(tri[1]).max(tri[2]);
    (min, max)
}

/// Clips a convex polygon to a counter-clockwise triangle (Sutherland-Hodgman). Points on the
/// boundary are kept.
fn clip_convex(subject: &[DVec2; 4], clip: &[DVec2; 3]) -> Vec<DVec2> {
    let mut out: Vec<DVec2> = subject.to_vec();
    for k in 0..3 {
        let (a, b) = (clip[k], clip[(k + 1) % 3]);
        let side = |p: DVec2| cross2(b - a, p - a);
        let input = std::mem::take(&mut out);
        let n = input.len();
        for i in 0..n {
            let cur = input[i];
            let prev = input[(i + n - 1) % n];
            let (sc, sp) = (side(cur), side(prev));
            if sc >= 0.0 {
                if sp < 0.0 {
                    out.push(crossing(prev, cur, sp, sc));
                }
                out.push(cur);
            } else if sp >= 0.0 {
                out.push(crossing(prev, cur, sp, sc));
            }
        }
        if out.is_empty() {
            break;
        }
    }
    out
}

/// The point where the segment from `prev` to `cur` crosses the clip edge, given the signed sides.
fn crossing(prev: DVec2, cur: DVec2, sp: f64, sc: f64) -> DVec2 {
    let t = sp / (sp - sc);
    prev + (cur - prev) * t
}
