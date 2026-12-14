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
    check_frame(frame)?;
    window
        .present_rgba(&frame.pixels, frame.width, frame.height)
        .map_err(map_window_error)
}

/// Refuses a frame with no size, or whose pixel data is not four bytes for each of its pixels,
/// before the platform is asked to draw it.
pub fn check_frame(frame: &RgbaImage) -> VizResult<()> {
    if frame.width == 0 || frame.height == 0 {
        return Err(VizError::InvalidArgument("the frame has no size".into()));
    }
    let expected = frame.width as usize * frame.height as usize * 4;
    if frame.pixels.len() != expected {
        return Err(VizError::InvalidArgument(format!(
            "the frame holds {} bytes, but {}x{} needs {expected}",
            frame.pixels.len(),
            frame.width,
            frame.height
        )));
    }
    Ok(())
}

/// A bad frame is the caller's fault. Any other failure means the platform cannot show the frame.
pub fn map_window_error(e: WindowError) -> VizError {
    match e {
        WindowError::InvalidFrame(what) => VizError::InvalidArgument(what.into()),
        other => VizError::Unsupported(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_with_no_size_or_short_pixels_is_refused_before_the_platform() {
        let empty = RgbaImage::new(0, 4);
        assert!(matches!(
            check_frame(&empty),
            Err(VizError::InvalidArgument(_))
        ));
        let mut short = RgbaImage::new(4, 4);
        short.pixels.truncate(10);
        let err = check_frame(&short).unwrap_err().to_string();
        assert!(
            err.contains("holds 10 bytes") && err.contains("needs 64"),
            "got: {err}"
        );
        assert!(check_frame(&RgbaImage::new(4, 4)).is_ok());
    }

    #[test]
    fn a_bad_frame_is_an_argument_error_and_a_missing_display_is_unsupported() {
        let bad = map_window_error(WindowError::InvalidFrame("stride mismatch"));
        assert!(matches!(bad, VizError::InvalidArgument(ref m) if m == "stride mismatch"));
        let none = map_window_error(WindowError::NoDisplay("DISPLAY unset".into()));
        assert!(matches!(none, VizError::Unsupported(ref m) if m.contains("no display server")));
    }
}
