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

pub use gpu::{
    CacheStats, ChunkKey, GpuRenderer, Scene, SceneLine, ScenePoint, SceneTriangle, TARGET_FORMAT,
};
pub use raycast::{RayView, RaycastParams};
