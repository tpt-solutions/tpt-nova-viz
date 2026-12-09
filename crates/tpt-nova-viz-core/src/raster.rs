// SPDX-License-Identifier: MIT OR Apache-2.0
//! Software line rasteriser for CPU overlays (measurement lines, annotation leaders).
//!
//! Points are projected with a view-projection matrix into pixel coordinates (x right, y down)
//! and drawn into an [`RgbaImage`]. Segments are clipped to the image first, so off-screen
//! endpoints cost nothing. Text and filled shapes are not handled here.
use crate::{DMat4, DVec2, DVec3, RgbaImage};

/// Projects a world point to pixel coordinates of a `width` × `height` image.
///
/// Returns `None` for points at or behind the eye (non-positive clip `w`).
pub fn project_to_pixels(view_proj: DMat4, p: DVec3, width: u32, height: u32) -> Option<DVec2> {
    let clip = view_proj * p.extend(1.0);
    if clip.w <= 0.0 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    Some(DVec2::new(
        (ndc.x * 0.5 + 0.5) * width as f64,
        (1.0 - (ndc.y * 0.5 + 0.5)) * height as f64,
    ))
}

/// Liang–Barsky clip of a segment to `[0, width] × [0, height]`.
fn clip_segment(a: DVec2, b: DVec2, width: f64, height: f64) -> Option<(DVec2, DVec2)> {
    let d = b - a;
    let mut t0 = 0.0f64;
    let mut t1 = 1.0f64;
    for (p, q) in [
        (-d.x, a.x),
        (d.x, width - a.x),
        (-d.y, a.y),
        (d.y, height - a.y),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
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
    }
    Some((a + d * t0, a + d * t1))
}

/// Dash pattern in pixels: `(on, off)`.
pub type Dash = (f64, f64);

/// Draws a segment between two pixel-space points, clipped to the image.
pub fn draw_line(img: &mut RgbaImage, a: DVec2, b: DVec2, rgba: [u8; 4], dash: Option<Dash>) {
    let (w, h) = (img.width as f64, img.height as f64);
    let Some((a, b)) = clip_segment(a, b, w, h) else {
        return;
    };
    let len = (b - a).length();
    let steps = len.ceil().max(1.0) as usize;
    let period = dash.map(|(on, off)| (on + off).max(f64::EPSILON));
    for i in 0..=steps {
        let s = i as f64 / steps as f64;
        if let (Some((on, _)), Some(period)) = (dash, period) {
            if (s * len) % period >= on {
                continue;
            }
        }
        let p = a + (b - a) * s;
        let (x, y) = (p.x.floor(), p.y.floor());
        // The far edge of the image maps to the last pixel.
        let x = (x as i64).clamp(0, img.width as i64 - 1) as u32;
        let y = (y as i64).clamp(0, img.height as i64 - 1) as u32;
        img.set(x, y, rgba);
    }
}

/// Projects world points and draws them as a polyline (or closed polygon).
///
/// A segment is skipped when either endpoint is behind the eye.
pub fn draw_world_polyline(
    img: &mut RgbaImage,
    view_proj: DMat4,
    points: &[DVec3],
    closed: bool,
    rgba: [u8; 4],
    dash: Option<Dash>,
) {
    let (w, h) = (img.width, img.height);
    let projected: Vec<Option<DVec2>> = points
        .iter()
        .map(|&p| project_to_pixels(view_proj, p, w, h))
        .collect();
    let count = projected.len();
    let segments = if closed {
        count
    } else {
        count.saturating_sub(1)
    };
    for i in 0..segments {
        if count < 2 {
            break;
        }
        let j = (i + 1) % count;
        if let (Some(a), Some(b)) = (projected[i], projected[j]) {
            draw_line(img, a, b, rgba, dash);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Color;

    fn ortho_2d() -> DMat4 {
        // Maps x, y in [0, 10] onto NDC [-1, 1]; z is ignored.
        crate::compat::orthographic_rh(0.0, 10.0, 0.0, 10.0, -1.0, 1.0)
    }

    #[test]
    fn projection_maps_corners_and_flips_y() {
        let vp = ortho_2d();
        let top_left = project_to_pixels(vp, DVec3::new(0.0, 10.0, 0.0), 100, 50).unwrap();
        assert!((top_left - DVec2::new(0.0, 0.0)).length() < 1e-9);
        let bottom_right = project_to_pixels(vp, DVec3::new(10.0, 0.0, 0.0), 100, 50).unwrap();
        assert!((bottom_right - DVec2::new(100.0, 50.0)).length() < 1e-9);
    }

    #[test]
    fn points_behind_the_eye_are_not_projected() {
        let proj = crate::compat::perspective_rh(1.0, 1.0, 0.1, 100.0);
        let view = crate::compat::look_at_rh(DVec3::ZERO, DVec3::NEG_Z, DVec3::Y);
        let vp = proj * view;
        assert!(project_to_pixels(vp, DVec3::new(0.0, 0.0, 5.0), 10, 10).is_none());
        assert!(project_to_pixels(vp, DVec3::new(0.0, 0.0, -5.0), 10, 10).is_some());
    }

    #[test]
    fn horizontal_line_fills_its_row_and_is_clipped_to_the_image() {
        let mut img = RgbaImage::new(10, 4);
        let red = Color::from_rgb8(255, 0, 0).to_rgba8();
        draw_line(
            &mut img,
            DVec2::new(-50.0, 1.5),
            DVec2::new(50.0, 1.5),
            red,
            None,
        );
        for x in 0..10 {
            assert_eq!(img.get(x, 1), red, "x = {x}");
        }
        assert_eq!(img.get(0, 0), [0, 0, 0, 0]);
    }

    #[test]
    fn dashes_leave_gaps() {
        let mut img = RgbaImage::new(20, 1);
        let on = [1, 2, 3, 255];
        draw_line(
            &mut img,
            DVec2::new(0.0, 0.5),
            DVec2::new(19.0, 0.5),
            on,
            Some((2.0, 2.0)),
        );
        let drawn: Vec<bool> = (0..19).map(|x| img.get(x, 0)[3] == 255).collect();
        assert!(drawn[0] && drawn[1] && !drawn[2] && !drawn[3] && drawn[4]);
    }

    #[test]
    fn closed_polygon_draws_its_closing_edge() {
        let mut img = RgbaImage::new(10, 10);
        let vp = ortho_2d();
        let tri = [
            DVec3::new(1.0, 1.0, 0.0),
            DVec3::new(9.0, 1.0, 0.0),
            DVec3::new(9.0, 9.0, 0.0),
        ];
        draw_world_polyline(&mut img, vp, &tri, true, [9, 9, 9, 255], None);
        // The closing edge runs from world (9,9) to (1,1). The y axis is flipped in pixel
        // space, so the edge lies on the anti-diagonal x + y = 10 (floor may shift it by one).
        let on_edge = (0..10)
            .flat_map(|x| (0..10).map(move |y| (x, y)))
            .filter(|&(x, y)| img.get(x, y)[3] == 255 && (x + y == 9 || x + y == 10))
            .count();
        assert!(on_edge >= 8, "{on_edge}");
    }
}
