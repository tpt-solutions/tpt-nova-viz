// SPDX-License-Identifier: MIT OR Apache-2.0
//! Browser entry point. A volume is held in the page's memory and one slice at a time is drawn
//! on the CPU into RGBA bytes, which the page puts on a canvas with `ImageData`.
//!
//! This is not the WebGPU path. The slice and window/level rule is repeated here so the CPU slice
//! view does not depend on the renderer. The volume readers (NRRD and DICOM) come from
//! `tpt-nova-viz-volume`, which builds for `wasm32`. The page in `web/` shows the slice view.
use tpt_nova_viz_core::{DVec3, VizError};
use tpt_nova_viz_volume::{load_dicom_slices, load_nrrd, Volume};
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
mod gpu;
#[cfg(target_arch = "wasm32")]
pub use gpu::GpuVolumeView;

fn to_js(e: VizError) -> JsValue {
    JsValue::from_str(&e.to_string())
}

/// Slice orientation, as the page passes it: 0 axial, 1 coronal, 2 sagittal.
#[derive(Debug, Clone, Copy)]
enum Axis {
    Axial,
    Coronal,
    Sagittal,
}

fn axis_from(code: u8) -> Result<Axis, JsValue> {
    match code {
        0 => Ok(Axis::Axial),
        1 => Ok(Axis::Coronal),
        2 => Ok(Axis::Sagittal),
        other => Err(JsValue::from_str(&format!(
            "axis must be 0 (axial), 1 (coronal) or 2 (sagittal), not {other}"
        ))),
    }
}

/// Maps `value` into `0..=1` for display with the given window width and centre (level). The
/// same rule as `tpt_nova_viz_volume::window_level`.
fn window_level(value: f32, window: f32, level: f32) -> f32 {
    if window <= 0.0 {
        return if value >= level { 1.0 } else { 0.0 };
    }
    ((value - (level - window * 0.5)) / window).clamp(0.0, 1.0)
}

/// A volume held in memory, x fastest, then y, then z.
#[wasm_bindgen]
pub struct WebVolume {
    pub(crate) dims: [usize; 3],
    spacing: DVec3,
    pub(crate) data: Vec<f32>,
}

impl WebVolume {
    fn checked(dims: [usize; 3], spacing: DVec3, data: Vec<f32>) -> Result<Self, String> {
        if dims.contains(&0) {
            return Err("every dimension must be at least 1".into());
        }
        let n: usize = dims.iter().product();
        if data.len() != n {
            return Err(format!(
                "data has {} values but the dimensions need {n}",
                data.len()
            ));
        }
        Ok(Self {
            dims,
            spacing,
            data,
        })
    }

    fn from_volume(volume: Volume) -> Result<Self, JsValue> {
        Self::checked(volume.dims, volume.spacing, volume.data).map_err(|e| JsValue::from_str(&e))
    }

    fn at(&self, x: usize, y: usize, z: usize) -> f32 {
        let [nx, ny, _] = self.dims;
        self.data[x + nx * (y + ny * z)]
    }

    /// Width and height of the slice, and the voxel coordinates of pixel `(u, v)` in it.
    fn slice_shape(&self, axis: Axis) -> (usize, usize, usize) {
        let [nx, ny, nz] = self.dims;
        match axis {
            Axis::Axial => (nx, ny, nz),
            Axis::Coronal => (nx, nz, ny),
            Axis::Sagittal => (ny, nz, nx),
        }
    }
}

#[wasm_bindgen]
impl WebVolume {
    /// A volume from `data` (x fastest, then y, then z) with voxel sizes in metres.
    #[wasm_bindgen(constructor)]
    pub fn new(
        nx: usize,
        ny: usize,
        nz: usize,
        spacing: &[f64],
        data: &[f32],
    ) -> Result<WebVolume, JsValue> {
        let [sx, sy, sz] = <[f64; 3]>::try_from(spacing)
            .map_err(|_| JsValue::from_str("spacing must have three values"))?;
        Self::checked([nx, ny, nz], DVec3::new(sx, sy, sz), data.to_vec())
            .map_err(|e| JsValue::from_str(&e))
    }

    /// A synthetic phantom of `side` voxels along each edge, for trying the page without a file.
    pub fn phantom(side: usize) -> Result<WebVolume, JsValue> {
        let n = side.max(2);
        let spacing = 1.0 / n as f64;
        let mut data = Vec::with_capacity(n * n * n);
        for z in 0..n {
            for y in 0..n {
                for x in 0..n {
                    let p = DVec3::new(x as f64, y as f64, z as f64) * spacing - DVec3::splat(0.5);
                    let r = p.length();
                    let shell: f32 = if (0.28..=0.36).contains(&r) { 0.5 } else { 0.0 };
                    let core: f32 = if r < 0.18 { 0.9 } else { 0.0 };
                    data.push(shell.max(core));
                }
            }
        }
        Self::checked([n, n, n], DVec3::splat(spacing), data).map_err(|e| JsValue::from_str(&e))
    }

    /// A volume from the bytes of an NRRD file (`.nrrd` or `.nhdr` with its data).
    #[wasm_bindgen(js_name = fromNrrd)]
    pub fn from_nrrd(bytes: &[u8]) -> Result<WebVolume, JsValue> {
        Self::from_volume(load_nrrd(bytes).map_err(to_js)?)
    }

    /// A volume from DICOM files, one `Uint8Array` per file. The slices are ordered by the
    /// reader, not by the order of the array.
    #[wasm_bindgen(js_name = fromDicom)]
    pub fn from_dicom(files: &js_sys::Array) -> Result<WebVolume, JsValue> {
        let bytes: Vec<Vec<u8>> = files
            .iter()
            .map(|f| js_sys::Uint8Array::new(&f).to_vec())
            .collect();
        let (volume, _) = load_dicom_slices(&bytes).map_err(to_js)?;
        Self::from_volume(volume)
    }

    /// Number of slices along the axis (0 axial, 1 coronal, 2 sagittal).
    pub fn slice_count(&self, axis: u8) -> Result<usize, JsValue> {
        let (_, _, count) = self.slice_shape(axis_from(axis)?);
        Ok(count)
    }

    /// Width and height of a slice along the axis, in pixels.
    pub fn slice_size(&self, axis: u8) -> Result<Vec<u32>, JsValue> {
        let (w, h, _) = self.slice_shape(axis_from(axis)?);
        Ok(vec![w as u32, h as u32])
    }

    /// Voxel size in metres along x, y and z.
    pub fn spacing(&self) -> Vec<f64> {
        self.spacing.to_array().to_vec()
    }

    /// One slice as RGBA bytes, row by row from the top, with window and level in `0..=1`. The
    /// index is clamped to the volume.
    pub fn slice_rgba(
        &self,
        axis: u8,
        index: usize,
        window: f32,
        level: f32,
    ) -> Result<Vec<u8>, JsValue> {
        let axis = axis_from(axis)?;
        let (w, h, count) = self.slice_shape(axis);
        let i = index.min(count.saturating_sub(1));
        let mut out = vec![0u8; w * h * 4];
        for v in 0..h {
            for u in 0..w {
                let (x, y, z) = match axis {
                    Axis::Axial => (u, v, i),
                    Axis::Coronal => (u, i, v),
                    Axis::Sagittal => (i, u, v),
                };
                let g = (window_level(self.at(x, y, z), window, level) * 255.0).round() as u8;
                // Image rows run top-down; flip the vertical axis so +v appears upward.
                let row = h - 1 - v;
                let p = (row * w + u) * 4;
                out[p..p + 4].copy_from_slice(&[g, g, g, 255]);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slice_is_flipped_and_windowed() {
        // 2x2x1: values 0 and 1 across the top row, 0.5 on the bottom.
        let v = WebVolume::checked([2, 2, 1], DVec3::ONE, vec![0.0, 1.0, 0.5, 0.5]).unwrap();
        let rgba = v.slice_rgba(0, 0, 1.0, 0.5).unwrap();
        // Row 0 of the image is the top, which is the volume's y = 1 row (values 0.5, 0.5).
        assert_eq!(rgba[0], 128);
        assert_eq!(rgba[4], 128);
        // Row 1 is y = 0 (values 0 and 1).
        assert_eq!(rgba[8], 0);
        assert_eq!(rgba[12], 255);
    }

    #[test]
    fn the_bundled_nrrd_sample_becomes_a_64_cubed_volume() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/ball.nrrd");
        let bytes = std::fs::read(path).unwrap();
        let v = WebVolume::from_nrrd(&bytes).unwrap();
        assert_eq!(v.dims, [64, 64, 64]);
        assert_eq!(v.slice_size(0).unwrap(), vec![64, 64]);
    }

    #[test]
    fn a_mismatched_data_length_is_refused() {
        assert!(WebVolume::checked([2, 2, 2], DVec3::ONE, vec![0.0; 7]).is_err());
    }
}
