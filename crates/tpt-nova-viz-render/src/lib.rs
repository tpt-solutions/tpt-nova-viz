// SPDX-License-Identifier: MIT OR Apache-2.0
//! Headless GPU rendering for tpt-nova-viz.
//!
//! [`GpuRenderer`] draws a [`Scene`] of points, one-pixel lines and flat-shaded triangles
//! into an offscreen texture and reads the pixels back as an `RgbaImage`. It needs no window
//! or surface, so it works for exports and for tests.
//!
//! Conventions:
//! - Positions are world-space `DVec3`. They are rebased to the eye in `f64` before the
//!   `f32` cast, so large scenes keep precision.
//! - Points are one pixel. Point size and line anti-aliasing are not implemented, and neither
//!   is dashing; the CPU overlays in the measure and annotate crates still handle those.
//! - The target is `Rgba8Unorm`, so pixel values equal the colours given. Lighting only applies to
//!   triangles.
//! - [`GpuRenderer::new`] fails with `VizError::Unsupported` when no adapter exists.
//!   Tests that need a GPU check for one and skip otherwise.

mod gpu;
mod raycast;

/// Returns a renderer for a GPU test named `test`, or `None` when no adapter exists. The skip is
/// printed, so it is visible in test output.
///
/// Set `TPT_GPU_REQUIRED=1` on a machine that has a GPU to make a missing adapter a failure
/// instead. GPU-less CI runners leave it unset, so their GPU tests skip.
pub fn gpu_for_test(test: &str) -> Option<GpuRenderer> {
    match GpuRenderer::new() {
        Ok(r) => {
            eprintln!("{test}: GPU adapter {}", r.adapter_name());
            Some(r)
        }
        Err(e) => {
            if std::env::var("TPT_GPU_REQUIRED").is_ok_and(|v| v == "1") {
                panic!("{test}: TPT_GPU_REQUIRED=1 but no GPU adapter: {e}");
            }
            eprintln!("SKIPPED {test}: no GPU adapter ({e})");
            None
        }
    }
}

pub use gpu::{
    CacheStats, ChunkKey, GlyphAtlas, GpuRenderer, RenderTarget, Scene, SceneLine, ScenePoint,
    SceneTriangle, ScreenGlyph, ScreenTriangle, Shading, TARGET_FORMAT,
};
pub use raycast::{GpuVolume, RayView, RaycastParams};
