// SPDX-License-Identifier: MIT OR Apache-2.0
//! Minimal DICOM reader for uncompressed grayscale images: implicit and explicit VR,
//! little endian. Each file contributes one or more frames; files are stacked in order.
//! Encapsulated (compressed) pixel data is reported as unsupported.
use crate::{rle, Volume};
use std::cell::Cell;
use tpt_nova_viz_core::limits::{checked_product, MAX_NESTING};
use tpt_nova_viz_core::{DVec3, VizError, VizResult};

/// Header facts taken from the first slice.
#[derive(Debug, Clone, PartialEq)]
pub struct DicomInfo {
    pub rows: usize,
    pub columns: usize,
    pub frames: usize,
    pub bits_allocated: u16,
    pub signed: bool,
    pub transfer_syntax: String,
    pub rescale_slope: f32,
    pub rescale_intercept: f32,
}

const TS_IMPLICIT_LE: &str = "1.2.840.10008.1.2";
const TS_EXPLICIT_LE: &str = "1.2.840.10008.1.2.1";
const TS_RLE: &str = "1.2.840.10008.1.2.5";

/// `(tag, explicit VR, value length, header size)`.
type Header = ((u16, u16), Option<[u8; 2]>, usize, usize);

#[derive(Debug, Default)]
struct Element {
    tag: (u16, u16),
    value: Vec<u8>,
    /// Encapsulated (compressed) pixel data: one entry per fragment, basic offset table excluded.
    fragments: Vec<Vec<u8>>,
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn ds_value(bytes: &[u8]) -> Option<f32> {
    std::str::from_utf8(bytes)
        .ok()?
        .trim_matches(|c: char| c == '\0' || c == ' ')
        .parse()
        .ok()
}

/// Reads elements of a dataset from `pos` to `end` (or until a delimiter when `end` is None)
/// and collects the ones this reader needs. Nested sequences are skipped.
struct Reader<'a> {
    b: &'a [u8],
    explicit: bool,
    /// Current undefined-length sequence nesting, bounded by `MAX_NESTING`.
    nest: Cell<usize>,
}

impl<'a> Reader<'a> {
    fn read_header(&self, pos: usize) -> VizResult<Header> {
        // Returns (tag, vr, value_length or 0xFFFF_FFFF, header_size).
        if pos + 8 > self.b.len() {
            return Err(VizError::Format("DICOM element header truncated".into()));
        }
        let tag = (u16_at(self.b, pos), u16_at(self.b, pos + 2));
        if tag.0 == 0xFFFE {
            // Item and delimiter tags never carry an explicit VR.
            return Ok((tag, None, u32_at(self.b, pos + 4) as usize, 8));
        }
        if self.explicit {
            let vr = [self.b[pos + 4], self.b[pos + 5]];
            let long = matches!(
                &vr,
                b"OB"
                    | b"OW"
                    | b"OF"
                    | b"SQ"
                    | b"UN"
                    | b"UT"
                    | b"UC"
                    | b"UR"
                    | b"OD"
                    | b"OL"
                    | b"OV"
                    | b"SV"
                    | b"UV"
            );
            if long {
                if pos + 12 > self.b.len() {
                    return Err(VizError::Format("DICOM element header truncated".into()));
                }
                Ok((tag, Some(vr), u32_at(self.b, pos + 8) as usize, 12))
            } else {
                Ok((tag, Some(vr), u16_at(self.b, pos + 6) as usize, 8))
            }
        } else {
            Ok((tag, None, u32_at(self.b, pos + 4) as usize, 8))
        }
    }

    /// Parses elements until the end of the buffer, collecting into `out`.
    fn elements(&self, mut pos: usize, end: usize, out: &mut Vec<Element>) -> VizResult<usize> {
        while pos + 8 <= end {
            let (tag, _vr, len, header) = self.read_header(pos)?;
            if tag == (0xFFFE, 0xE0DD) || tag == (0xFFFE, 0xE00D) {
                return Ok(pos + header);
            }
            let body = pos + header;
            if len == 0xFFFF_FFFF {
                if tag == (0x7FE0, 0x0010) {
                    // Encapsulated pixel data: keep the fragments for the codec.
                    let (fragments, next) = self.fragments(body, end)?;
                    out.push(Element {
                        tag,
                        value: Vec::new(),
                        fragments,
                    });
                    pos = next;
                    continue;
                }
                // Undefined length: a sequence; skip to its delimiter.
                let next = self.skip_undefined(body, end)?;
                pos = next;
                continue;
            }
            let stop = body.checked_add(len).filter(|&s| s <= end).ok_or_else(|| {
                VizError::Format(format!(
                    "element {:04X},{:04X} overruns the data",
                    tag.0, tag.1
                ))
            })?;
            out.push(Element {
                tag,
                value: self.b[body..stop].to_vec(),
                fragments: Vec::new(),
            });
            pos = stop;
        }
        Ok(pos)
    }

    /// Reads encapsulated pixel data items from `body` up to the sequence delimiter.
    /// The first item is the basic offset table and is skipped.
    fn fragments(&self, body: usize, end: usize) -> VizResult<(Vec<Vec<u8>>, usize)> {
        let mut pos = body;
        let mut fragments = Vec::new();
        let mut first = true;
        while pos + 8 <= end {
            let (tag, _, len, header) = self.read_header(pos)?;
            if tag == (0xFFFE, 0xE0DD) {
                return Ok((fragments, pos + header));
            }
            if tag != (0xFFFE, 0xE000) || len == 0xFFFF_FFFF {
                return Err(VizError::Format("malformed encapsulated pixel data".into()));
            }
            let start = pos + header;
            let stop = start
                .checked_add(len)
                .filter(|&s| s <= end)
                .ok_or_else(|| VizError::Format("pixel fragment overruns the data".into()))?;
            if first {
                first = false;
            } else {
                fragments.push(self.b[start..stop].to_vec());
            }
            pos = stop;
        }
        Err(VizError::Format(
            "encapsulated pixel data without delimiter".into(),
        ))
    }

    fn skip_undefined(&self, body: usize, end: usize) -> VizResult<usize> {
        // Items may nest sequences, so bound the depth before recursing.
        let depth = self.nest.get();
        if depth >= MAX_NESTING {
            return Err(VizError::Format(format!(
                "DICOM sequences nested deeper than {MAX_NESTING}"
            )));
        }
        self.nest.set(depth + 1);
        let result = self.skip_undefined_body(body, end);
        self.nest.set(depth);
        result
    }

    fn skip_undefined_body(&self, body: usize, end: usize) -> VizResult<usize> {
        // Walk items until the sequence delimiter; items may themselves be undefined length.
        let mut pos = body;
        let mut scratch = Vec::new();
        while pos + 8 <= end {
            let (tag, _, len, header) = self.read_header(pos)?;
            if tag == (0xFFFE, 0xE0DD) {
                return Ok(pos + header);
            }
            if tag == (0xFFFE, 0xE000) {
                let item_body = pos + header;
                if len == 0xFFFF_FFFF {
                    pos = self.elements(item_body, end, &mut scratch)?;
                } else {
                    // `len` is file-controlled: an overflowing or out-of-range item ends the scan.
                    pos = item_body
                        .checked_add(len)
                        .filter(|&p| p <= end)
                        .ok_or_else(|| VizError::Format("DICOM item overruns the data".into()))?;
                }
                scratch.clear();
                continue;
            }
            return Err(VizError::Format(
                "unexpected tag inside undefined-length sequence".into(),
            ));
        }
        Err(VizError::Format(
            "undefined-length sequence without delimiter".into(),
        ))
    }
}

fn find(els: &[Element], tag: (u16, u16)) -> Option<&[u8]> {
    els.iter()
        .find(|e| e.tag == tag)
        .map(|e| e.value.as_slice())
}

fn us(els: &[Element], tag: (u16, u16)) -> Option<u16> {
    find(els, tag)
        .filter(|v| v.len() >= 2)
        .map(|v| u16::from_le_bytes([v[0], v[1]]))
}

/// Parses a backslash-separated decimal string (DS), requiring every value to parse.
fn ds_list(bytes: &[u8]) -> Option<Vec<f64>> {
    std::str::from_utf8(bytes)
        .ok()?
        .trim_matches(|c: char| c == '\0' || c == ' ')
        .split('\\')
        .map(|x| x.trim().parse::<f64>().ok())
        .collect()
}

/// Distance of a slice along its normal, from `ImagePositionPatient` and
/// `ImageOrientationPatient`. The normal is the cross product of the row and column direction
/// cosines. `None` when either tag is missing or malformed.
fn slice_position(els: &[Element]) -> Option<f64> {
    let ipp = ds_list(find(els, (0x0020, 0x0032))?)?;
    let iop = ds_list(find(els, (0x0020, 0x0037))?)?;
    if ipp.len() < 3 || iop.len() < 6 {
        return None;
    }
    let (r, c) = (&iop[0..3], &iop[3..6]);
    let normal = [
        r[1] * c[2] - r[2] * c[1],
        r[2] * c[0] - r[0] * c[2],
        r[0] * c[1] - r[1] * c[0],
    ];
    Some(ipp[0] * normal[0] + ipp[1] * normal[1] + ipp[2] * normal[2])
}

/// Indices of `files` in stacking order. When every file has a slice position the order is
/// ascending position (a stable sort); otherwise it is the given order. A file that fails to
/// parse counts as having no position here, and the parse error is reported by the caller.
fn slice_order(files: &[Vec<u8>]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..files.len()).collect();
    let positions: Option<Vec<f64>> = files
        .iter()
        .map(|b| parse_file(b).ok().and_then(|(els, _)| slice_position(&els)))
        .collect();
    if let Some(pos) = positions {
        order.sort_by(|&a, &b| pos[a].total_cmp(&pos[b]));
    }
    order
}

/// Parses DICOM files (one per slice) into a volume.
///
/// Slices are stacked by their position along the slice normal when every file has
/// `ImagePositionPatient` and `ImageOrientationPatient`. Otherwise they are stacked in the
/// order given.
///
/// Voxels are converted with `RescaleSlope`/`RescaleIntercept`. Spacing uses
/// `PixelSpacing` (row, column) in millimetres and `SliceThickness`, converted to metres.
pub fn load_dicom_slices(files: &[Vec<u8>]) -> VizResult<(Volume, DicomInfo)> {
    if files.is_empty() {
        return Err(VizError::InvalidArgument("no DICOM files given".into()));
    }
    let mut slices: Vec<f32> = Vec::new();
    let mut info: Option<DicomInfo> = None;
    let mut spacing = DVec3::ONE;
    for &i in &slice_order(files) {
        let bytes = &files[i];
        let (els, ts) = parse_file(bytes)?;
        let rows = us(&els, (0x0028, 0x0010))
            .ok_or_else(|| VizError::Format("missing Rows".into()))? as usize;
        let cols = us(&els, (0x0028, 0x0011))
            .ok_or_else(|| VizError::Format("missing Columns".into()))? as usize;
        let bits = us(&els, (0x0028, 0x0100)).unwrap_or(16);
        let signed = us(&els, (0x0028, 0x0103)).unwrap_or(0) == 1;
        let spp = us(&els, (0x0028, 0x0002)).unwrap_or(1);
        if spp != 1 {
            return Err(VizError::Unsupported(
                "only grayscale (1 sample per pixel) DICOM".into(),
            ));
        }
        let frames = find(&els, (0x0028, 0x0008))
            .and_then(|v| std::str::from_utf8(v).ok()?.trim().parse::<usize>().ok())
            .unwrap_or(1)
            .max(1);
        let slope = find(&els, (0x0028, 0x1053))
            .and_then(ds_value)
            .unwrap_or(1.0);
        let intercept = find(&els, (0x0028, 0x1052))
            .and_then(ds_value)
            .unwrap_or(0.0);
        let width = match bits {
            8 => 1,
            16 => 2,
            other => return Err(VizError::Unsupported(format!("{other}-bit DICOM pixels"))),
        };
        // Every slice of a series must share the first slice's grid and sample format.
        if rows == 0 || cols == 0 {
            return Err(VizError::Format(
                "DICOM Rows and Columns must be positive".into(),
            ));
        }
        if let Some(first) = &info {
            if (
                first.rows,
                first.columns,
                first.bits_allocated,
                first.signed,
            ) != (rows, cols, bits, signed)
            {
                return Err(VizError::Format(format!(
                    "DICOM slice is {rows} x {cols} ({bits}-bit), but the first slice is {} x {} ({}-bit)",
                    first.rows, first.columns, first.bits_allocated
                )));
            }
        }
        let pixel_element = els
            .iter()
            .find(|e| e.tag == (0x7FE0, 0x0010))
            .ok_or_else(|| VizError::Format("missing PixelData".into()))?;
        let decoded;
        let pixels: &[u8] = if ts == TS_RLE {
            let mut buf = Vec::new();
            for frag in &pixel_element.fragments {
                buf.extend(rle::decode_frame(frag, rows, cols, bits)?);
            }
            decoded = buf;
            &decoded
        } else if !pixel_element.fragments.is_empty() {
            return Err(VizError::Unsupported(format!(
                "compressed DICOM transfer syntax {ts}"
            )));
        } else {
            &pixel_element.value
        };
        let file_voxels = checked_product(&[rows, cols, frames])
            .filter(|&n| n <= tpt_nova_viz_core::limits::MAX_VOXELS)
            .ok_or_else(|| VizError::Format("DICOM file is larger than the voxel limit".into()))?;
        let needed = file_voxels
            .checked_mul(width)
            .ok_or_else(|| VizError::Format("DICOM pixel data size overflows".into()))?;
        if pixels.len() < needed {
            return Err(VizError::Format(
                "PixelData shorter than Rows x Columns x frames".into(),
            ));
        }
        for v in pixels[..needed].chunks_exact(width) {
            let raw = match (width, signed) {
                (1, _) => v[0] as f32,
                (_, true) => i16::from_le_bytes([v[0], v[1]]) as f32,
                _ => u16::from_le_bytes([v[0], v[1]]) as f32,
            };
            slices.push(raw * slope + intercept);
        }
        if info.is_none() {
            let ps = find(&els, (0x0028, 0x0030))
                .and_then(|v| std::str::from_utf8(v).ok())
                .map(|s| {
                    s.trim_matches(|c: char| c == '\0' || c == ' ')
                        .split('\\')
                        .filter_map(|x| x.parse::<f64>().ok())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let thick = find(&els, (0x0018, 0x0050))
                .and_then(ds_value)
                .map(f64::from)
                .unwrap_or(1.0);
            let row_mm = ps.first().copied().unwrap_or(1.0);
            let col_mm = ps.get(1).copied().unwrap_or(row_mm);
            spacing = DVec3::new(col_mm, row_mm, thick) * 1e-3;
            info = Some(DicomInfo {
                rows,
                columns: cols,
                frames,
                bits_allocated: bits,
                signed,
                transfer_syntax: ts,
                rescale_slope: slope,
                rescale_intercept: intercept,
            });
        }
    }
    let info = info.ok_or_else(|| VizError::Format("no DICOM slice was parsed".into()))?;
    let plane = checked_product(&[info.rows, info.columns])
        .filter(|&p| p > 0)
        .ok_or_else(|| VizError::Format("DICOM slice has no pixels".into()))?;
    let dims = [info.columns, info.rows, slices.len() / plane];
    let spacing = if spacing.cmpgt(DVec3::ZERO).all() {
        spacing
    } else {
        DVec3::ONE
    };
    let volume = Volume::new(dims, spacing, slices)?;
    Ok((volume, info))
}

/// Loads every regular file in `dir` as one series with [`load_dicom_slices`].
///
/// Files are read in file-name order, then stacked by slice position when every file has
/// `ImagePositionPatient` and `ImageOrientationPatient`. Name order is the fallback.
pub fn load_dicom_dir(dir: &std::path::Path) -> VizResult<(Volume, DicomInfo)> {
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_file() {
            paths.push(path);
        }
    }
    paths.sort();
    let files = paths
        .iter()
        .map(|p| {
            std::fs::read(p).map_err(|e| {
                VizError::Io(std::io::Error::new(
                    e.kind(),
                    format!("{}: {e}", p.display()),
                ))
            })
        })
        .collect::<VizResult<Vec<_>>>()?;
    load_dicom_slices(&files)
}

/// Returns the elements of one file and its transfer syntax UID.
fn parse_file(b: &[u8]) -> VizResult<(Vec<Element>, String)> {
    let start = if b.len() >= 132 && &b[128..132] == b"DICM" {
        132
    } else {
        0
    };
    // File meta information (group 0002) is always explicit VR little endian. Read only that
    // group here; the dataset's VR style depends on the transfer syntax found in it.
    let meta_reader = Reader {
        b,
        explicit: true,
        nest: Cell::new(0),
    };
    let mut meta = Vec::new();
    let mut pos = start;
    while pos + 8 <= b.len() {
        let (tag, _, len, header) = meta_reader.read_header(pos)?;
        if tag.0 != 0x0002 || len == 0xFFFF_FFFF {
            break;
        }
        let body = pos + header;
        let stop = body
            .checked_add(len)
            .filter(|&s| s <= b.len())
            .ok_or_else(|| VizError::Format("meta element overruns the file".into()))?;
        meta.push(Element {
            tag,
            value: b[body..stop].to_vec(),
            fragments: Vec::new(),
        });
        pos = stop;
    }
    let ts = find(&meta, (0x0002, 0x0010))
        .map(|v| {
            String::from_utf8_lossy(v)
                .trim_matches(|c: char| c == '\0' || c == ' ')
                .to_string()
        })
        .unwrap_or_else(|| TS_EXPLICIT_LE.to_string());
    let explicit = match ts.as_str() {
        TS_IMPLICIT_LE => false,
        TS_EXPLICIT_LE | TS_RLE => true,
        other => {
            return Err(VizError::Unsupported(format!(
                "DICOM transfer syntax {other}"
            )));
        }
    };
    let reader = Reader {
        b,
        explicit,
        nest: Cell::new(0),
    };
    let mut els = Vec::new();
    reader.elements(pos, b.len(), &mut els)?;
    Ok((els, ts))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el_explicit_us(tag: (u16, u16), v: u16) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&tag.0.to_le_bytes());
        out.extend_from_slice(&tag.1.to_le_bytes());
        out.extend_from_slice(b"US");
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&v.to_le_bytes());
        out
    }

    fn el_implicit(tag: (u16, u16), value: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&tag.0.to_le_bytes());
        out.extend_from_slice(&tag.1.to_le_bytes());
        out.extend_from_slice(&(value.len() as u32).to_le_bytes());
        out.extend_from_slice(value);
        out
    }

    /// Builds an implicit-VR little-endian slice with a 2×2 16-bit image.
    fn slice(pixels: [u16; 4], slope: &str) -> Vec<u8> {
        slice_at(pixels, slope, None)
    }

    /// Like [`slice`], and when `position` is given also writes `ImagePositionPatient` (the
    /// text) and an axial `ImageOrientationPatient`.
    fn slice_at(pixels: [u16; 4], slope: &str, position: Option<&str>) -> Vec<u8> {
        let mut file = vec![0u8; 128];
        file.extend_from_slice(b"DICM");
        // Meta group: transfer syntax implicit LE, written explicitly (group 0002 is always explicit).
        let uid = b"1.2.840.10008.1.2\0";
        let mut meta = Vec::new();
        meta.extend_from_slice(&0x0002u16.to_le_bytes());
        meta.extend_from_slice(&0x0010u16.to_le_bytes());
        meta.extend_from_slice(b"UI");
        meta.extend_from_slice(&(uid.len() as u16).to_le_bytes());
        meta.extend_from_slice(uid);
        file.extend_from_slice(&meta);
        let mut body = Vec::new();
        body.extend(el_implicit((0x0028, 0x0010), &2u16.to_le_bytes()));
        body.extend(el_implicit((0x0028, 0x0011), &2u16.to_le_bytes()));
        body.extend(el_implicit((0x0028, 0x0100), &16u16.to_le_bytes()));
        body.extend(el_implicit((0x0028, 0x1053), slope.as_bytes()));
        body.extend(el_implicit((0x0028, 0x1052), b"-1024"));
        body.extend(el_implicit((0x0028, 0x0030), b"0.5\\0.25"));
        body.extend(el_implicit((0x0018, 0x0050), b"2.0"));
        if let Some(ipp) = position {
            body.extend(el_implicit((0x0020, 0x0032), ipp.as_bytes()));
            body.extend(el_implicit((0x0020, 0x0037), b"1\\0\\0\\0\\1\\0"));
        }
        let mut px = Vec::new();
        for p in pixels {
            px.extend_from_slice(&p.to_le_bytes());
        }
        body.extend(el_implicit((0x7FE0, 0x0010), &px));
        file.extend_from_slice(&body);
        file
    }

    /// Overwrites the 16-bit value of the implicit US element `tag` in a slice built by `slice_at`.
    fn set_us(file: &mut [u8], tag: (u16, u16), v: u16) {
        let mut pat = Vec::new();
        pat.extend_from_slice(&tag.0.to_le_bytes());
        pat.extend_from_slice(&tag.1.to_le_bytes());
        pat.extend_from_slice(&2u32.to_le_bytes());
        let at = file
            .windows(pat.len())
            .position(|w| w == pat.as_slice())
            .expect("element present");
        file[at + 8..at + 10].copy_from_slice(&v.to_le_bytes());
    }

    #[test]
    fn zero_rows_is_an_error_not_a_division_by_zero() {
        let mut a = slice([0, 1, 2, 3], "1");
        set_us(&mut a, (0x0028, 0x0010), 0);
        assert!(load_dicom_slices(&[a]).is_err());
    }

    #[test]
    fn slices_with_a_different_grid_are_rejected() {
        let a = slice([0, 1, 2, 3], "1");
        let mut b = slice([4, 5, 6, 7], "1");
        set_us(&mut b, (0x0028, 0x0011), 4);
        assert!(load_dicom_slices(&[a, b]).is_err());
    }

    #[test]
    fn nested_undefined_length_sequences_are_bounded() {
        // Each level is an undefined-length element holding one undefined-length item, with
        // no delimiters. Without a depth limit this recursed until the stack overflowed.
        let mut bytes = Vec::new();
        for _ in 0..(MAX_NESTING + 50) {
            bytes.extend_from_slice(&[0x08, 0x00, 0x10, 0x11, 0xFF, 0xFF, 0xFF, 0xFF]);
            bytes.extend_from_slice(&[0xFE, 0xFF, 0x00, 0xE0, 0xFF, 0xFF, 0xFF, 0xFF]);
        }
        let r = Reader {
            b: &bytes,
            explicit: false,
            nest: Cell::new(0),
        };
        let mut out = Vec::new();
        assert!(r.elements(0, bytes.len(), &mut out).is_err());
    }

    #[test]
    fn implicit_slices_stack_with_rescale_and_spacing() {
        let a = slice([0, 1000, 2000, 3000], "1");
        let b = slice([10, 20, 30, 40], "2");
        let (vol, info) = load_dicom_slices(&[a, b]).unwrap();
        assert_eq!(vol.dims, [2, 2, 2]);
        assert_eq!(vol.data[1], 1000.0 - 1024.0);
        assert_eq!(vol.data[4], 10.0 * 2.0 - 1024.0);
        assert!((vol.spacing.x - 0.00025).abs() < 1e-12);
        assert!((vol.spacing.z - 0.002).abs() < 1e-12);
        assert_eq!(info.transfer_syntax, TS_IMPLICIT_LE);
    }

    #[test]
    fn explicit_vr_header_and_unsupported_syntax() {
        let mut file = vec![0u8; 128];
        file.extend_from_slice(b"DICM");
        let uid = b"1.2.840.10008.1.2.4.50\0"; // JPEG baseline: compressed, not supported here
        file.extend_from_slice(&0x0002u16.to_le_bytes());
        file.extend_from_slice(&0x0010u16.to_le_bytes());
        file.extend_from_slice(b"UI");
        file.extend_from_slice(&(uid.len() as u16).to_le_bytes());
        file.extend_from_slice(uid);
        file.extend(el_explicit_us((0x0028, 0x0010), 1));
        assert!(matches!(
            load_dicom_slices(&[file]),
            Err(VizError::Unsupported(_))
        ));
    }

    /// Builds an explicit-VR little-endian RLE-compressed 2×2 slice with the given pixels.
    fn rle_slice(pixels: [u16; 4]) -> Vec<u8> {
        // 16-bit: MSB segment then LSB segment, each PackBits-literal (one run of 4 bytes).
        let msb: Vec<u8> = pixels.iter().map(|p| (p >> 8) as u8).collect();
        let lsb: Vec<u8> = pixels.iter().map(|p| *p as u8).collect();
        let pack = |s: &[u8]| {
            let mut v = vec![(s.len() - 1) as u8];
            v.extend_from_slice(s);
            v
        };
        let segs = [pack(&msb), pack(&lsb)];
        let mut frame = vec![0u8; 64];
        frame[0..4].copy_from_slice(&2u32.to_le_bytes());
        frame[4..8].copy_from_slice(&64u32.to_le_bytes());
        frame[8..12].copy_from_slice(&((64 + segs[0].len()) as u32).to_le_bytes());
        for s in &segs {
            frame.extend_from_slice(s);
        }
        if frame.len() % 2 == 1 {
            frame.push(0);
        }

        let mut file = vec![0u8; 128];
        file.extend_from_slice(b"DICM");
        let uid = b"1.2.840.10008.1.2.5\0";
        file.extend_from_slice(&0x0002u16.to_le_bytes());
        file.extend_from_slice(&0x0010u16.to_le_bytes());
        file.extend_from_slice(b"UI");
        file.extend_from_slice(&(uid.len() as u16).to_le_bytes());
        file.extend_from_slice(uid);
        file.extend(el_explicit_us((0x0028, 0x0010), 2));
        file.extend(el_explicit_us((0x0028, 0x0011), 2));
        file.extend(el_explicit_us((0x0028, 0x0100), 16));
        // Encapsulated pixel data: undefined length, empty basic offset table, one fragment.
        file.extend_from_slice(&0x7FE0u16.to_le_bytes());
        file.extend_from_slice(&0x0010u16.to_le_bytes());
        file.extend_from_slice(b"OB\0\0");
        file.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        file.extend_from_slice(&[0xFE, 0xFF, 0x00, 0xE0]);
        file.extend_from_slice(&0u32.to_le_bytes());
        file.extend_from_slice(&[0xFE, 0xFF, 0x00, 0xE0]);
        file.extend_from_slice(&(frame.len() as u32).to_le_bytes());
        file.extend_from_slice(&frame);
        file.extend_from_slice(&[0xFE, 0xFF, 0xDD, 0xE0]);
        file.extend_from_slice(&0u32.to_le_bytes());
        file
    }

    #[test]
    fn rle_compressed_slice_decodes_to_pixels() {
        let (vol, info) = load_dicom_slices(&[rle_slice([0, 1000, 2000, 3000])]).unwrap();
        assert_eq!(info.transfer_syntax, TS_RLE);
        assert_eq!(vol.dims, [2, 2, 1]);
        // No rescale tags, so the stored values pass through unchanged.
        assert_eq!(vol.data, vec![0.0, 1000.0, 2000.0, 3000.0]);
    }

    #[test]
    fn truncated_pixel_data_is_rejected() {
        let mut f = slice([1, 2, 3, 4], "1");
        f.truncate(f.len() - 4);
        assert!(load_dicom_slices(&[f]).is_err());
    }

    #[test]
    fn directory_loads_its_files_in_name_order() {
        let dir = std::env::temp_dir().join(format!("tpt-dicom-dir-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Written out of order: the second name sorts first, so its pixels come first.
        std::fs::write(dir.join("b.dcm"), slice([5, 6, 7, 8], "1")).unwrap();
        std::fs::write(dir.join("a.dcm"), slice([1, 2, 3, 4], "1")).unwrap();
        let loaded = load_dicom_dir(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let (vol, info) = loaded.unwrap();
        assert_eq!(vol.dims, [2, 2, 2]);
        assert_eq!(info.frames, 1);
        // The helper's rescale intercept is -1024, so the stored values are shifted by it.
        assert_eq!(&vol.data[..4], &[-1023.0, -1022.0, -1021.0, -1020.0]);
        assert_eq!(vol.data[4], -1019.0);
    }

    #[test]
    fn slices_stack_by_position_not_by_input_order() {
        // Given highest first; the position along z decides the stacking.
        let top = slice_at([5, 6, 7, 8], "1", Some("0\\0\\2.0"));
        let bottom = slice_at([1, 2, 3, 4], "1", Some("0\\0\\1.0"));
        let (vol, _) = load_dicom_slices(&[top, bottom]).unwrap();
        assert_eq!(&vol.data[..4], &[-1023.0, -1022.0, -1021.0, -1020.0]);
        assert_eq!(vol.data[4], -1019.0);
    }

    #[test]
    fn slice_position_uses_the_slice_normal() {
        // Rows along x, columns along y: the normal is z, so only z counts.
        let els = |ipp: &str| {
            let file = slice_at([0; 4], "1", Some(ipp));
            let (els, _) = parse_file(&file).unwrap();
            slice_position(&els)
        };
        assert_eq!(els("10\\20\\3.5"), Some(3.5));
        assert_eq!(els("-4\\9\\-1"), Some(-1.0));
        // A tag that is not a number gives no position.
        assert_eq!(els("0\\0\\x"), None);
    }

    #[test]
    fn mixed_position_and_no_position_keeps_the_given_order() {
        let a = slice_at([1, 2, 3, 4], "1", Some("0\\0\\2.0"));
        let b = slice([5, 6, 7, 8], "1");
        let (vol, _) = load_dicom_slices(&[a, b]).unwrap();
        assert_eq!(vol.data[0], -1023.0);
        assert_eq!(vol.data[4], -1019.0);
    }

    #[test]
    fn directory_stacks_by_position_when_names_disagree() {
        let dir = std::env::temp_dir().join(format!("tpt-dicom-pos-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // "a" sorts first but sits higher; "b" is the bottom slice.
        std::fs::write(
            dir.join("a.dcm"),
            slice_at([5, 6, 7, 8], "1", Some("0\\0\\2.0")),
        )
        .unwrap();
        std::fs::write(
            dir.join("b.dcm"),
            slice_at([1, 2, 3, 4], "1", Some("0\\0\\1.0")),
        )
        .unwrap();
        let loaded = load_dicom_dir(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let (vol, _) = loaded.unwrap();
        assert_eq!(&vol.data[..4], &[-1023.0, -1022.0, -1021.0, -1020.0]);
    }

    #[test]
    fn missing_directory_is_an_io_error() {
        let dir = std::env::temp_dir().join("tpt-dicom-dir-does-not-exist");
        assert!(matches!(load_dicom_dir(&dir), Err(VizError::Io(_))));
    }
}

#[cfg(test)]
mod real_ct_tests {
    use super::*;

    /// `CT_small.dcm` from pydicom's test files (MIT). One 128 x 128 signed 16-bit slice, explicit
    /// VR little endian, rescale slope 1 and intercept -1024. Its pixel values were read back with
    /// a separate stdlib-only reader, which is how the expected values below were taken.
    const CT_SMALL: &[u8] = include_bytes!("../tests/fixtures/CT_small.dcm");

    #[test]
    fn real_ct_slice_loads_with_its_dimensions_and_rescale() {
        let (vol, info) = load_dicom_slices(&[CT_SMALL.to_vec()]).unwrap();
        assert_eq!(info.transfer_syntax, "1.2.840.10008.1.2.1");
        assert_eq!((info.rows, info.columns, info.frames), (128, 128, 1));
        assert_eq!(info.bits_allocated, 16);
        assert!(info.signed);
        assert_eq!(info.rescale_slope, 1.0);
        assert_eq!(info.rescale_intercept, -1024.0);
        assert_eq!(vol.dims, [128, 128, 1]);
        assert_eq!(vol.data.len(), 128 * 128);
    }

    #[test]
    fn real_ct_pixels_match_the_independent_reader() {
        let (vol, _) = load_dicom_slices(&[CT_SMALL.to_vec()]).unwrap();
        // Raw stored values, from the first pixels and the centre pixel of the file's pixel data.
        // The loader keeps the rescaled value, so each expected value is raw - 1024.
        let raw_first8 = [175i32, 180, 166, 143, 139, 152, 167, 187];
        let raw_centre = 1928i32;
        for (i, raw) in raw_first8.iter().enumerate() {
            assert_eq!(vol.data[i], (*raw - 1024) as f32, "pixel {i}");
        }
        assert_eq!(vol.data[64 * 128 + 64], (raw_centre - 1024) as f32);
    }
}
