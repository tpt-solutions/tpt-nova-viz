// SPDX-License-Identifier: MIT OR Apache-2.0
//! Headerless raw volumes and the `volume_loader_driver` dispatch.
use crate::{dicom, load_nrrd, Volume, VolumeDataSource, VolumeFormat};
use std::path::Path;
use tpt_nova_viz_core::{DVec3, VizError, VizResult};

/// Parses a raw format name (`"u8"`, `"u16"`, `"f32"`, and common aliases).
pub fn parse_raw_format(s: &str) -> Option<VolumeFormat> {
    match s.to_ascii_lowercase().as_str() {
        "u8" | "uint8" | "raw8" => Some(VolumeFormat::Raw8),
        "u16" | "uint16" | "raw16" => Some(VolumeFormat::Raw16),
        "f32" | "float" | "float32" => Some(VolumeFormat::Float32),
        _ => None,
    }
}

/// Decodes little-endian raw samples of `format` into `f32`.
pub fn load_raw(
    bytes: &[u8],
    dims: [usize; 3],
    spacing: DVec3,
    format: VolumeFormat,
) -> VizResult<Volume> {
    let n = dims.iter().product::<usize>();
    let width = match format {
        VolumeFormat::Raw8 => 1,
        VolumeFormat::Raw16 => 2,
        VolumeFormat::Float32 => 4,
    };
    if bytes.len() != n * width {
        return Err(VizError::Format(format!(
            "raw data is {} bytes; {} voxels of {width} bytes need {}",
            bytes.len(),
            n,
            n * width
        )));
    }
    let data: Vec<f32> = match format {
        VolumeFormat::Raw8 => bytes.iter().map(|&b| b as f32).collect(),
        VolumeFormat::Raw16 => bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]) as f32)
            .collect(),
        VolumeFormat::Float32 => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect(),
    };
    Volume::new(dims, spacing, data)
}

/// Loads a volume from a [`VolumeDataSource`]. Generated sources run their generator.
pub fn load_volume(source: &VolumeDataSource) -> VizResult<Volume> {
    match source {
        VolumeDataSource::Raw { path, format } => Err(VizError::InvalidArgument(format!(
            "raw volumes need dimensions; call load_raw directly for {} ({format:?})",
            path.display()
        ))),
        VolumeDataSource::Nrrd { path } => load_nrrd(&std::fs::read(path)?),
        VolumeDataSource::Dicom { path } => {
            let bytes = std::fs::read(path)?;
            dicom::load_dicom_slices(&[bytes]).map(|(v, _)| v)
        }
        VolumeDataSource::Generated { generator } => {
            let dims = generator.dimensions();
            Volume::new(dims, generator.spacing(), generator.generate())
        }
    }
}

/// Infers a DICOM or NRRD source from the file extension, for convenience.
pub fn source_for_path(path: &Path) -> Option<VolumeDataSource> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "nrrd" | "nhdr" => Some(VolumeDataSource::Nrrd { path: path.into() }),
        "dcm" | "dicom" => Some(VolumeDataSource::Dicom { path: path.into() }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_formats_decode() {
        let v = load_raw(&[1, 2, 3, 4], [2, 2, 1], DVec3::ONE, VolumeFormat::Raw8).unwrap();
        assert_eq!(v.data, vec![1.0, 2.0, 3.0, 4.0]);
        let v16 = load_raw(
            &[0x34, 0x12, 0, 0],
            [2, 1, 1],
            DVec3::ONE,
            VolumeFormat::Raw16,
        )
        .unwrap();
        assert_eq!(v16.data, vec![4660.0, 0.0]);
        let f = load_raw(
            &1.5f32.to_le_bytes(),
            [1, 1, 1],
            DVec3::ONE,
            VolumeFormat::Float32,
        )
        .unwrap();
        assert_eq!(f.data, vec![1.5]);
        assert!(load_raw(&[1, 2, 3], [2, 2, 1], DVec3::ONE, VolumeFormat::Raw8).is_err());
        assert_eq!(parse_raw_format("U16"), Some(VolumeFormat::Raw16));
    }
}
