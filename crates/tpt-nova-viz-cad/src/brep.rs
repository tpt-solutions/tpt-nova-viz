// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tessellation of B-rep faces in STEP files.
//!
//! Three surfaces are tessellated. A `PLANE` face has one outer loop of straight `LINE` edges and
//! no holes. A `CYLINDRICAL_SURFACE` or `CONICAL_SURFACE` face has one outer loop of `LINE` and
//! `CIRCLE` edges and no holes; a band between two full circles is zippered into a strip, and other loops are
//! triangulated in the cylinder's flat (angle, height) domain. Each such face becomes one mesh,
//! as a tessellated face does. Any other face is skipped and counted, so the result says what was
//! left out.
//!
//! The triangulation is behind [`CadTessellationDriver`], so another tessellator can replace it.
//! The default, [`EarClipTessellator`], clips ears from a polygon, so it handles concave outlines
//! but not holes, which the face reader skips.
use crate::assembly::placement;
use crate::step::{Param, StepFile};
use std::f64::consts::TAU;
use tpt_nova_viz_core::{DVec2, DVec3};

/// Largest angle between sampled points on a circular edge, in radians.
const ARC_STEP: f64 = 5.0 * std::f64::consts::PI / 180.0;

/// Triangulates the boundary of one face.
pub trait CadTessellationDriver: Send + Sync {
    /// Name used in logs and in the docs.
    fn name(&self) -> &'static str;

    /// Triangles over a simple polygon, given its boundary in order and the normal it turns
    /// counter-clockwise about. Each triangle is a triple of indices into `polygon`. Returns
    /// `None` when the polygon cannot be triangulated.
    fn triangulate(&self, polygon: &[DVec3], normal: DVec3) -> Option<Vec<[usize; 3]>>;
}

/// Clips ears from the polygon until a triangle is left. Works in the plane of the polygon, so a
/// concave outline is handled. O(n^3), which is fine for the faces of a typical part.
#[derive(Debug, Clone, Copy, Default)]
pub struct EarClipTessellator;

/// Cross products at or below this are treated as collinear.
const EPS: f64 = 1e-12;

impl CadTessellationDriver for EarClipTessellator {
    fn name(&self) -> &'static str {
        "ear_clip"
    }

    fn triangulate(&self, polygon: &[DVec3], normal: DVec3) -> Option<Vec<[usize; 3]>> {
        let n = polygon.len();
        if n < 3 {
            return None;
        }
        let normal = normal.normalize_or_zero();
        if normal == DVec3::ZERO {
            return None;
        }
        // An orthonormal basis of the plane, with `v = normal x u`, so counter-clockwise in
        // (u, v) is counter-clockwise about the normal.
        let helper = if normal.x.abs() < 0.9 {
            DVec3::X
        } else {
            DVec3::Y
        };
        let u = normal.cross(helper).normalize();
        let v = normal.cross(u);
        let p: Vec<DVec2> = polygon
            .iter()
            .map(|q| DVec2::new(q.dot(u), q.dot(v)))
            .collect();

        let mut ring: Vec<usize> = (0..n).collect();
        let mut tris = Vec::with_capacity(n - 2);
        while ring.len() > 3 {
            let m = ring.len();
            let ear = (0..m).find(|&i| {
                let (a, b, c) = (ring[(i + m - 1) % m], ring[i], ring[(i + 1) % m]);
                convex(p[a], p[b], p[c])
                    && !ring
                        .iter()
                        .any(|&k| k != a && k != b && k != c && inside(p[k], p[a], p[b], p[c]))
            })?;
            let (a, b, c) = (ring[(ear + m - 1) % m], ring[ear], ring[(ear + 1) % m]);
            tris.push([a, b, c]);
            ring.remove(ear);
        }
        // The last triangle must have area too, or the outline was degenerate.
        if !convex(p[ring[0]], p[ring[1]], p[ring[2]]) {
            return None;
        }
        tris.push([ring[0], ring[1], ring[2]]);
        Some(tris)
    }
}

fn cross2(a: DVec2, b: DVec2) -> f64 {
    a.x * b.y - a.y * b.x
}

/// Whether the corner `b` turns left (counter-clockwise), so it can be clipped.
fn convex(a: DVec2, b: DVec2, c: DVec2) -> bool {
    cross2(b - a, c - b) > EPS
}

/// Whether `p` is inside or on the counter-clockwise triangle `a, b, c`.
fn inside(p: DVec2, a: DVec2, b: DVec2, c: DVec2) -> bool {
    cross2(b - a, p - a) >= -EPS && cross2(c - b, p - b) >= -EPS && cross2(a - c, p - c) >= -EPS
}

/// A planar face ready for meshing: its outline in order, and triangles over it (1-based, as
/// `build_mesh` reads them).
pub(crate) struct BrepFace {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) points: Vec<DVec3>,
    pub(crate) tris: Vec<[i64; 3]>,
}

/// The faces that were tessellated, and how many were skipped.
pub(crate) struct BrepFaces {
    pub(crate) faces: Vec<BrepFace>,
    pub(crate) skipped: usize,
}

/// Reads every `ADVANCED_FACE` of the file and tessellates the planar ones with `tessellator`.
pub(crate) fn brep_faces(file: &StepFile, tessellator: &dyn CadTessellationDriver) -> BrepFaces {
    let mut out = BrepFaces {
        faces: Vec::new(),
        skipped: 0,
    };
    for (id, args) in file.find_all_with_ids("ADVANCED_FACE") {
        match planar_face(file, args, tessellator)
            .or_else(|| cylindrical_face(file, args, tessellator))
        {
            Some((name, points, tris)) => out.faces.push(BrepFace {
                id,
                name,
                points,
                tris,
            }),
            None => out.skipped += 1,
        }
    }
    out
}

type Face = (String, Vec<DVec3>, Vec<[i64; 3]>);

fn planar_face(
    file: &StepFile,
    args: &[Param],
    tessellator: &dyn CadTessellationDriver,
) -> Option<Face> {
    let name = args.first()?.as_str().unwrap_or("").to_owned();
    // One outer bound and no holes.
    let mut outer = None;
    for bound in args.get(1)?.as_list()? {
        let entity = file.entity(ref_of(bound)?)?;
        match entity.name.as_str() {
            "FACE_OUTER_BOUND" if outer.is_none() => outer = Some(entity),
            _ => return None,
        }
    }
    let outer = outer?;
    let loop_orientation = is_true(outer.args.get(2));
    let surface = file.entity(ref_arg(args, 2)?)?;
    if surface.name != "PLANE" {
        return None;
    }
    let same_sense = is_true(args.get(3));

    let edge_loop = file.entity(ref_arg(&outer.args, 1)?)?;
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
        let curve = file.entity(ref_arg(&edge.args, 3)?)?;
        if curve.name != "LINE" {
            return None;
        }
        let (v1, v2) = (ref_arg(&edge.args, 1)?, ref_arg(&edge.args, 2)?);
        points.push(vertex_point(file, if forward { v1 } else { v2 })?);
    }
    if !loop_orientation {
        points.reverse();
    }
    if points.len() < 3 {
        return None;
    }

    let normal = newell_normal(&points);
    let triangles = tessellator.triangulate(&points, normal)?;
    let tris = triangles
        .into_iter()
        .map(|[a, b, c]| {
            let t = if same_sense { [a, b, c] } else { [a, c, b] };
            t.map(|i| i as i64 + 1)
        })
        .collect();
    Some((name, points, tris))
}

/// A run of sampled points along one oriented edge of a loop.
struct EdgeSamples {
    points: Vec<DVec3>,
    /// Whether the edge is a circle.
    circle: bool,
    /// Whether the samples go all the way round a circle, so the last point joins the first.
    closed: bool,
}

/// A face on a `CYLINDRICAL_SURFACE` or `CONICAL_SURFACE` with one outer loop of `LINE` and
/// `CIRCLE` edges. A cone is tessellated the same way, since its rings are still centred on the
/// axis; a frustum band between two circles is the zipper case.
///
/// Where the loop is a band between two full circles, the two rings are joined by a zipper strip,
/// which keeps the triangles between the rings. Any other loop is triangulated in the flat
/// (angle, height) domain of the cylinder, with the angle unwrapped along the loop. Either way,
/// the triangles use sampled points on the boundary, and each one is turned to face outward when
/// `same_sense` holds, and inward otherwise.
fn cylindrical_face(
    file: &StepFile,
    args: &[Param],
    tess: &dyn CadTessellationDriver,
) -> Option<Face> {
    let name = args.first()?.as_str().unwrap_or("").to_owned();
    let mut outer = None;
    for bound in args.get(1)?.as_list()? {
        let entity = file.entity(ref_of(bound)?)?;
        match entity.name.as_str() {
            "FACE_OUTER_BOUND" if outer.is_none() => outer = Some(entity),
            _ => return None,
        }
    }
    let loop_id = ref_arg(&outer?.args, 1)?;
    let surface = file.entity(ref_arg(args, 2)?)?;
    if !matches!(
        surface.name.as_str(),
        "CYLINDRICAL_SURFACE" | "CONICAL_SURFACE"
    ) {
        return None;
    }
    let frame = placement(file, ref_arg(&surface.args, 1)?)?;
    let (origin, x, y, z) = (
        frame.col(3).truncate(),
        frame.col(0).truncate(),
        frame.col(1).truncate(),
        frame.col(2).truncate(),
    );
    let same_sense = is_true(args.get(3));
    let edges = loop_samples(file, loop_id)?;

    let (points, tris) = match edges.iter().filter(|e| e.circle).collect::<Vec<_>>()[..] {
        [a, b] if a.closed && b.closed => band(a, b, origin, x, y)?,
        _ => {
            let points: Vec<DVec3> = edges
                .iter()
                .flat_map(|e| e.points.iter().copied())
                .collect();
            if points.len() < 3 {
                return None;
            }
            let uv = unwrapped_uv(&points, origin, x, y, z);
            let triangles = tess.triangulate(&uv, newell_normal(&uv))?;
            (points, triangles)
        }
    };

    // Face outward (or inward) by the radial direction at each triangle's centre.
    let sense = if same_sense { 1.0 } else { -1.0 };
    let tris = tris
        .into_iter()
        .map(|[a, b, c]| {
            let (pa, pb, pc) = (points[a], points[b], points[c]);
            let normal = (pb - pa).cross(pc - pa);
            let centre = (pa + pb + pc) / 3.0;
            let d = centre - origin;
            let radial = d - z * d.dot(z);
            let t = if normal.dot(radial) * sense < 0.0 {
                [a, c, b]
            } else {
                [a, b, c]
            };
            t.map(|i| i as i64 + 1)
        })
        .collect();
    Some((name, points, tris))
}

/// The cylinder's (angle, height) for each point, with the angle unwrapped along the list.
fn unwrapped_uv(points: &[DVec3], origin: DVec3, x: DVec3, y: DVec3, z: DVec3) -> Vec<DVec3> {
    let mut uv = Vec::with_capacity(points.len());
    let mut unwrapped = 0.0;
    let mut previous: Option<f64> = None;
    for p in points {
        let d = *p - origin;
        let raw = d.dot(y).atan2(d.dot(x));
        unwrapped = match previous {
            None => raw,
            Some(prev) => unwrapped + wrap_angle(raw - prev),
        };
        previous = Some(raw);
        uv.push(DVec3::new(unwrapped, d.dot(z), 0.0));
    }
    uv
}

/// Zipper strip between two closed rings. Returns the points of both rings and the triangles.
///
/// The rings are put in the same direction and aligned in angle. Then the strip advances along
/// whichever ring has the smaller next angle, so each triangle spans one sample of each ring.
fn band(
    a: &EdgeSamples,
    b: &EdgeSamples,
    origin: DVec3,
    x: DVec3,
    y: DVec3,
) -> Option<(Vec<DVec3>, Vec<[usize; 3]>)> {
    if a.points.len() < 3 || b.points.len() < 3 {
        return None;
    }
    let ring = |pts: &[DVec3]| -> Vec<f64> {
        let mut out = Vec::new();
        let mut unwrapped = 0.0;
        let mut previous: Option<f64> = None;
        for p in pts {
            let d = *p - origin;
            let raw = d.dot(y).atan2(d.dot(x));
            unwrapped = match previous {
                None => raw,
                Some(prev) => unwrapped + wrap_angle(raw - prev),
            };
            previous = Some(raw);
            out.push(unwrapped);
        }
        out
    };
    // Put both rings in the direction of increasing angle.
    let mut pa = a.points.clone();
    let mut pb = b.points.clone();
    if ring_turn(&pa, origin, x, y) < 0.0 {
        pa.reverse();
    }
    if ring_turn(&pb, origin, x, y) < 0.0 {
        pb.reverse();
    }
    let mut ua = ring(&pa);
    let mut ub = ring(&pb);
    // Align the second ring's angle with the first's.
    let shift = wrap_angle(ub[0] - ua[0]) - (ub[0] - ua[0]);
    for u in &mut ub {
        *u += shift;
    }
    // Close each ring with a repeat of its first point, one turn on.
    let (na, nb) = (pa.len(), pb.len());
    let ia: Vec<usize> = (0..na).chain(std::iter::once(0)).collect();
    let ib: Vec<usize> = (0..nb).map(|k| na + k).chain(std::iter::once(na)).collect();
    ua.push(ua[0] + TAU);
    ub.push(ub[0] + TAU);

    let mut tris = Vec::new();
    let (mut i, mut j) = (0, 0);
    let (edges_a, edges_b) = (na, nb);
    while i < edges_a || j < edges_b {
        let advance_a = i < edges_a && (j >= edges_b || ua[i + 1] <= ub[j + 1]);
        if advance_a {
            tris.push([ia[i], ia[i + 1], ib[j]]);
            i += 1;
        } else {
            tris.push([ia[i], ib[j + 1], ib[j]]);
            j += 1;
        }
    }
    let mut points = pa;
    points.extend(pb);
    Some((points, tris))
}

/// The total angle a closed ring turns through, in radians: +2 pi when it goes counter-clockwise
/// about the axis, -2 pi when clockwise.
fn ring_turn(pts: &[DVec3], origin: DVec3, x: DVec3, y: DVec3) -> f64 {
    let angle = |p: DVec3| {
        let d = p - origin;
        d.dot(y).atan2(d.dot(x))
    };
    let steps: f64 = pts
        .windows(2)
        .map(|w| wrap_angle(angle(w[1]) - angle(w[0])))
        .sum();
    steps + wrap_angle(angle(pts[0]) - angle(pts[pts.len() - 1]))
}

/// Wraps an angle difference into (-pi, pi].
fn wrap_angle(a: f64) -> f64 {
    let r = a.rem_euclid(TAU);
    if r > std::f64::consts::PI {
        r - TAU
    } else {
        r
    }
}

/// Samples the outer loop `loop_id` in traversal order, one run of points per oriented edge.
/// Lines contribute their start point, and circles their arc.
fn loop_samples(file: &StepFile, loop_id: u32) -> Option<Vec<EdgeSamples>> {
    let edge_loop = file.entity(loop_id)?;
    if edge_loop.name != "EDGE_LOOP" {
        return None;
    }
    let mut out = Vec::new();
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
        let curve = file.entity(ref_arg(&edge.args, 3)?)?;
        let start = if forward { v1 } else { v2 };
        match curve.name.as_str() {
            "LINE" => out.push(EdgeSamples {
                points: vec![start],
                circle: false,
                closed: false,
            }),
            "CIRCLE" => {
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
                // Counter-clockwise from v1 to v2 about the circle's own axis.
                let ccw = (angle(v2) - angle(v1)).rem_euclid(TAU);
                let closed = ccw < 1e-9;
                let ccw = if closed { TAU } else { ccw };
                let (from, sweep) = if forward {
                    (angle(v1), ccw)
                } else {
                    (angle(v2), -ccw)
                };
                let steps = ((sweep.abs() / ARC_STEP).ceil() as usize).max(2);
                let points = (0..steps)
                    .map(|k| {
                        let t = from + sweep * k as f64 / steps as f64;
                        c + (x * t.cos() + y * t.sin()) * radius
                    })
                    .collect();
                out.push(EdgeSamples {
                    points,
                    circle: true,
                    closed,
                });
            }
            _ => return None,
        }
    }
    Some(out)
}

/// The coordinates of `VERTEX_POINT` `id`.
pub(crate) fn vertex_point(file: &StepFile, id: u32) -> Option<DVec3> {
    let vertex = file.entity(id)?;
    if vertex.name != "VERTEX_POINT" {
        return None;
    }
    let point = file.entity(ref_arg(&vertex.args, 1)?)?;
    if point.name != "CARTESIAN_POINT" {
        return None;
    }
    let coords = point.args.get(1)?.as_list()?;
    let c: Vec<f64> = coords.iter().map(Param::as_f64).collect::<Option<_>>()?;
    match c[..] {
        [x, y, z] => Some(DVec3::new(x, y, z)),
        _ => None,
    }
}

/// Newell's method: the normal of a planar polygon, turning counter-clockwise about it.
fn newell_normal(points: &[DVec3]) -> DVec3 {
    let mut n = DVec3::ZERO;
    for (i, p) in points.iter().enumerate() {
        n += p.cross(points[(i + 1) % points.len()]);
    }
    n
}

fn ref_of(p: &Param) -> Option<u32> {
    match p {
        Param::Ref(r) => Some(*r),
        _ => None,
    }
}

fn ref_arg(args: &[Param], i: usize) -> Option<u32> {
    ref_of(args.get(i)?)
}

fn is_true(p: Option<&Param>) -> bool {
    matches!(p, Some(Param::Enum(n)) if n == "T")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area2(poly: &[DVec2], tris: &[[usize; 3]]) -> f64 {
        tris.iter()
            .map(|t| cross2(poly[t[1]] - poly[t[0]], poly[t[2]] - poly[t[0]]))
            .sum()
    }

    #[test]
    fn convex_square_becomes_two_triangles_with_the_square_area() {
        let square = [
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(2.0, 0.0, 0.0),
            DVec3::new(2.0, 2.0, 0.0),
            DVec3::new(0.0, 2.0, 0.0),
        ];
        let tris = EarClipTessellator.triangulate(&square, DVec3::Z).unwrap();
        assert_eq!(tris.len(), 2);
        let poly: Vec<DVec2> = square.iter().map(|p| DVec2::new(p.x, p.y)).collect();
        assert!((area2(&poly, &tris) - 8.0).abs() < 1e-9);
    }

    #[test]
    fn concave_l_shape_is_triangulated_without_covering_the_notch() {
        // An L: the notch at (1, 1) to (2, 2) is outside the shape.
        let l = [
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(2.0, 0.0, 0.0),
            DVec3::new(2.0, 1.0, 0.0),
            DVec3::new(1.0, 1.0, 0.0),
            DVec3::new(1.0, 2.0, 0.0),
            DVec3::new(0.0, 2.0, 0.0),
        ];
        let tris = EarClipTessellator.triangulate(&l, DVec3::Z).unwrap();
        assert_eq!(tris.len(), 4);
        let poly: Vec<DVec2> = l.iter().map(|p| DVec2::new(p.x, p.y)).collect();
        // The L has area 3.
        assert!((area2(&poly, &tris) / 2.0 - 3.0).abs() < 1e-9);
    }

    #[test]
    fn the_normal_sets_the_winding_of_the_triangles() {
        let square = [
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(2.0, 0.0, 0.0),
            DVec3::new(2.0, 2.0, 0.0),
            DVec3::new(0.0, 2.0, 0.0),
        ];
        assert!((newell_normal(&square) - DVec3::new(0.0, 0.0, 8.0)).length() < 1e-9);
    }

    #[test]
    fn degenerate_input_is_rejected() {
        let line = [DVec3::ZERO, DVec3::X, DVec3::new(2.0, 0.0, 0.0)];
        assert!(EarClipTessellator.triangulate(&line, DVec3::Z).is_none());
        assert!(EarClipTessellator
            .triangulate(&line[..2], DVec3::Z)
            .is_none());
    }
}
