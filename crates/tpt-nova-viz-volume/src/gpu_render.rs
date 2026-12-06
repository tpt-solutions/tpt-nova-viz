// SPDX-License-Identifier: MIT OR Apache-2.0
//! GPU direct volume rendering entry point. The shading is done in `tpt-nova-viz-render`; this
//! module turns a [`TransferFunction`] into the lookup table that shader reads.
use crate::render::{ClipPlane, RayCamera, RenderOptions};
use crate::{TransferFunction, Volume};
use tpt_nova_viz_core::{RgbaImage, VizResult};
use tpt_nova_viz_render::{GpuRenderer, RayView, RaycastParams, RenderTarget};

pub use tpt_nova_viz_render::GpuVolume;

/// Number of entries in the transfer-function lookup table. The table is linear over the
/// window-normalised range, so this sets the quantisation of the colour ramp.
pub const LUT_SIZE: usize = 256;

/// Renders `volume` on the GPU with the same inputs as the CPU `render_dvr`.
///
/// Differences from the CPU path: the transfer function is sampled into [`LUT_SIZE`] entries
/// and interpolated linearly, and the arithmetic is `f32`. Use `render_dvr` as the reference.
///
/// This uploads the volume on every call. To render one volume from many cameras, call
/// [`upload_volume`] once and then [`render_dvr_uploaded`].
pub fn render_dvr_gpu(
    renderer: &mut GpuRenderer,
    volume: &Volume,
    tf: &TransferFunction,
    camera: &RayCamera,
    width: u32,
    height: u32,
    opts: &RenderOptions,
) -> VizResult<RgbaImage> {
    let lut = lookup_table(tf);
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
    renderer.render_volume(&params, &ray_view(camera), width, height)
}

/// Uploads `volume` to the GPU once. Pass the result to [`render_dvr_uploaded`] for each frame.
pub fn upload_volume(renderer: &mut GpuRenderer, volume: &Volume) -> VizResult<GpuVolume> {
    renderer.upload_volume(volume.dims, volume.spacing, &volume.data)
}

/// Renders an uploaded volume. Same result as [`render_dvr_gpu`] for the same `volume`,
/// without uploading the samples again.
pub fn render_dvr_uploaded(
    renderer: &mut GpuRenderer,
    volume: &GpuVolume,
    tf: &TransferFunction,
    camera: &RayCamera,
    width: u32,
    height: u32,
    opts: &RenderOptions,
) -> VizResult<RgbaImage> {
    let lut = lookup_table(tf);
    let params = uploaded_params(volume, opts, &lut);
    renderer.render_uploaded_volume(volume, &params, &ray_view(camera), width, height)
}

/// Like [`render_dvr_uploaded`], but draws into a render target on the renderer's device and
/// does not read the frame back. Use it when the frame is shown on the GPU, for example as an
/// egui texture.
pub fn render_dvr_uploaded_into(
    renderer: &mut GpuRenderer,
    target: &RenderTarget,
    volume: &GpuVolume,
    tf: &TransferFunction,
    camera: &RayCamera,
    opts: &RenderOptions,
) -> VizResult<()> {
    let lut = lookup_table(tf);
    let params = uploaded_params(volume, opts, &lut);
    renderer.render_uploaded_volume_into(target, volume, &params, &ray_view(camera))
}

/// Settings for an uploaded volume. The samples stay on the GPU, so `data` is empty.
fn uploaded_params<'a>(
    volume: &GpuVolume,
    opts: &RenderOptions,
    lut: &'a [[f32; 4]],
) -> RaycastParams<'a> {
    RaycastParams {
        dims: volume.dims(),
        spacing: volume.spacing(),
        data: &[],
        window: opts.window,
        level: opts.level,
        step: opts.step,
        density: opts.density,
        clip: opts
            .clip
            .map(|ClipPlane { normal, offset }| (normal, offset)),
        lut,
    }
}

fn lookup_table(tf: &TransferFunction) -> Vec<[f32; 4]> {
    (0..LUT_SIZE)
        .map(|i| {
            let c = tf.evaluate(i as f32 / (LUT_SIZE - 1) as f32);
            [c.r, c.g, c.b, c.a]
        })
        .collect()
}

fn ray_view(camera: &RayCamera) -> RayView {
    RayView {
        eye: camera.eye,
        target: camera.target,
        up: camera.up,
        fov_y: camera.fov_y,
    }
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
        let Some(mut gpu) = tpt_nova_viz_render::gpu_for_test("gpu DVR comparison") else {
            return;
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

    #[test]
    fn uploaded_volume_renders_like_the_one_shot_path_for_every_camera() {
        let Some(mut gpu) = tpt_nova_viz_render::gpu_for_test("gpu DVR uploaded") else {
            return;
        };
        let volume = sphere();
        let tf = TransferFunction::default();
        let opts = RenderOptions {
            step: 0.5,
            window: 1.0,
            level: 0.5,
            clip: None,
            density: 2.0,
        };
        let uploaded = upload_volume(&mut gpu, &volume).unwrap();
        assert_eq!(uploaded.dims(), volume.dims);
        assert_eq!(uploaded.spacing(), volume.spacing);
        let cameras = [
            RayCamera {
                eye: DVec3::new(8.0, 8.0, 60.0),
                target: DVec3::new(8.0, 8.0, 8.0),
                up: DVec3::Y,
                fov_y: 0.5,
            },
            RayCamera {
                eye: DVec3::new(60.0, 8.0, 8.0),
                target: DVec3::new(8.0, 8.0, 8.0),
                up: DVec3::Y,
                fov_y: 0.5,
            },
        ];
        for camera in &cameras {
            let once = render_dvr_gpu(&mut gpu, &volume, &tf, camera, 48, 48, &opts).unwrap();
            let reused =
                render_dvr_uploaded(&mut gpu, &uploaded, &tf, camera, 48, 48, &opts).unwrap();
            assert_eq!(once.pixels, reused.pixels);
        }
    }

    #[test]
    fn rendering_into_a_target_matches_the_readback_path() {
        let Some(mut gpu) = tpt_nova_viz_render::gpu_for_test("gpu DVR into target") else {
            return;
        };
        let volume = sphere();
        let tf = TransferFunction::default();
        let opts = RenderOptions {
            step: 0.5,
            window: 1.0,
            level: 0.5,
            clip: None,
            density: 2.0,
        };
        let uploaded = upload_volume(&mut gpu, &volume).unwrap();
        let camera = RayCamera {
            eye: DVec3::new(8.0, 8.0, 60.0),
            target: DVec3::new(8.0, 8.0, 8.0),
            up: DVec3::Y,
            fov_y: 0.5,
        };
        let expected =
            render_dvr_uploaded(&mut gpu, &uploaded, &tf, &camera, 48, 48, &opts).unwrap();
        let target = gpu.create_render_target(48, 48).unwrap();
        render_dvr_uploaded_into(&mut gpu, &target, &uploaded, &tf, &camera, &opts).unwrap();
        let actual = gpu.read_target(&target).unwrap();
        assert_eq!(actual.pixels, expected.pixels);
    }
}
