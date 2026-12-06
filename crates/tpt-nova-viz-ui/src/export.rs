// SPDX-License-Identifier: MIT OR Apache-2.0
//! Saves the viewport to an image file. The GPU readback happens on the caller's thread, and the
//! encode and write run on a worker thread, so a large file does not hold up the window.
use std::path::PathBuf;
use tpt_nova_viz_core::VizResult;
use tpt_nova_viz_export::{spawn_export, write_image, ExportHandle};
use tpt_nova_viz_render::{GpuRenderer, RenderTarget};

/// Copies the viewport `target` to the CPU and starts writing it to `path` in the background.
/// The format follows the file extension (PNG or JPEG). Poll the returned handle for the result.
pub fn start_export(
    renderer: &GpuRenderer,
    target: &RenderTarget,
    path: &str,
) -> VizResult<ExportHandle> {
    let image = renderer.read_target(target)?;
    let path = PathBuf::from(path.trim());
    Ok(spawn_export(move |control| {
        control.check()?;
        write_image(&image, &path)?;
        Ok(path)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn exported_viewport_is_written_as_a_png() {
        let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("viewer export") else {
            return;
        };
        let target = renderer.create_render_target(64, 48).unwrap();
        renderer.render_into(
            &target,
            &crate::scene::demo_scene(6.0),
            &[],
            &crate::scene::camera(64, 48),
        );
        let dir = std::env::temp_dir().join(format!("tpt-ui-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("viewport.png");
        let handle = start_export(&renderer, &target, file.to_str().unwrap()).unwrap();

        let deadline = Instant::now() + Duration::from_secs(30);
        let result = loop {
            if let Some(result) = handle.try_result() {
                break result;
            }
            assert!(Instant::now() < deadline, "export did not finish");
            std::thread::sleep(Duration::from_millis(5));
        };
        let bytes = std::fs::read(&file);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(result.unwrap(), file);
        assert_eq!(&bytes.unwrap()[..4], &[0x89, b'P', b'N', b'G']);
    }
}
