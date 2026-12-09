// SPDX-License-Identifier: MIT OR Apache-2.0
//! CPU reference renderers: front-to-back DVR raycasting with a transfer function,
//! orthogonal slices with window/level, and clipping planes.
use crate::{window_level, TransferFunction, Volume};
use tpt_nova_viz_core::{DVec3, RgbaImage, VizError, VizResult};

/// Number of entries in the transfer-function lookup table. The table is linear over the
/// window-normalised range, so this sets the quantisation of the colour ramp.
pub const LUT_SIZE: usize = 256;

/// Samples the transfer function into the lookup table the raycasters read: colour and unit-step
/// opacity, linear over the window-normalised range `0..=1`.
pub fn lookup_table(tf: &TransferFunction) -> Vec<[f32; 4]> {
    (0..LUT_SIZE)
        .map(|i| {
            let c = tf.evaluate(i as f32 / (LUT_SIZE - 1) as f32);
            [c.r, c.g, c.b, c.a]
        })
        .collect()
}

/// Pinhole camera looking from `eye` at `target`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayCamera {
    pub eye: DVec3,
    pub target: DVec3,
    pub up: DVec3,
    /// Vertical field of view in radians.
    pub fov_y: f64,
}

/// Keeps samples where `normal · p - offset >= 0`; everything on the other side is clipped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipPlane {
    pub normal: DVec3,
    pub offset: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderOptions {
    /// Distance between samples along each ray, in world units.
    pub step: f64,
    pub window: f32,
    pub level: f32,
    pub clip: Option<ClipPlane>,
    /// Opacity multiplier; raise for thin structures.
    pub density: f32,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            step: 0.5,
            window: 1.0,
            level: 0.5,
            clip: None,
            density: 1.0,
        }
    }
}

/// Renders the full `width × height` image.
pub fn render_dvr(
    volume: &Volume,
    tf: &TransferFunction,
    camera: &RayCamera,
    width: u32,
    height: u32,
    opts: &RenderOptions,
) -> VizResult<RgbaImage> {
    render_dvr_region(
        volume,
        tf,
        camera,
        (width, height),
        (0, 0, width, height),
        opts,
    )
}

/// Renders only the rectangle `region = (x, y, w, h)` of a `full = (width, height)` image.
/// Tiles rendered this way can be stitched with [`RgbaImage::blit`] to produce large images.
pub fn render_dvr_region(
    volume: &Volume,
    tf: &TransferFunction,
    camera: &RayCamera,
    full: (u32, u32),
    region: (u32, u32, u32, u32),
    opts: &RenderOptions,
) -> VizResult<RgbaImage> {
    let (fw, fh) = full;
    let (rx, ry, rw, rh) = region;
    if fw == 0 || fh == 0 || rx + rw > fw || ry + rh > fh {
        return Err(VizError::InvalidArgument("region outside the image".into()));
    }
    if opts.step.is_nan() || opts.step <= 0.0 {
        return Err(VizError::InvalidArgument("step must be positive".into()));
    }
    let forward = (camera.target - camera.eye)
        .try_normalize()
        .ok_or_else(|| VizError::InvalidArgument("camera eye equals target".into()))?;
    let right = forward
        .cross(camera.up)
        .try_normalize()
        .ok_or_else(|| VizError::InvalidArgument("camera up parallel to view".into()))?;
    let up = right.cross(forward);
    let tan_half = (camera.fov_y * 0.5).tan();
    let aspect = fw as f64 / fh as f64;
    let bounds = volume.bounds();

    let mut out = RgbaImage::new(rw, rh);
    for py in 0..rh {
        for px in 0..rw {
            let u = ((rx + px) as f64 + 0.5) / fw as f64 * 2.0 - 1.0;
            let v = 1.0 - ((ry + py) as f64 + 0.5) / fh as f64 * 2.0;
            let dir = (forward + right * (u * tan_half * aspect) + up * (v * tan_half)).normalize();
            let rgba = cast(volume, tf, camera.eye, dir, &bounds, opts);
            out.set(px, py, rgba);
        }
    }
    Ok(out)
}

/// Front-to-back emission/absorption along one ray.
fn cast(
    volume: &Volume,
    tf: &TransferFunction,
    eye: DVec3,
    dir: DVec3,
    b: &tpt_nova_viz_core::Aabb,
    opts: &RenderOptions,
) -> [u8; 4] {
    let Some((t0, t1)) = intersect_box(eye, dir, b) else {
        return [0, 0, 0, 0];
    };
    let (mut r, mut g, mut bl, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut t = t0.max(0.0) + opts.step * 0.5;
    while t < t1 && a < 0.99 {
        let p = eye + dir * t;
        t += opts.step;
        if let Some(clip) = opts.clip {
            if clip.normal.dot(p) - clip.offset < 0.0 {
                continue;
            }
        }
        let Some(raw) = volume.sample(p) else {
            continue;
        };
        let v = window_level(raw, opts.window, opts.level);
        let c = tf.evaluate(v);
        // The transfer function gives opacity for a unit step; correct it for the actual step.
        let unit_alpha = (c.a * opts.density).clamp(0.0, 1.0);
        let alpha = (1.0 - (1.0 - unit_alpha).powf(opts.step as f32)).clamp(0.0, 1.0);
        let w = (1.0 - a) * alpha;
        r += w * c.r;
        g += w * c.g;
        bl += w * c.b;
        a += w;
    }
    let q = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    [q(r), q(g), q(bl), q(a)]
}

/// Slab test: parametric entry and exit of the ray through `b`.
fn intersect_box(o: DVec3, d: DVec3, b: &tpt_nova_viz_core::Aabb) -> Option<(f64, f64)> {
    let inv = DVec3::ONE / d;
    let t1 = (b.min - o) * inv;
    let t2 = (b.max - o) * inv;
    let tmin = t1.min(t2).max_element();
    let tmax = t1.max(t2).min_element();
    (tmax >= tmin.max(0.0)).then_some((tmin, tmax))
}

/// Orthogonal axis for slices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// Constant z (transverse).
    Axial,
    /// Constant y (frontal).
    Coronal,
    /// Constant x (sagittal).
    Sagittal,
}

/// Greyscale slice image with window/level. `index` is clamped to the volume.
pub fn render_slice(
    volume: &Volume,
    axis: Axis,
    index: usize,
    window: f32,
    level: f32,
) -> RgbaImage {
    let [nx, ny, nz] = volume.dims;
    let (w, h, fixed_max) = match axis {
        Axis::Axial => (nx, ny, nz),
        Axis::Coronal => (nx, nz, ny),
        Axis::Sagittal => (ny, nz, nx),
    };
    let i = index.min(fixed_max.saturating_sub(1));
    let mut img = RgbaImage::new(w as u32, h as u32);
    for v in 0..h {
        for u in 0..w {
            let (x, y, z) = match axis {
                Axis::Axial => (u, v, i),
                Axis::Coronal => (u, i, v),
                Axis::Sagittal => (i, u, v),
            };
            let g = (window_level(volume.get(x, y, z), window, level) * 255.0).round() as u8;
            // Image rows run top-down; flip the vertical axis so +v appears upward.
            img.set(u as u32, (h - 1 - v) as u32, [g, g, g, 255]);
        }
    }
    img
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Curve, TransferControlPoint};
    use tpt_nova_viz_core::Color;

    fn ramp() -> Volume {
        // 8³ volume, values rise along x.
        let data: Vec<f32> = (0..512).map(|i| ((i % 8) as f32) / 7.0).collect();
        Volume::new([8, 8, 8], DVec3::ONE, data).unwrap()
    }

    #[test]
    fn slices_respect_axes_and_window() {
        let v = ramp();
        let img = render_slice(&v, Axis::Axial, 3, 1.0, 0.5);
        assert_eq!((img.width, img.height), (8, 8));
        assert!(img.get(7, 0)[0] > img.get(0, 0)[0]);
        let cor = render_slice(&v, Axis::Coronal, 100, 1.0, 0.5);
        assert_eq!((cor.width, cor.height), (8, 8));
        let sag = render_slice(&v, Axis::Sagittal, 0, 1.0, 0.5);
        assert_eq!(sag.get(0, 0)[0], 0);
    }

    #[test]
    fn dvr_is_opaque_inside_and_empty_outside() {
        let v = ramp();
        let tf = TransferFunction {
            control_points: vec![
                TransferControlPoint {
                    value: 0.0,
                    color: Color::WHITE,
                },
                TransferControlPoint {
                    value: 1.0,
                    color: Color::WHITE,
                },
            ],
            opacity_curve: Curve::linear(0.0, 1.0, 0.0, 1.0),
        };
        let cam = RayCamera {
            eye: DVec3::new(4.0, 4.0, -20.0),
            target: DVec3::new(4.0, 4.0, 4.0),
            up: DVec3::Y,
            fov_y: 30f64.to_radians(),
        };
        let img = render_dvr(
            &v,
            &tf,
            &cam,
            16,
            16,
            &RenderOptions {
                step: 0.25,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(img.get(8, 8)[3] > 200, "centre alpha {}", img.get(8, 8)[3]);
        assert_eq!(img.get(0, 0)[3], 0);
    }

    #[test]
    fn tiles_match_full_render() {
        let v = ramp();
        let tf = TransferFunction::default();
        let cam = RayCamera {
            eye: DVec3::new(4.0, 4.0, -20.0),
            target: DVec3::new(4.0, 4.0, 4.0),
            up: DVec3::Y,
            fov_y: 40f64.to_radians(),
        };
        let opts = RenderOptions {
            step: 0.5,
            ..Default::default()
        };
        let full = render_dvr(&v, &tf, &cam, 8, 8, &opts).unwrap();
        let mut stitched = RgbaImage::new(8, 8);
        for (x, y) in [(0, 0), (4, 0), (0, 4), (4, 4)] {
            let tile = render_dvr_region(&v, &tf, &cam, (8, 8), (x, y, 4, 4), &opts).unwrap();
            stitched.blit(&tile, x, y);
        }
        assert_eq!(full, stitched);
    }

    #[test]
    fn clip_plane_removes_half() {
        let v = ramp();
        let tf = TransferFunction::default();
        let cam = RayCamera {
            eye: DVec3::new(4.0, 4.0, -20.0),
            target: DVec3::new(4.0, 4.0, 4.0),
            up: DVec3::Y,
            fov_y: 30f64.to_radians(),
        };
        let clipped = RenderOptions {
            clip: Some(ClipPlane {
                normal: DVec3::Z,
                offset: 4.0,
            }),
            ..Default::default()
        };
        let img = render_dvr(&v, &tf, &cam, 8, 8, &clipped).unwrap();
        let full = render_dvr(&v, &tf, &cam, 8, 8, &RenderOptions::default()).unwrap();
        assert!(img.get(4, 4)[3] < full.get(4, 4)[3]);
    }
}
