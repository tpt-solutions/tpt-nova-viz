// SPDX-License-Identifier: MIT OR Apache-2.0
//! Writes frames to image files: frames rendered by the CPU renderer, and the frame a GPU target
//! already holds (until the viewer leaves the GPU, TODO.md M5).

use crate::write_image;
use std::path::{Path, PathBuf};
use tpt_nova_ecs::World;
use tpt_nova_viz_core::{ViewParams, VizError, VizResult};
use tpt_nova_viz_render::{GpuRenderer, RenderTarget};
use tpt_nova_viz_soft::{Scene, SoftRenderer};

/// A pending request for [`export_capture_system`] to write one frame to `path`. The system
/// removes it when it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureRequest {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
}

/// Outcome of the latest capture: the written path, or why it failed. Stored as a world
/// resource by [`export_capture_system`].
#[derive(Debug)]
pub struct CaptureResult(pub VizResult<PathBuf>);

/// ECS system that writes the frame named by a [`CaptureRequest`] resource, if there is one.
///
/// The caller supplies the scene and view for this frame, because only the caller knows what
/// the world should draw. The request is taken from the world before rendering, so a failed
/// capture is not retried; its error is left in [`CaptureResult`]. Returns whether a capture ran.
pub fn export_capture_system(world: &mut World, scene: &Scene, view: &ViewParams) -> bool {
    let Some(request) = world.remove_resource::<CaptureRequest>() else {
        return false;
    };
    let outcome = export_frame(scene, view, request.width, request.height, &request.path);
    world.add_resource(CaptureResult(outcome));
    true
}

/// ECS system that writes the frame already drawn into `target` to the file named by a
/// [`CaptureRequest`] resource, if there is one.
///
/// This is the capture of what a viewport shows: the viewer draws into `target` each frame, and
/// this reads those pixels back, so the file matches the screen without drawing the scene again.
/// The request's size must match the target's, or the capture fails with its error in
/// [`CaptureResult`]. Returns whether a capture ran.
pub fn capture_target_system(
    world: &mut World,
    renderer: &GpuRenderer,
    target: &RenderTarget,
) -> bool {
    let Some(request) = world.remove_resource::<CaptureRequest>() else {
        return false;
    };
    let outcome = if request.width != target.width() || request.height != target.height() {
        Err(VizError::InvalidArgument(format!(
            "capture is {}x{} but the target is {}x{}",
            request.width,
            request.height,
            target.width(),
            target.height()
        )))
    } else {
        renderer
            .read_target(target)
            .and_then(|frame| write_image(&frame, &request.path))
            .map(|()| request.path.clone())
    };
    world.add_resource(CaptureResult(outcome));
    true
}

/// Renders `scene` through `view` on the CPU at `width` x `height`, and writes it to `path`.
/// The format follows the file extension, as in [`write_image`].
pub fn export_frame(
    scene: &Scene,
    view: &ViewParams,
    width: u32,
    height: u32,
    path: &Path,
) -> VizResult<PathBuf> {
    let frame = SoftRenderer::new().render(scene, view, width, height)?;
    write_image(&frame, path)?;
    Ok(path.to_path_buf())
}
