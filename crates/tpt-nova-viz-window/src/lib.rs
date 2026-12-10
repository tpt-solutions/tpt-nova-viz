// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shows a CPU frame (`RgbaImage`) in a `tpt-window` window (TODO M5.1).
//!
//! The window does the platform work, through `Window::present_rgba`. Backends without a CPU
//! present path report `Unsupported`.
use tpt_nova_viz_core::{RgbaImage, VizError, VizResult};
use tpt_window::{Window, WindowError};

/// Draws `frame` at the top-left of `window`'s client area, one device pixel per frame pixel.
/// The frame is not scaled, so it should match the client size.
pub fn present(window: &Window, frame: &RgbaImage) -> VizResult<()> {
    window
        .present_rgba(&frame.pixels, frame.width, frame.height)
        .map_err(|e| match e {
            WindowError::InvalidFrame(what) => VizError::InvalidArgument(what.into()),
            other => VizError::Unsupported(other.to_string()),
        })
}
