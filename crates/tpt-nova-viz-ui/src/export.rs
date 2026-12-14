// SPDX-License-Identifier: MIT OR Apache-2.0
//! Saves the viewer's current view to an image file at any size. The export draws on the CPU, in
//! a worker thread, so it needs no GPU and does not stall the window.
use crate::cad::{render_cad_image, Orbit};
use crate::scene::{
    camera, camera_for_bounds, cloud_scene, demo_scene, render_spacing, volume_camera,
    volume_options, ViewMode, ViewerState, CLOUD_POINT_BUDGET,
};
use std::path::PathBuf;
use std::sync::Arc;
use tpt_nova_viz_cad::CadModel;
use tpt_nova_viz_core::Aabb;
use tpt_nova_viz_core::{RgbaImage, VizError, VizResult};
use tpt_nova_viz_export::{spawn_export, write_image, ExportHandle};
use tpt_nova_viz_pointcloud::Octree;
use tpt_nova_viz_soft::{RayView, RaycastParams, SoftRenderer};
use tpt_nova_viz_volume::{lookup_table, render_slice, Volume};

/// What an export draws: the point grid, or the volume with the state's transfer function and
/// window settings.
pub enum ExportContent {
    Points(ViewerState),
    /// A loaded point cloud, with its octree and bounds.
    Cloud(Arc<Octree>, Aabb, ViewerState),
    Volume(Arc<Volume>, ViewerState),
    /// One slice at the volume's own resolution. The export size setting does not apply.
    Slice(Arc<Volume>, ViewerState),
    /// The CAD model from the orbit camera. With no model loaded, the export is the canvas.
    Cad(Option<Arc<CadModel>>, Orbit),
}

impl ExportContent {
    /// Builds the content for the view the state describes. A volume view needs the volume.
    pub fn for_view(
        state: &ViewerState,
        volume: &Arc<Volume>,
        cloud: Option<&(Arc<Octree>, Aabb)>,
        cad: Option<&Arc<CadModel>>,
        orbit: Orbit,
    ) -> Self {
        match state.mode {
            ViewMode::Points => match cloud {
                Some((octree, bounds)) => Self::Cloud(Arc::clone(octree), *bounds, state.clone()),
                None => Self::Points(state.clone()),
            },
            ViewMode::Volume => Self::Volume(Arc::clone(volume), state.clone()),
            ViewMode::Slice => Self::Slice(Arc::clone(volume), state.clone()),
            ViewMode::Cad => Self::Cad(cad.cloned(), orbit),
        }
    }
}

/// The ray-casting inputs for the volume view: the volume, the window and transfer settings from
/// `state`, and the fixed camera. The CPU and GPU paths both draw from these, so they match.
/// `lut` must be `lookup_table(&state.transfer)`.
pub fn volume_request<'a>(
    volume: &'a Volume,
    state: &ViewerState,
    lut: &'a [[f32; 4]],
) -> (RaycastParams<'a>, RayView) {
    let opts = volume_options(state);
    let cam = volume_camera();
    let params = RaycastParams {
        dims: volume.dims,
        spacing: render_spacing(volume),
        data: &volume.data,
        window: opts.window,
        level: opts.level,
        step: opts.step,
        density: opts.density,
        clip: opts.clip.map(|clip| (clip.normal, clip.offset)),
        lut,
    };
    let view = RayView {
        eye: cam.eye,
        target: cam.target,
        up: cam.up,
        fov_y: cam.fov_y,
    };
    (params, view)
}

/// Draws `content` at `width` by `height` pixels on the CPU. A slice is drawn at the volume's own
/// resolution, whatever the size asked for.
pub fn render_content(content: &ExportContent, width: u32, height: u32) -> VizResult<RgbaImage> {
    match content {
        ExportContent::Slice(volume, state) => Ok(render_slice(
            volume,
            state.slice_axis,
            state
                .slice_index
                .min(crate::scene::slice_count(volume.dims, state.slice_axis).saturating_sub(1)),
            state.window,
            state.level,
        )),
        ExportContent::Cloud(octree, bounds, state) => {
            let view = camera_for_bounds(bounds, width, height);
            let origin = bounds.center();
            let (scene, _) =
                cloud_scene(octree, &view, origin, state.point_size, CLOUD_POINT_BUDGET);
            SoftRenderer::new().render(&scene, &view, width, height)
        }
        ExportContent::Points(state) => SoftRenderer::new().render(
            &demo_scene(state.point_size),
            &camera(width, height),
            width,
            height,
        ),
        ExportContent::Volume(volume, state) => {
            let lut = lookup_table(&state.transfer);
            let (params, view) = volume_request(volume, state, &lut);
            SoftRenderer::new().render_volume(&params, &view, width, height)
        }
        ExportContent::Cad(model, orbit) => {
            render_cad_image(model.as_deref(), *orbit, width, height, &[])
        }
    }
}

/// Starts writing `content`, drawn at `width` by `height` pixels, to `path` on a worker thread.
/// The format follows the file extension (PNG or JPEG). Poll the returned handle for the result.
pub fn start_export(
    content: ExportContent,
    width: u32,
    height: u32,
    path: &str,
) -> VizResult<ExportHandle> {
    if width == 0 || height == 0 {
        return Err(VizError::InvalidArgument(
            "export size must be at least 1 x 1 pixels".into(),
        ));
    }
    let path = PathBuf::from(path.trim());
    Ok(spawn_export(move |control| {
        control.check()?;
        let image = render_content(&content, width, height)?;
        control.check()?;
        write_image(&image, &path)?;
        Ok(path)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::phantom;
    use std::time::{Duration, Instant};
    use tpt_nova_viz_core::DVec3;

    /// A ball of 2 mm voxels, 64 across: 0.128 m, the size of the sample file. Its values fall off
    /// from the centre, as the sample's do.
    fn small_ball() -> Volume {
        let n = 64usize;
        let mut data = Vec::with_capacity(n * n * n);
        for z in 0..n {
            for y in 0..n {
                for x in 0..n {
                    let r =
                        (DVec3::new(x as f64, y as f64, z as f64) - DVec3::splat(31.5)).length();
                    data.push((((1.0 - r / 26.0).clamp(0.0, 1.0)) * 0.9) as f32);
                }
            }
        }
        Volume::new([n; 3], DVec3::splat(0.002), data).unwrap()
    }

    #[test]
    fn a_small_physical_volume_fills_the_view_as_the_phantom_does() {
        let volume = small_ball();
        let state = ViewerState::default();
        let lut = lookup_table(&state.transfer);
        let coverage = |spacing: Option<DVec3>| {
            let (mut params, view) = volume_request(&volume, &state, &lut);
            if let Some(s) = spacing {
                params.spacing = s;
            }
            let img = SoftRenderer::new()
                .render_volume_region(&params, &view, (96, 96), (0, 0, 96, 96))
                .unwrap();
            let lit = (0..96)
                .flat_map(|y| (0..96).map(move |x| (x, y)))
                .filter(|&(x, y)| img.get(x, y)[3] > 16)
                .count();
            lit as f64 / (96.0 * 96.0)
        };
        let fitted = coverage(None);
        let raw = coverage(Some(volume.spacing));
        assert!(
            fitted > 0.02,
            "the ball fills a visible part of the view: {fitted}"
        );
        assert!(raw < 0.005, "the unscaled spacing leaves only a dot: {raw}");
    }

    /// Waits for an export to finish, with a limit so a hang fails the test.
    fn wait(handle: &ExportHandle) -> VizResult<std::path::PathBuf> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(result) = handle.try_result() {
                return result;
            }
            assert!(Instant::now() < deadline, "export did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn zero_sized_export_is_rejected() {
        let volume = Arc::new(phantom().unwrap());
        let content = ExportContent::for_view(
            &ViewerState::default(),
            &volume,
            None,
            None,
            crate::cad::Orbit::default(),
        );
        assert!(start_export(content, 0, 64, "unused.png").is_err());
    }

    #[test]
    fn volume_export_at_a_larger_size_is_written_as_a_png() {
        let volume = Arc::new(phantom().unwrap());
        let content = ExportContent::for_view(
            &ViewerState::default(),
            &volume,
            None,
            None,
            crate::cad::Orbit::default(),
        );
        let dir = std::env::temp_dir().join(format!("tpt-ui-export-vol-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("volume.png");
        let handle = start_export(content, 160, 120, file.to_str().unwrap()).unwrap();
        let result = wait(&handle);
        let bytes = std::fs::read(&file);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(result.unwrap(), file);
        let bytes = bytes.unwrap();
        assert_eq!(&bytes[..4], &[0x89, b'P', b'N', b'G']);
        // IHDR holds the width and height as big-endian u32 after the chunk type.
        assert_eq!(u32::from_be_bytes(bytes[16..20].try_into().unwrap()), 160);
        assert_eq!(u32::from_be_bytes(bytes[20..24].try_into().unwrap()), 120);
    }

    #[test]
    fn points_export_is_written_as_a_png() {
        let volume = Arc::new(phantom().unwrap());
        let state = ViewerState {
            mode: ViewMode::Points,
            ..Default::default()
        };
        let content =
            ExportContent::for_view(&state, &volume, None, None, crate::cad::Orbit::default());
        let dir = std::env::temp_dir().join(format!("tpt-ui-export-pts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("points.png");
        let handle = start_export(content, 64, 48, file.to_str().unwrap()).unwrap();
        let result = wait(&handle);
        let bytes = std::fs::read(&file);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(result.unwrap(), file);
        assert_eq!(&bytes.unwrap()[..4], &[0x89, b'P', b'N', b'G']);
    }
}
