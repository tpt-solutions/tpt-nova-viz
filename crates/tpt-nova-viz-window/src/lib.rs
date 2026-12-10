// SPDX-License-Identifier: MIT OR Apache-2.0
//! Presents a CPU frame (`RgbaImage`) in a `tpt-window` window. M5.1 spike, Windows only.
//!
//! `tpt-window` has no CPU present path, so this blits the frame into the window's device
//! context with GDI, using the HWND from the window's raw handle. Other platforms need their
//! own blit (see TODO M5.1).
#![cfg(windows)]

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tpt_nova_viz_core::{RgbaImage, VizError, VizResult};
use tpt_window::{SurfaceTarget, Window};
use windows_sys::Win32::Graphics::Gdi::{
    GetDC, ReleaseDC, SetDIBitsToDevice, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};

/// Draws `frame` at the top-left of `window`'s client area, one device pixel per frame pixel.
///
/// The frame is converted from RGBA to the BGRA order GDI expects. Alpha is ignored, because the
/// window is opaque. The frame is not scaled, so it should match the client size.
pub fn present(window: &Window, frame: &RgbaImage) -> VizResult<()> {
    let target = SurfaceTarget::new(window);
    let handle = target
        .window_handle()
        .map_err(|e| VizError::Unsupported(format!("window handle: {e}")))?;
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return Err(VizError::Unsupported("window is not a Win32 window".into()));
    };
    let hwnd = win32.hwnd.get() as *mut core::ffi::c_void;

    let (w, h) = (frame.width, frame.height);
    let mut bgra = Vec::with_capacity(frame.pixels.len());
    for px in frame.pixels.as_chunks::<4>().0 {
        bgra.extend_from_slice(&[px[2], px[1], px[0], 255]);
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            // Negative height: rows run top-down, as in the frame.
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [Default::default()],
    };
    // SAFETY: `hwnd` is the live window's handle (borrowed from `window`, which outlives this
    // call). The DC is released before returning. `bgra` holds w * h * 4 bytes and `info`
    // describes exactly that layout.
    unsafe {
        let hdc = GetDC(hwnd);
        if hdc.is_null() {
            return Err(VizError::Unsupported("GetDC failed".into()));
        }
        SetDIBitsToDevice(
            hdc,
            0,
            0,
            w,
            h,
            0,
            0,
            0,
            h,
            bgra.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(hwnd, hdc);
    }
    Ok(())
}
