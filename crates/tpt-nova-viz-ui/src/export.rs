// SPDX-License-Identifier: MIT OR Apache-2.0
//! Saves the viewer's current view to an image file at any size. The worker thread makes its own
//! GPU renderer and draws there, so a large export does not stall the window.
use crate::scene::{camera, demo_scene, volume_camera, volume_options, ViewMode, ViewerState};
use std::path::PathBuf;
use std::sync::Arc;
use tpt_nova_viz_core::{RgbaImage, VizError, VizResult};
use tpt_nova_viz_export::{spawn_export, write_image, ExportHandle};
use tpt_nova_viz_render::GpuRenderer;
use tpt_nova_viz_volume::{render_dvr_uploaded_into, upload_volume, Volume};

/// What an export draws: the point grid, or the volume with the state's transfer function and
/// window settings.
pub enum ExportContent {
    Points(ViewerState),
    Volume(Arc<Volume>, ViewerState),
}

impl ExportContent {
    /// Builds the content for the view the state describes. A volume view needs the volume.
    pub fn for_view(state: &ViewerState, volume: &Arc<Volume>) -> Self {
        match state.mode {
            ViewMode::Points => Self::Points(state.clone()),
            ViewMode::Volume => Self::Volume(Arc::clone(volume), state.clone()),
        }
    }
}

/// Draws `content` at `width` by `height` pixels on `renderer`.
fn render_content(
    renderer: &mut GpuRenderer,
    content: &ExportContent,
    width: u32,
    height: u32,
) -> VizResult<RgbaImage> {
    match content {
        ExportContent::Points(state) => renderer.render(
            &demo_scene(state.point_size),
            &camera(width, height),
            width,
            height,
        ),
        ExportContent::Volume(volume, state) => {
            let uploaded = upload_volume(renderer, volume)?;
            let target = renderer.create_render_target(width, height)?;
            render_dvr_uploaded_into(
                renderer,
                &target,
                &uploaded,
                &state.transfer,
                &volume_camera(),
                &volume_options(state),
            )?;
            renderer.read_target(&target)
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
        let mut renderer = GpuRenderer::new()?;
        let image = render_content(&mut renderer, &content, width, height)?;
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
        let content = ExportContent::for_view(&ViewerState::default(), &volume);
        assert!(start_export(content, 0, 64, "unused.png").is_err());
    }

    #[test]
    fn volume_export_at_a_larger_size_is_written_as_a_png() {
        if tpt_nova_viz_render::gpu_for_test("viewer volume export").is_none() {
            return;
        }
        let volume = Arc::new(phantom().unwrap());
        let content = ExportContent::for_view(&ViewerState::default(), &volume);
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
        if tpt_nova_viz_render::gpu_for_test("viewer points export").is_none() {
            return;
        }
        let volume = Arc::new(phantom().unwrap());
        let state = ViewerState {
            mode: ViewMode::Points,
            ..Default::default()
        };
        let content = ExportContent::for_view(&state, &volume);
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
