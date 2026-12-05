// SPDX-License-Identifier: MIT OR Apache-2.0
//! GPU direct volume rendering entry point. The shading is done in `tpt-nova-viz-render`; this
//! module turns a [`TransferFunction`] into the lookup table that shader reads.
use crate::render::{ClipPlane, RayCamera, RenderOptions};
use crate::{TransferFunction, Volume};
use tpt_nova_viz_core::{RgbaImage, VizResult};
use tpt_nova_viz_render::{GpuRenderer, RayView, RaycastParams};

/// Number of entries in the transfer-function lookup table. The table is linear over the
/// window-normalised range, so this sets the quantisation of the colour ramp.
pub const LUT_SIZE: usize = 256;

/// Renders `volume` on the GPU with the same inputs as the CPU `render_dvr`.
///
/// Differences from the CPU path: the transfer function is sampled into [`LUT_SIZE`] entries
/// and interpolated linearly, and the arithmetic is `f32`. Use `render_dvr` as the reference.
pub fn render_dvr_gpu(
    renderer: &mut GpuRenderer,
    volume: &Volume,
    tf: &TransferFunction,
    camera: &RayCamera,
    width: u32,
    height: u32,
    opts: &RenderOptions,
) -> VizResult<RgbaImage> {
    let lut: Vec<[f32; 4]> = (0..LUT_SIZE)
        .map(|i| {
            let c = tf.evaluate(i as f32 / (LUT_SIZE - 1) as f32);
            [c.r, c.g, c.b, c.a]
        })
        .collect();
    let params = RaycastParams {
        dims: volume.dims,
        spacing: volume.spacing,
        data: &volume.data,
        window: opts.window,
        level: opts.level,
        step: opts.step,
        density: opts.density,
        clip: opts
            .clip
            .map(|ClipPlane { normal, offset }| (normal, offset)),
        lut: &lut,
    };
    let view = RayView {
        eye: camera.eye,
        target: camera.target,
        up: camera.up,
        fov_y: camera.fov_y,
    };
    renderer.render_volume(&params, &view, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::render_dvr;
    use tpt_nova_viz_core::DVec3;

    /// A soft sphere of radius 3 voxels in a 16³ grid.
    fn sphere() -> Volume {
        let n = 16usize;
        let mut data = Vec::with_capacity(n * n * n);
        for z in 0..n {
            for y in 0..n {
                for x in 0..n {
                    let p = DVec3::new(x as f64, y as f64, z as f64) - DVec3::splat(7.5);
                    let d = p.length();
                    data.push((1.0 - (d - 5.0).max(0.0) / 2.0).clamp(0.0, 1.0) as f32);
                }
            }
        }
        Volume::new([n, n, n], DVec3::ONE, data).unwrap()
    }

    #[test]
    fn gpu_matches_the_cpu_reference_on_a_sphere() {
        let mut gpu = match GpuRenderer::new() {
            Ok(g) => g,
            Err(e) => {
                eprintln!("skipping GPU DVR comparison: {e}");
                return;
            }
        };
        let volume = sphere();
        let tf = TransferFunction::default();
        let camera = RayCamera {
            eye: DVec3::new(8.0, 8.0, 60.0),
            target: DVec3::new(8.0, 8.0, 8.0),
            up: DVec3::Y,
            fov_y: 0.5,
        };
        let opts = RenderOptions {
            step: 0.5,
            window: 1.0,
            level: 0.5,
            clip: None,
            density: 2.0,
        };
        let (w, h) = (48u32, 48u32);
        let cpu = render_dvr(&volume, &tf, &camera, w, h, &opts).unwrap();
        let gpu_img = render_dvr_gpu(&mut gpu, &volume, &tf, &camera, w, h, &opts).unwrap();

        let mut total = 0u64;
        let mut worst = 0u8;
        let mut lit = 0usize;
        for (a, b) in cpu
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(gpu_img.pixels.as_chunks::<4>().0.iter())
        {
            if a[3] > 0 || b[3] > 0 {
                lit += 1;
            }
            for c in 0..4 {
                let d = a[c].abs_diff(b[c]);
                total += u64::from(d);
                worst = worst.max(d);
            }
        }
        assert!(lit > 100, "the sphere covers part of the image");
        let mean = total as f64 / (cpu.pixels.len() as f64);
        eprintln!("mean abs diff {mean:.3}, worst {worst}");
        assert!(mean < 0.5, "mean error {mean:.3} levels");
        assert!(worst <= 8, "worst-case error {worst} levels");
    }
}
