// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tessellation of untrimmed B-spline faces, read from `B_SPLINE_SURFACE_WITH_KNOTS`.
//!
//! The surface is evaluated on a regular grid over its parameter domain, and the grid is split
//! into triangles. Rational surfaces, written as complex entities with `RATIONAL_B_SPLINE_SURFACE`
//! weights, are evaluated with those weights. A face is accepted only when the vertices of its
//! outer loop are exactly the four corners of that domain, which is how an untrimmed patch looks.
//! A trimmed patch, whose loop cuts into the domain, is skipped and counted.
use crate::brep::{is_true, ref_arg, ref_of, vertex_point, Face};
use crate::step::{Param, StepFile};
use tpt_nova_viz_core::DVec3;

/// Grid cells along each parameter direction.
const CELLS: usize = 24;

/// Reads an untrimmed B-spline face and returns its triangles, or `None` for any other face.
pub(crate) fn bspline_face(file: &StepFile, args: &[Param]) -> Option<Face> {
    let name = args.first()?.as_str().unwrap_or("").to_owned();
    let same_sense = is_true(args.get(3));
    let (surface_args, weights) = surface_parts(file, ref_arg(args, 2)?)?;
    let spline = BSpline::read(file, &surface_args, weights)?;

    // Trimmed faces have loops that do not match the domain's corners.
    let (u0, u1) = spline.u.domain();
    let (v0, v1) = spline.v.domain();
    let corners = [
        spline.eval(u0, v0),
        spline.eval(u1, v0),
        spline.eval(u1, v1),
        spline.eval(u0, v1),
    ];
    let scale = corners
        .iter()
        .flat_map(|c| [c.x.abs(), c.y.abs(), c.z.abs()])
        .fold(1.0, f64::max);
    let tol = 1e-6 * scale;
    let outer = outer_loop_vertices(file, args)?;
    let near = |a: &DVec3, b: &DVec3| (*a - *b).length() <= tol;
    if !outer.iter().all(|p| corners.iter().any(|c| near(c, p)))
        || !corners.iter().all(|c| outer.iter().any(|p| near(c, p)))
    {
        return None;
    }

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
    Some((name, points, tris))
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

/// The vertices of a face's single outer loop, in loop order.
fn outer_loop_vertices(file: &StepFile, args: &[Param]) -> Option<Vec<DVec3>> {
    let mut outer = None;
    for bound in args.get(1)?.as_list()? {
        let entity = file.entity(ref_of(bound)?)?;
        match entity.name.as_str() {
            "FACE_OUTER_BOUND" if outer.is_none() => outer = Some(entity),
            _ => return None,
        }
    }
    let edge_loop = file.entity(ref_arg(&outer?.args, 1)?)?;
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
