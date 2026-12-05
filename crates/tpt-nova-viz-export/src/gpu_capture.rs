// SPDX-License-Identifier: MIT OR Apache-2.0
//! Writes frames rendered on the GPU to image files.

use crate::write_image;
use std::path::{Path, PathBuf};
use tpt_nova_viz_core::{ViewParams, VizResult};
use tpt_nova_viz_render::{GpuRenderer, Scene};

/// Renders `scene` through `view` on the GPU at `width` x `height`, and writes it to `path`.
/// The format follows the file extension, as in [`write_image`].
pub fn export_gpu_frame(
    renderer: &mut GpuRenderer,
    scene: &Scene,
    view: &ViewParams,
    width: u32,
    height: u32,
    path: &Path,
) -> VizResult<PathBuf> {
    let frame = renderer.render(scene, view, width, height)?;
    write_image(&frame, path)?;
    Ok(path.to_path_buf())
}
