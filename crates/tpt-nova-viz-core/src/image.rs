// SPDX-License-Identifier: MIT OR Apache-2.0

/// 8-bit RGBA raster, row-major, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    /// A fully transparent black image.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width as usize * height as usize * 4],
        }
    }

    pub fn get(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }

    pub fn set(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        self.pixels[i..i + 4].copy_from_slice(&rgba);
    }

    /// Copies `tile` into this image with its top-left corner at `(x, y)`.
    pub fn blit(&mut self, tile: &RgbaImage, x: u32, y: u32) {
        for ty in 0..tile.height {
            for tx in 0..tile.width {
                self.set(x + tx, y + ty, tile.get(tx, ty));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blit_places_tile() {
        let mut big = RgbaImage::new(4, 4);
        let mut tile = RgbaImage::new(2, 2);
        tile.set(1, 1, [9, 8, 7, 255]);
        big.blit(&tile, 2, 2);
        assert_eq!(big.get(3, 3), [9, 8, 7, 255]);
        assert_eq!(big.get(0, 0), [0, 0, 0, 0]);
    }
}
