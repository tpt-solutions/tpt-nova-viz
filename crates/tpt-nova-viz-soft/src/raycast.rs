// SPDX-License-Identifier: MIT OR Apache-2.0
//! Front-to-back direct volume rendering on the CPU. This follows the GPU raycaster's shader
//! (the `volume.wgsl` that the removed GPU crate had): the same trilinear sampling, window/level mapping,
//! lookup-table interpolation, opacity correction for the step length, and clip plane.
//!
//! Each pixel's ray is independent, so the rows are shared across threads. The output does not
//! depend on the number of threads.
use crate::{new_image, SoftRenderer};
use tpt_nova_viz_core::{DVec3, RgbaImage, VizError, VizResult};

/// Upper bound on samples per ray, as in the GPU shader.
const MAX_STEPS: u32 = 65536;

/// A voxel volume and the settings used to draw it.
#[derive(Debug, Clone, Copy)]
pub struct RaycastParams<'a> {
    /// Voxel counts along x, y and z.
    pub dims: [usize; 3],
    /// Voxel size in world units. The volume spans `dims * spacing` from the origin.
    pub spacing: DVec3,
    /// `dims[0] * dims[1] * dims[2]` samples, x fastest.
    pub data: &'a [f32],
    pub window: f32,
    pub level: f32,
    /// Distance between samples along each ray, in world units.
    pub step: f64,
    pub density: f32,
    /// Keeps samples where `normal · p - offset >= 0`.
    pub clip: Option<(DVec3, f64)>,
    /// Colour and unit-step opacity at window-normalised values `i / (len - 1)`. Needs at least
    /// two entries.
    pub lut: &'a [[f32; 4]],
}

/// The camera for a volume render.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayView {
    pub eye: DVec3,
    pub target: DVec3,
    pub up: DVec3,
    /// Vertical field of view in radians.
    pub fov_y: f64,
}

/// Orthonormal camera basis and the half field of view, derived once per frame.
#[derive(Clone, Copy)]
struct Basis {
    eye: DVec3,
    forward: DVec3,
    right: DVec3,
    up: DVec3,
    tan_half: f64,
}

impl Basis {
    fn new(view: &RayView) -> VizResult<Self> {
        let forward = (view.target - view.eye)
            .try_normalize()
            .ok_or_else(|| VizError::InvalidArgument("camera eye equals target".into()))?;
        let right = forward
            .cross(view.up)
            .try_normalize()
            .ok_or_else(|| VizError::InvalidArgument("camera up parallel to view".into()))?;
        Ok(Self {
            eye: view.eye,
            forward,
            right,
            up: right.cross(forward),
            tan_half: (view.fov_y * 0.5).tan(),
        })
    }

    /// Unit direction of the ray through the centre of pixel `(x, y)`.
    fn ray(&self, x: usize, y: usize, width: usize, height: usize) -> DVec3 {
        let aspect = width as f64 / height as f64;
        let u = (x as f64 + 0.5) / width as f64 * 2.0 - 1.0;
        let v = 1.0 - (y as f64 + 0.5) / height as f64 * 2.0;
        (self.forward + self.right * (u * self.tan_half * aspect) + self.up * (v * self.tan_half))
            .normalize()
    }
}

/// A volume as the sampler reads it.
#[derive(Clone, Copy)]
struct Grid<'a> {
    dims: [usize; 3],
    spacing: DVec3,
    data: &'a [f32],
}

impl Grid<'_> {
    fn texel(&self, x: usize, y: usize, z: usize) -> f32 {
        self.data[x + self.dims[0] * (y + self.dims[1] * z)]
    }

    /// Trilinear sample at a world position, or `None` when it is more than half a voxel outside
    /// the grid. Inside that margin the nearest edge is held.
    fn sample(&self, pos: DVec3) -> Option<f32> {
        let max_idx = DVec3::new(
            self.dims[0] as f64 - 1.0,
            self.dims[1] as f64 - 1.0,
            self.dims[2] as f64 - 1.0,
        );
        let local = pos / self.spacing - DVec3::splat(0.5);
        if local.cmplt(DVec3::splat(-0.5)).any() || (local - max_idx).cmpgt(DVec3::splat(0.5)).any()
        {
            return None;
        }
        let c = local.clamp(DVec3::ZERO, max_idx);
        let i0 = c.floor();
        let f = (c - i0).as_vec3();
        let (x0, y0, z0) = (i0.x as usize, i0.y as usize, i0.z as usize);
        let x1 = (x0 + 1).min(self.dims[0] - 1);
        let y1 = (y0 + 1).min(self.dims[1] - 1);
        let z1 = (z0 + 1).min(self.dims[2] - 1);
        let c00 = mix(self.texel(x0, y0, z0), self.texel(x1, y0, z0), f.x);
        let c10 = mix(self.texel(x0, y1, z0), self.texel(x1, y1, z0), f.x);
        let c01 = mix(self.texel(x0, y0, z1), self.texel(x1, y0, z1), f.x);
        let c11 = mix(self.texel(x0, y1, z1), self.texel(x1, y1, z1), f.x);
        let c0 = mix(c00, c10, f.y);
        let c1 = mix(c01, c11, f.y);
        Some(mix(c0, c1, f.z))
    }
}

/// `x (1 - t) + y t`, the form the shader's `mix` uses.
fn mix(x: f32, y: f32, t: f32) -> f32 {
    x * (1.0 - t) + y * t
}

/// Maps a raw value into `0..=1` by window and level. A zero window is a step at the level.
pub(crate) fn window_level(value: f32, window: f32, level: f32) -> f32 {
    if window <= 0.0 {
        return if value >= level { 1.0 } else { 0.0 };
    }
    ((value - (level - window * 0.5)) / window).clamp(0.0, 1.0)
}

/// Colour and unit-step opacity from the lookup table, linearly interpolated over `0..=1`.
fn lut_at(lut: &[[f32; 4]], t: f32) -> [f32; 4] {
    let n = lut.len();
    let x = t.clamp(0.0, 1.0) * (n - 1) as f32;
    let i0 = x.floor() as usize;
    let i1 = (i0 + 1).min(n - 1);
    let f = x - x.floor();
    let (a, b) = (lut[i0], lut[i1]);
    [
        mix(a[0], b[0], f),
        mix(a[1], b[1], f),
        mix(a[2], b[2], f),
        mix(a[3], b[3], f),
    ]
}

/// Front-to-back emission and absorption along one ray, through the volume's box.
fn cast(grid: &Grid, params: &RaycastParams, ray: &Basis, dir: DVec3) -> [u8; 4] {
    let extent = DVec3::new(
        grid.dims[0] as f64,
        grid.dims[1] as f64,
        grid.dims[2] as f64,
    ) * grid.spacing;
    let Some((t_in, t_out)) = intersect_box(ray.eye, dir, extent) else {
        return [0, 0, 0, 0];
    };
    let ds = params.step;
    let ds32 = ds as f32;
    let mut t = t_in.max(0.0) + ds * 0.5;
    let mut acc = [0.0f32; 3];
    let mut a = 0.0f32;
    for _ in 0..MAX_STEPS {
        if t >= t_out || a >= 0.99 {
            break;
        }
        let pos = ray.eye + dir * t;
        t += ds;
        if let Some((normal, offset)) = params.clip {
            if normal.dot(pos) - offset < 0.0 {
                continue;
            }
        }
        let Some(raw) = grid.sample(pos) else {
            continue;
        };
        let c = lut_at(params.lut, window_level(raw, params.window, params.level));
        // The table gives opacity for a unit step; correct it for the actual step length.
        let unit_alpha = (c[3] * params.density).clamp(0.0, 1.0);
        let alpha = (1.0 - (1.0 - unit_alpha).powf(ds32)).clamp(0.0, 1.0);
        let w = (1.0 - a) * alpha;
        acc[0] += w * c[0];
        acc[1] += w * c[1];
        acc[2] += w * c[2];
        a += w;
    }
    let q = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    [q(acc[0]), q(acc[1]), q(acc[2]), q(a)]
}

/// Entry and exit parameters of the ray through the box `[0, extent]`. Axes the ray does not move
/// along are checked directly, so a zero direction component never meets an infinite reciprocal.
fn intersect_box(origin: DVec3, dir: DVec3, extent: DVec3) -> Option<(f64, f64)> {
    let mut t_in = f64::NEG_INFINITY;
    let mut t_out = f64::INFINITY;
    for axis in 0..3 {
        let (o, d, hi) = (origin[axis], dir[axis], extent[axis]);
        if d == 0.0 {
            if o < 0.0 || o > hi {
                return None;
            }
            continue;
        }
        let a = (0.0 - o) / d;
        let b = (hi - o) / d;
        t_in = t_in.max(a.min(b));
        t_out = t_out.min(a.max(b));
    }
    (t_out >= t_in.max(0.0)).then_some((t_in, t_out))
}

impl SoftRenderer {
    /// Draws the volume in `params` through `view` into a new `width` x `height` image. Colour is
    /// accumulated front to back, so it is premultiplied by the alpha, which is the accumulated
    /// opacity. The GPU raycaster writes the same values.
    pub fn render_volume(
        &self,
        params: &RaycastParams,
        view: &RayView,
        width: u32,
        height: u32,
    ) -> VizResult<RgbaImage> {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        render_region_with_threads(
            params,
            view,
            (width, height),
            (0, 0, width, height),
            threads,
        )
    }

    /// Draws only the rectangle `region = (x, y, w, h)` of a `full = (width, height)` image, with
    /// the same pixels as the full render. Tiles can be stitched into a larger image.
    pub fn render_volume_region(
        &self,
        params: &RaycastParams,
        view: &RayView,
        full: (u32, u32),
        region: (u32, u32, u32, u32),
    ) -> VizResult<RgbaImage> {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        render_region_with_threads(params, view, full, region, threads)
    }
}

/// [`SoftRenderer::render_volume_region`] with an explicit thread count. The output does not
/// depend on it.
fn render_region_with_threads(
    params: &RaycastParams,
    view: &RayView,
    full: (u32, u32),
    region: (u32, u32, u32, u32),
    threads: usize,
) -> VizResult<RgbaImage> {
    {
        let (fw, fh) = full;
        let (rx, ry, rw, rh) = region;
        if fw == 0 || fh == 0 || rx + rw > fw || ry + rh > fh {
            return Err(VizError::InvalidArgument("region outside the image".into()));
        }
        validate_settings(params)?;
        check_samples(params.dims, params.data.len())?;
        let basis = Basis::new(view)?;
        let grid = Grid {
            dims: params.dims,
            spacing: params.spacing,
            data: params.data,
        };
        let mut image = new_image(rw, rh)?;
        let (w, h) = (rw as usize, rh as usize);
        let (fw, fh) = (fw as usize, fh as usize);
        let (rx, ry) = (rx as usize, ry as usize);
        let threads = threads.clamp(1, h);
        let rows_per_band = h.div_ceil(threads);
        std::thread::scope(|scope| {
            for (band, pixels) in image.pixels.chunks_mut(rows_per_band * w * 4).enumerate() {
                let first_row = band * rows_per_band;
                scope.spawn(move || {
                    for (row, line) in pixels.chunks_mut(w * 4).enumerate() {
                        let y = ry + first_row + row;
                        for (x, px) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                            let dir = basis.ray(rx + x, y, fw, fh);
                            *px = cast(&grid, params, &basis, dir);
                        }
                    }
                });
            }
        });
        Ok(image)
    }
}

/// Checks the render settings, not the image size or the samples.
fn validate_settings(params: &RaycastParams) -> VizResult<()> {
    if params.step.is_nan() || params.step <= 0.0 {
        return Err(VizError::InvalidArgument("step must be positive".into()));
    }
    if params.lut.len() < 2 {
        return Err(VizError::InvalidArgument(
            "lookup table needs at least two entries".into(),
        ));
    }
    Ok(())
}

/// Checks that `len` samples fill a non-empty grid of `dims`.
fn check_samples(dims: [usize; 3], len: usize) -> VizResult<()> {
    let [nx, ny, nz] = dims;
    if nx == 0 || ny == 0 || nz == 0 {
        return Err(VizError::InvalidArgument(
            "volume dimensions must be non-zero".into(),
        ));
    }
    let expected = nx * ny * nz;
    if len != expected {
        return Err(VizError::InvalidArgument(format!(
            "expected {expected} samples, got {len}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_does_not_depend_on_the_thread_count() {
        let data: Vec<f32> = (0..512).map(|i| (i % 17) as f32 / 16.0).collect();
        let lut = [[0.8, 0.4, 0.1, 0.3]; 4];
        let params = RaycastParams {
            dims: [8, 8, 8],
            spacing: DVec3::ONE,
            data: &data,
            window: 1.0,
            level: 0.5,
            step: 0.25,
            density: 1.0,
            clip: None,
            lut: &lut,
        };
        let view = RayView {
            eye: DVec3::new(4.0, 4.0, 40.0),
            target: DVec3::new(4.0, 4.0, 4.0),
            up: DVec3::Y,
            fov_y: 0.6,
        };
        let one = render_region_with_threads(&params, &view, (40, 33), (0, 0, 40, 33), 1).unwrap();
        let five = render_region_with_threads(&params, &view, (40, 33), (0, 0, 40, 33), 5).unwrap();
        let many =
            render_region_with_threads(&params, &view, (40, 33), (0, 0, 40, 33), 64).unwrap();
        assert_eq!(one.pixels, five.pixels);
        assert_eq!(one.pixels, many.pixels);
    }

    #[test]
    fn window_level_maps_the_window_onto_the_unit_interval() {
        // Window 2 centred on 0.5 spans -0.5..1.5.
        assert_eq!(window_level(-0.5, 2.0, 0.5), 0.0);
        assert_eq!(window_level(0.5, 2.0, 0.5), 0.5);
        assert_eq!(window_level(1.5, 2.0, 0.5), 1.0);
        assert_eq!(window_level(9.0, 2.0, 0.5), 1.0);
    }

    #[test]
    fn a_zero_window_is_a_step_at_the_level() {
        assert_eq!(window_level(0.49, 0.0, 0.5), 0.0);
        assert_eq!(window_level(0.5, 0.0, 0.5), 1.0);
    }

    #[test]
    fn lut_interpolates_between_entries() {
        let lut = [[0.0, 0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0]];
        assert_eq!(lut_at(&lut, 0.25), [0.25; 4]);
        assert_eq!(lut_at(&lut, 2.0), [1.0; 4], "clamped above the range");
        assert_eq!(lut_at(&lut, -1.0), [0.0; 4], "clamped below the range");
    }

    #[test]
    fn box_intersection_handles_axis_aligned_rays() {
        let extent = DVec3::splat(8.0);
        // Along +z from inside x and y: enters at the z = 0 face.
        let hit = intersect_box(
            DVec3::new(4.0, 4.0, 40.0),
            DVec3::new(0.0, 0.0, -1.0),
            extent,
        );
        assert_eq!(hit, Some((32.0, 40.0)));
        // A ray with zero x and y components, outside the box in x, misses.
        assert_eq!(
            intersect_box(
                DVec3::new(20.0, 4.0, 40.0),
                DVec3::new(0.0, 0.0, -1.0),
                extent
            ),
            None
        );
    }
}
