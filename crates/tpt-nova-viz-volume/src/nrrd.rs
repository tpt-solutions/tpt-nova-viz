// SPDX-License-Identifier: MIT OR Apache-2.0
//! NRRD reader: 3D scalar data with `raw` or `ascii` encoding, inline data only.
//! Compressed encodings (gzip, bzip2) are reported as unsupported.
use crate::{load_raw, Volume, VolumeFormat};
use tpt_nova_viz_core::{DVec3, VizError, VizResult};

/// Parses an NRRD file, returning the volume.
pub fn parse_nrrd(bytes: &[u8]) -> VizResult<Volume> {
    load_nrrd(bytes)
}

/// Reads an NRRD file held in memory.
pub fn load_nrrd(bytes: &[u8]) -> VizResult<Volume> {
    if !bytes.starts_with(b"NRRD") {
        return Err(VizError::Format("missing NRRD magic".into()));
    }
    // Header ends at the first empty line; data follows it.
    let (header_end, data_start) = find_header_end(bytes)
        .ok_or_else(|| VizError::Format("NRRD header has no terminating blank line".into()))?;
    let header = std::str::from_utf8(&bytes[..header_end])
        .map_err(|_| VizError::Format("NRRD header is not UTF-8".into()))?;

    let mut kind = None;
    let mut dim = None;
    let mut sizes: Option<Vec<usize>> = None;
    let mut encoding = None;
    let mut little = true;
    let mut spacings: Option<Vec<f64>> = None;
    for line in header.lines().skip(1) {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "type" => kind = Some(value.to_ascii_lowercase()),
            "dimension" => dim = value.parse::<usize>().ok(),
            "sizes" => {
                sizes = Some(
                    value
                        .split_whitespace()
                        .map(|s| s.parse())
                        .collect::<Result<_, _>>()
                        .map_err(|_| VizError::Format("bad NRRD sizes".into()))?,
                )
            }
            "encoding" => encoding = Some(value.to_ascii_lowercase()),
            "endian" => little = value.eq_ignore_ascii_case("little"),
            "spacings" => {
                spacings = Some(
                    value
                        .split_whitespace()
                        .map(|s| s.parse::<f64>())
                        .collect::<Result<_, _>>()
                        .map_err(|_| VizError::Format("bad NRRD spacings".into()))?,
                )
            }
            "data file" | "datafile" => {
                return Err(VizError::Unsupported("external NRRD data files".into()))
            }
            _ => {}
        }
    }
    if dim != Some(3) {
        return Err(VizError::Unsupported(
            "only 3D NRRD volumes are supported".into(),
        ));
    }
    let sizes = sizes.ok_or_else(|| VizError::Format("NRRD without sizes".into()))?;
    if sizes.len() != 3 {
        return Err(VizError::Format("NRRD sizes must have 3 entries".into()));
    }
    let dims = [sizes[0], sizes[1], sizes[2]];
    let spacing = match spacings {
        Some(s) if s.len() == 3 && s.iter().all(|v| v.is_finite() && *v > 0.0) => {
            DVec3::new(s[0], s[1], s[2])
        }
        _ => DVec3::ONE,
    };
    let body = &bytes[data_start..];
    match encoding.as_deref() {
        Some("raw") => {
            let (format, width) = match kind.as_deref() {
                Some("uchar") | Some("uint8") | Some("uint8_t") => (VolumeFormat::Raw8, 1),
                Some("ushort") | Some("uint16") | Some("uint16_t") => (VolumeFormat::Raw16, 2),
                Some("float") => (VolumeFormat::Float32, 4),
                other => {
                    return Err(VizError::Unsupported(format!("NRRD type {other:?}")));
                }
            };
            // Check the size before any copy, so a header cannot force a large allocation.
            let n = nrrd_byte_len(dims, width)?;
            if body.len() < n {
                return Err(VizError::Format(
                    "NRRD data shorter than sizes imply".into(),
                ));
            }
            if !little && width > 1 {
                let swapped: Vec<u8> = body[..n]
                    .chunks_exact(width)
                    .flat_map(|c| c.iter().rev().copied())
                    .collect();
                return load_raw(&swapped, dims, spacing, format);
            }
            load_raw(&body[..n], dims, spacing, format)
        }
        Some("ascii") | Some("text") | Some("txt") => {
            let text = std::str::from_utf8(body)
                .map_err(|_| VizError::Format("ASCII NRRD data is not UTF-8".into()))?;
            let data: Vec<f32> = text
                .split_whitespace()
                .map(|s| s.parse::<f32>())
                .collect::<Result<_, _>>()
                .map_err(|_| VizError::Format("bad number in ASCII NRRD data".into()))?;
            Volume::new(dims, spacing, data)
        }
        Some(other) => Err(VizError::Unsupported(format!("NRRD encoding {other}"))),
        None => Err(VizError::Format("NRRD without encoding".into())),
    }
}

/// Returns `(header_end, data_start)`: the header is `bytes[..header_end]` and data begins at `data_start`.
/// Byte count of `dims` samples of `width` bytes each. Rejects zero sizes and overflow,
/// so a hostile `sizes:` line cannot wrap around the length check.
fn nrrd_byte_len(dims: [usize; 3], width: usize) -> VizResult<usize> {
    if dims.contains(&0) {
        return Err(VizError::Format("NRRD sizes must be positive".into()));
    }
    tpt_nova_viz_core::limits::checked_product(&dims)
        .filter(|&n| n <= tpt_nova_viz_core::limits::MAX_VOXELS)
        .and_then(|voxels| voxels.checked_mul(width))
        .ok_or_else(|| VizError::Format("NRRD sizes overflow or exceed the voxel limit".into()))
}

fn find_header_end(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut i = 0;
    while i < bytes.len() {
        let rest = &bytes[i..];
        let nl = rest.iter().position(|&b| b == b'\n')?;
        if nl == 0 {
            return Some((i, i + 1));
        }
        i += nl + 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_little_endian_u16_with_spacing() {
        let mut bytes = b"NRRD0004\ntype: ushort\ndimension: 3\nsizes: 2 1 1\nspacings: 0.5 0.5 2\nencoding: raw\nendian: little\n\n".to_vec();
        bytes.extend_from_slice(&[1, 0, 2, 0]);
        let v = load_nrrd(&bytes).unwrap();
        assert_eq!(v.dims, [2, 1, 1]);
        assert_eq!(v.data, vec![1.0, 2.0]);
        assert_eq!(v.spacing, DVec3::new(0.5, 0.5, 2.0));
    }

    #[test]
    fn big_endian_and_ascii() {
        let mut be =
            b"NRRD0004\ntype: ushort\ndimension: 3\nsizes: 1 1 1\nencoding: raw\nendian: big\n\n"
                .to_vec();
        be.extend_from_slice(&[1, 2]);
        assert_eq!(load_nrrd(&be).unwrap().data, vec![258.0]);
        let ascii =
            b"NRRD0004\ntype: float\ndimension: 3\nsizes: 2 1 1\nencoding: ascii\n\n1.5 2.5\n";
        assert_eq!(load_nrrd(ascii).unwrap().data, vec![1.5, 2.5]);
    }

    #[test]
    fn huge_or_zero_sizes_are_rejected_without_panic() {
        // Product of the sizes overflows usize; the header must be refused, not wrapped.
        let huge = b"NRRD0004\ntype: uchar\ndimension: 3\nsizes: 4294967295 4294967295 4294967295\nencoding: raw\nendian: little\n\nxx";
        assert!(matches!(load_nrrd(huge), Err(VizError::Format(_))));
        let zero = b"NRRD0004\ntype: uchar\ndimension: 3\nsizes: 0 1 1\nencoding: raw\nendian: little\n\nxx";
        assert!(matches!(load_nrrd(zero), Err(VizError::Format(_))));
    }

    #[test]
    fn unsupported_encodings_are_reported() {
        let gz = b"NRRD0004\ntype: uchar\ndimension: 3\nsizes: 1 1 1\nencoding: gzip\n\n\x00";
        assert!(matches!(load_nrrd(gz), Err(VizError::Unsupported(_))));
        assert!(matches!(load_nrrd(b"PNG"), Err(VizError::Format(_))));
    }
}
