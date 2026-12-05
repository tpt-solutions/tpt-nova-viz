// SPDX-License-Identifier: MIT OR Apache-2.0
//! Measurement accuracy against analytic values, both near the origin and 1,000 km away.
use std::f64::consts::PI;
use tpt_nova_viz_core::DVec3;
use tpt_nova_viz_measure::{angle_three_point, circle_radius, polygon_area, triangle_mesh_volume};

/// A far-from-origin offset, in metres (1,000 km east, 2,000 km south, 3 km up).
const FAR: DVec3 = DVec3::new(1.0e6, -2.0e6, 3.0e3);

/// Axis-aligned box as 12 outward-facing triangles.
fn box_mesh(min: DVec3, max: DVec3) -> Vec<[DVec3; 3]> {
    let c = |x: bool, y: bool, z: bool| {
        DVec3::new(
            if x { max.x } else { min.x },
            if y { max.y } else { min.y },
            if z { max.z } else { min.z },
        )
    };
    let quads: [([DVec3; 4], DVec3); 6] = [
        (
            [
                c(false, false, false),
                c(false, true, false),
                c(false, true, true),
                c(false, false, true),
            ],
            DVec3::NEG_X,
        ),
        (
            [
                c(true, false, false),
                c(true, false, true),
                c(true, true, true),
                c(true, true, false),
            ],
            DVec3::X,
        ),
        (
            [
                c(false, false, false),
                c(false, false, true),
                c(true, false, true),
                c(true, false, false),
            ],
            DVec3::NEG_Y,
        ),
        (
            [
                c(false, true, false),
                c(true, true, false),
                c(true, true, true),
                c(false, true, true),
            ],
            DVec3::Y,
        ),
        (
            [
                c(false, false, false),
                c(true, false, false),
                c(true, true, false),
                c(false, true, false),
            ],
            DVec3::NEG_Z,
        ),
        (
            [
                c(false, false, true),
                c(false, true, true),
                c(true, true, true),
                c(true, false, true),
            ],
            DVec3::Z,
        ),
    ];
    let mut tris = Vec::new();
    for (q, outward) in quads {
        for mut t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
            if (t[1] - t[0]).cross(t[2] - t[0]).dot(outward) < 0.0 {
                t.swap(1, 2);
            }
            tris.push(t);
        }
    }
    tris
}

fn assert_close(actual: f64, expected: f64, rel_tol: f64, what: &str) {
    let err = (actual - expected).abs() / expected.abs().max(1e-30);
    assert!(
        err <= rel_tol,
        "{what}: got {actual}, expected {expected} (relative error {err:e})"
    );
}

#[test]
fn right_angle_is_exact_near_the_origin_and_far_away() {
    for offset in [DVec3::ZERO, FAR] {
        let v = offset;
        let a = angle_three_point(v + DVec3::X, v, v + DVec3::Y).unwrap();
        assert!((a - PI / 2.0).abs() < 1e-9, "offset {offset:?}: {a}");
    }
}

#[test]
fn square_area_is_exact_far_from_the_origin() {
    let sq = |o: DVec3| {
        vec![
            o,
            o + DVec3::X * 2.0,
            o + DVec3::new(2.0, 2.0, 0.0),
            o + DVec3::Y * 2.0,
        ]
    };
    assert_close(
        polygon_area(&sq(DVec3::ZERO)).unwrap(),
        4.0,
        1e-12,
        "near origin",
    );
    assert_close(
        polygon_area(&sq(FAR)).unwrap(),
        4.0,
        1e-6,
        "far from origin",
    );
}

#[test]
fn circumradius_is_accurate_far_from_the_origin() {
    let centre = FAR;
    let r = 5.0;
    let p =
        |deg: f64| centre + DVec3::new(r * deg.to_radians().cos(), r * deg.to_radians().sin(), 0.0);
    let radius = circle_radius(p(0.0), p(120.0), p(240.0)).unwrap();
    assert_close(radius, r, 1e-6, "circumradius at 1,000 km");
}

#[test]
fn box_volume_near_the_origin() {
    let mesh = box_mesh(DVec3::ZERO, DVec3::splat(2.0));
    assert_close(
        triangle_mesh_volume(&mesh),
        8.0,
        1e-12,
        "2 m cube at origin",
    );
}

#[test]
fn box_volume_far_from_the_origin() {
    let mesh = box_mesh(FAR, FAR + DVec3::splat(2.0));
    assert_close(
        triangle_mesh_volume(&mesh),
        8.0,
        1e-6,
        "2 m cube at 1,000 km",
    );
}

#[test]
fn box_volume_far_with_fractional_coordinates() {
    let o = FAR + DVec3::new(0.1, 0.2, 0.3);
    let mesh = box_mesh(o, o + DVec3::new(2.37, 1.91, 0.73));
    let v = triangle_mesh_volume(&mesh);
    assert_close(v, 2.37 * 1.91 * 0.73, 1e-6, "fractional box at 1,000 km");
}

#[test]
fn fractional_rectangle_area_far_from_the_origin() {
    let o = FAR + DVec3::new(0.1, 0.2, 0.3);
    let rect = vec![
        o,
        o + DVec3::X * 2.37,
        o + DVec3::new(2.37, 1.91, 0.0),
        o + DVec3::Y * 1.91,
    ];
    assert_close(
        polygon_area(&rect).unwrap(),
        2.37 * 1.91,
        1e-6,
        "rectangle at 1,000 km",
    );
}
