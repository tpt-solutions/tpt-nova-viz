// SPDX-License-Identifier: MIT OR Apache-2.0
//! The GPU path for the volume view. It exists only with the `gpu` feature. When the feature is off,
//! [`GpuPath::open`] fails and the viewer draws every frame on the CPU, as it did before.
//!
//! The volume is uploaded once per load and kept on the device. A window, level or transfer change
//! only re-runs the kernel.
use crate::scene::ViewerState;
use tpt_nova_viz_core::{RgbaImage, VizResult};
use tpt_nova_viz_volume::Volume;

#[cfg(feature = "gpu")]
mod imp {
    use super::*;
    use crate::export::volume_request;
    use std::sync::Arc;
    use tpt_nova_viz_gpu::{GpuContext, GpuVolume};
    use tpt_nova_viz_volume::lookup_table;

    /// An open Vulkan device, with the current volume uploaded to it when there is one.
    pub struct GpuPath {
        ctx: Arc<GpuContext>,
        /// The volume on the device, with the generation it was uploaded from.
        volume: Option<(u64, GpuVolume)>,
    }

    impl GpuPath {
        /// Opens a Vulkan device. Fails when there is no loader or no suitable device.
        pub fn open() -> VizResult<Self> {
            Ok(Self {
                ctx: GpuContext::new()?,
                volume: None,
            })
        }

        pub fn device_name(&self) -> &str {
            self.ctx.device_name()
        }

        /// Draws the volume at `width` by `height` pixels. `generation` identifies the volume, so
        /// it is uploaded again only when a new one is loaded. The image is premultiplied, as the
        /// CPU's is.
        pub fn render(
            &mut self,
            volume: &Volume,
            generation: u64,
            state: &ViewerState,
            width: u32,
            height: u32,
        ) -> VizResult<RgbaImage> {
            let (_, vol) = match self.volume.take() {
                Some(held) if held.0 == generation => held,
                _ => (
                    generation,
                    self.ctx.upload(
                        volume.dims,
                        crate::scene::render_spacing(volume),
                        &volume.data,
                    )?,
                ),
            };
            let lut = lookup_table(&state.transfer);
            let (params, view) = volume_request(volume, state, &lut);
            let result = self.ctx.render_volume(&vol, &params, &view, width, height);
            // Keep the upload even when the kernel failed, so the next frame does not repeat it.
            self.volume = Some((generation, vol));
            result
        }
    }
}

#[cfg(not(feature = "gpu"))]
mod imp {
    use super::*;
    use tpt_nova_viz_core::VizError;

    /// Without the `gpu` feature no device can be opened, so no value of this type exists.
    pub enum GpuPath {}

    impl GpuPath {
        pub fn open() -> VizResult<Self> {
            Err(VizError::Unsupported(
                "built without the gpu feature".into(),
            ))
        }

        pub fn device_name(&self) -> &str {
            match *self {}
        }

        pub fn render(
            &mut self,
            _volume: &Volume,
            _generation: u64,
            _state: &ViewerState,
            _width: u32,
            _height: u32,
        ) -> VizResult<RgbaImage> {
            match *self {}
        }
    }
}

pub use imp::GpuPath;

#[cfg(all(test, feature = "gpu"))]
mod tests {
    use super::*;
    use crate::export::{render_content, ExportContent};
    use crate::scene::phantom;
    use std::sync::Arc;

    /// The GPU path must draw the same frame as the CPU path for the same state. Skips without a
    /// device, and says so.
    #[test]
    fn gpu_volume_view_matches_the_cpu_view() {
        let mut gpu = match GpuPath::open() {
            Ok(g) => g,
            Err(e) => {
                println!("SKIPPED gpu viewer parity: {e}");
                return;
            }
        };
        let volume = phantom().unwrap();
        let state = ViewerState::default();
        let (w, h) = (120, 90);
        let on_gpu = gpu.render(&volume, 1, &state, w, h).unwrap();
        let on_cpu = render_content(
            &ExportContent::Volume(Arc::new(volume), state.clone()),
            w,
            h,
        )
        .unwrap();
        let worst = on_gpu
            .pixels
            .iter()
            .zip(&on_cpu.pixels)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        println!(
            "gpu viewer parity on {}: worst {worst}/255",
            gpu.device_name()
        );
        assert!(worst <= 1, "GPU and CPU volume views differ by {worst}/255");
    }
}
