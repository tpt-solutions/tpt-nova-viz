// SPDX-License-Identifier: MIT OR Apache-2.0
//! PNG and JPEG encoding through the `image` crate (MIT/Apache-2.0).
use std::io::Cursor;
use std::path::Path;
use tpt_nova_viz_core::{RgbaImage, VizError, VizResult};

/// Image encoder driver (`export_encoder_driver`).
pub trait ImageEncoder: Send + Sync {
    fn name(&self) -> &'static str;
    fn encode(&self, img: &RgbaImage) -> VizResult<Vec<u8>>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PngEncoder;

#[derive(Debug, Clone, Copy)]
pub struct JpegEncoder {
    /// 1–100.
    pub quality: u8,
}

fn to_dynamic(img: &RgbaImage) -> VizResult<image::DynamicImage> {
    image::RgbaImage::from_raw(img.width, img.height, img.pixels.clone())
        .map(image::DynamicImage::ImageRgba8)
        .ok_or_else(|| VizError::Format("pixel buffer does not match image size".into()))
}

fn io_err(e: image::ImageError) -> VizError {
    VizError::Format(format!("image encoding failed: {e}"))
}

pub fn encode_png(img: &RgbaImage) -> VizResult<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    to_dynamic(img)?
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(io_err)?;
    Ok(out.into_inner())
}

pub fn encode_jpeg(img: &RgbaImage, quality: u8) -> VizResult<Vec<u8>> {
    if quality == 0 || quality > 100 {
        return Err(VizError::InvalidArgument(
            "JPEG quality must be 1..=100".into(),
        ));
    }
    // JPEG has no alpha: composite over white first.
    let mut rgb = image::RgbImage::new(img.width, img.height);
    for y in 0..img.height {
        for x in 0..img.width {
            let [r, g, b, a] = img.get(x, y);
            let a = a as u32;
            let mix = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
            rgb.put_pixel(x, y, image::Rgb([mix(r), mix(g), mix(b)]));
        }
    }
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    image::DynamicImage::ImageRgb8(rgb)
        .write_with_encoder(enc)
        .map_err(io_err)?;
    Ok(out)
}

impl ImageEncoder for PngEncoder {
    fn name(&self) -> &'static str {
        "png"
    }
    fn encode(&self, img: &RgbaImage) -> VizResult<Vec<u8>> {
        encode_png(img)
    }
}

impl ImageEncoder for JpegEncoder {
    fn name(&self) -> &'static str {
        "jpeg"
    }
    fn encode(&self, img: &RgbaImage) -> VizResult<Vec<u8>> {
        encode_jpeg(img, self.quality)
    }
}

/// Writes `img` to `path`, choosing PNG or JPEG from the extension.
pub fn write_image(img: &RgbaImage, path: &Path) -> VizResult<()> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let bytes = match ext.as_str() {
        "png" => encode_png(img)?,
        "jpg" | "jpeg" => encode_jpeg(img, 90)?,
        other => return Err(VizError::Unsupported(format!("image extension .{other}"))),
    };
    std::fs::write(path, bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_round_trip_preserves_pixels() {
        let mut img = RgbaImage::new(3, 2);
        img.set(2, 1, [10, 200, 30, 255]);
        let bytes = encode_png(&img).unwrap();
        let back = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert_eq!(back.dimensions(), (3, 2));
        assert_eq!(back.get_pixel(2, 1).0, [10, 200, 30, 255]);
    }

    #[test]
    fn jpeg_is_produced_and_quality_checked() {
        let mut img = RgbaImage::new(16, 16);
        for p in img.pixels.as_chunks_mut::<4>().0 {
            p.copy_from_slice(&[200, 50, 50, 255]);
        }
        let bytes = encode_jpeg(&img, 85).unwrap();
        assert_eq!(&bytes[..2], &[0xFF, 0xD8]);
        assert!(encode_jpeg(&img, 0).is_err());
        assert_eq!(JpegEncoder { quality: 80 }.name(), "jpeg");
    }
}
