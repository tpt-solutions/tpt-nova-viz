// SPDX-License-Identifier: MIT OR Apache-2.0
//! The colour and depth buffers of one frame, and the conversions to and from RGBA8.
use tpt_nova_viz_core::RgbaImage;

/// One frame: straight-alpha RGBA in `0..=1`, and a depth per pixel where smaller is nearer.
/// Depth starts at 1, the far plane, so anything drawn wins against the background.
pub(crate) struct Frame {
    pub width: usize,
    pub height: usize,
    pub color: Vec<[f32; 4]>,
    pub depth: Vec<f32>,
}

impl Frame {
    /// A frame cleared to `background`.
    pub fn new(width: u32, height: u32, background: [u8; 4]) -> Self {
        let width = width as usize;
        let height = height as usize;
        Self {
            width,
            height,
            color: vec![unit(background); width * height],
            depth: vec![1.0; width * height],
        }
    }

    /// Index of pixel `(x, y)`. The caller checks the bounds.
    pub fn index(&self, x: usize, y: usize) -> usize {
        y * self.width + x
    }

    /// Writes `rgba` and `depth` at `(x, y)`, replacing what was there.
    pub fn put(&mut self, x: usize, y: usize, depth: f32, rgba: [f32; 4]) {
        let i = self.index(x, y);
        self.depth[i] = depth;
        self.color[i] = rgba;
    }

    /// Blends `rgba` over pixel `(x, y)` with straight-alpha source-over. Depth is not written.
    pub fn blend(&mut self, x: usize, y: usize, rgba: [f32; 4]) {
        let i = self.index(x, y);
        let a = rgba[3];
        let dst = self.color[i];
        let out_a = a + dst[3] * (1.0 - a);
        self.color[i] = [
            rgba[0] * a + dst[0] * (1.0 - a),
            rgba[1] * a + dst[1] * (1.0 - a),
            rgba[2] * a + dst[2] * (1.0 - a),
            out_a,
        ];
    }

    /// Copies the frame into `image` as RGBA8.
    pub fn write_to(&self, image: &mut RgbaImage) {
        for (dst, src) in image
            .pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(&self.color)
        {
            *dst = to_u8(*src);
        }
    }
}

/// RGBA8 to the unit range.
pub(crate) fn unit(c: [u8; 4]) -> [f32; 4] {
    c.map(|v| f32::from(v) / 255.0)
}

/// The unit range to RGBA8, rounded to the nearest value.
pub(crate) fn to_u8(c: [f32; 4]) -> [u8; 4] {
    c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}
