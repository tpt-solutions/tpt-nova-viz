// SPDX-License-Identifier: MIT OR Apache-2.0
//! File loaders. Each loader streams points to a sink in batches; [`load_points`]
//! collects them. The bulk and streaming strategies are the two hot-swappable
//! loader drivers chosen by dataset size.
use crate::{Point, PointCloudFormat};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use tpt_nova_viz_core::{DVec3, VizError, VizResult};

/// Format-specific parser. Implementations must be stateless so they can be swapped.
pub trait PointLoader: Send + Sync {
    fn format(&self) -> PointCloudFormat;

    /// Reads the whole input, handing points to `sink` in batches of at most `batch` points.
    /// Returns the number of points read.
    fn load(
        &self,
        input: &mut dyn BufRead,
        batch: usize,
        sink: &mut dyn FnMut(&[Point]),
    ) -> VizResult<u64>;
}

/// Message for LASzip-compressed input. LAZ is not decoded (TODO M6); the file needs converting.
pub const LAZ_UNSUPPORTED: &str =
    "LAZ (LASzip-compressed LAS) is not supported; convert the file to LAS first";

/// Returns the loader for `format`, or `Unsupported` for formats not yet implemented.
pub fn loader_for(format: PointCloudFormat) -> VizResult<Box<dyn PointLoader>> {
    match format {
        PointCloudFormat::Las => Ok(Box::new(LasLoader)),
        PointCloudFormat::Laz => Err(VizError::Unsupported(LAZ_UNSUPPORTED.into())),
        PointCloudFormat::Pts => Ok(Box::new(AsciiLoader {
            format: PointCloudFormat::Pts,
        })),
        PointCloudFormat::Xyz => Ok(Box::new(AsciiLoader {
            format: PointCloudFormat::Xyz,
        })),
        PointCloudFormat::E57 => Err(VizError::Unsupported(
            "E57 needs random access to the file; use load_file".into(),
        )),
    }
}

/// Loads a point cloud from a file, choosing the reader from the extension.
///
/// LAS is read by [`LasLoader`]. LAZ is rejected with `Unsupported` (TODO M6). E57 is read
/// through the `e57` crate, which needs the whole file, so it is loaded in one pass.
pub fn load_file(path: &Path) -> VizResult<Vec<Point>> {
    let format = PointCloudFormat::from_path(path).ok_or_else(|| {
        VizError::InvalidArgument(format!("unknown point cloud extension: {}", path.display()))
    })?;
    if format == PointCloudFormat::E57 {
        return crate::e57_reader::load_e57(path);
    }
    let loader = loader_for(format)?;
    let mut input = BufReader::new(File::open(path)?);
    load_points(loader.as_ref(), &mut input, LoadStrategy::Bulk)
}

/// Loader strategy: read everything at once, or in bounded batches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadStrategy {
    Bulk,
    Streaming { batch_size: usize },
}

/// Chooses the bulk loader when the estimated in-memory size fits the RAM budget,
/// otherwise the streaming loader. Points occupy roughly 4× the file size once parsed.
pub fn select_strategy(file_bytes: u64, ram_budget_bytes: u64) -> LoadStrategy {
    if file_bytes.saturating_mul(4) <= ram_budget_bytes {
        LoadStrategy::Bulk
    } else {
        LoadStrategy::Streaming {
            batch_size: 1 << 20,
        }
    }
}

/// Reads all points from `input` using `loader` and `strategy`.
pub fn load_points(
    loader: &dyn PointLoader,
    input: &mut dyn BufRead,
    strategy: LoadStrategy,
) -> VizResult<Vec<Point>> {
    let mut out = Vec::new();
    let batch = match strategy {
        LoadStrategy::Bulk => usize::MAX,
        LoadStrategy::Streaming { batch_size } => batch_size.max(1),
    };
    loader.load(input, batch, &mut |chunk| out.extend_from_slice(chunk))?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// LAS
// ---------------------------------------------------------------------------

/// Fields read from a LAS public header block.
#[derive(Debug, Clone, PartialEq)]
pub struct LasHeader {
    pub version: (u8, u8),
    pub header_size: u16,
    pub offset_to_points: u32,
    pub point_format: u8,
    pub record_len: u16,
    pub point_count: u64,
    pub scale: DVec3,
    pub offset: DVec3,
    /// True when point records are LASzip-compressed (LAZ).
    pub compressed: bool,
}

const LAS_MIN_HEADER: usize = 227;
const LAS_1_4_HEADER: usize = 375;
/// Largest variable-length-record block accepted (64 MiB).
const MAX_VLR_BYTES: usize = 64 << 20;
/// Largest read buffer for point records (16 MiB).
const MAX_BATCH_BYTES: usize = 16 << 20;

fn le_u16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn le_u32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn le_u64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn le_f64(b: &[u8], at: usize) -> f64 {
    f64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// Parses the public header from the first bytes of a LAS file (at least `header_size` bytes).
pub fn parse_las_header(b: &[u8]) -> VizResult<LasHeader> {
    if b.len() < LAS_MIN_HEADER || &b[0..4] != b"LASF" {
        return Err(VizError::Format("missing LASF signature".into()));
    }
    let version = (b[24], b[25]);
    if version.0 != 1 || version.1 > 4 {
        return Err(VizError::Unsupported(format!(
            "LAS version {}.{}",
            version.0, version.1
        )));
    }
    let header_size = le_u16(b, 94);
    if (header_size as usize) < LAS_MIN_HEADER {
        return Err(VizError::Format(format!(
            "header size {header_size} too small"
        )));
    }
    // The fields below read up to `header_size` bytes, so the buffer must hold them all.
    if b.len() < header_size as usize {
        return Err(VizError::Format(format!(
            "buffer of {} bytes is shorter than the {header_size}-byte header",
            b.len()
        )));
    }
    let raw_format = b[104];
    if raw_format & 0x40 != 0 {
        return Err(VizError::Unsupported(
            "LAS point formats with the 0x40 flag (format 6 and up)".into(),
        ));
    }
    let compressed = raw_format & 0x80 != 0;
    let point_format = raw_format & 0x3F;
    let min_len = match point_format {
        0 => 20,
        1 => 28,
        2 => 26,
        3 => 34,
        other => {
            return Err(VizError::Unsupported(format!(
                "LAS point format {other} (only 0-3 are implemented)"
            )))
        }
    };
    let record_len = le_u16(b, 105);
    if (record_len as usize) < min_len {
        return Err(VizError::Format(format!(
            "record length {record_len} too short for format {point_format}"
        )));
    }
    let point_count = if version.1 >= 4 && header_size as usize >= LAS_1_4_HEADER {
        le_u64(b, 247)
    } else {
        le_u32(b, 107) as u64
    };
    let scale = DVec3::new(le_f64(b, 131), le_f64(b, 139), le_f64(b, 147));
    let offset = DVec3::new(le_f64(b, 155), le_f64(b, 163), le_f64(b, 171));
    // A NaN, infinite or zero scale would turn every point into NaN or a single location.
    if !(scale.is_finite() && offset.is_finite())
        || scale.x == 0.0
        || scale.y == 0.0
        || scale.z == 0.0
    {
        return Err(VizError::Format(
            "LAS scale and offset must be finite, and scale non-zero".into(),
        ));
    }
    Ok(LasHeader {
        version,
        header_size,
        offset_to_points: le_u32(b, 96),
        point_format,
        record_len,
        point_count,
        scale,
        offset,
        compressed,
    })
}

fn decode_las_record(h: &LasHeader, r: &[u8]) -> Point {
    let raw = |at: usize| le_u32(r, at) as i32 as f64;
    let position = DVec3::new(
        raw(0) * h.scale.x + h.offset.x,
        raw(4) * h.scale.y + h.offset.y,
        raw(8) * h.scale.z + h.offset.z,
    );
    let rgb_at = match h.point_format {
        2 => Some(20),
        3 => Some(28),
        _ => None,
    };
    let rgb = rgb_at
        .map(|at| {
            [
                (le_u16(r, at) >> 8) as u8,
                (le_u16(r, at + 2) >> 8) as u8,
                (le_u16(r, at + 4) >> 8) as u8,
            ]
        })
        .unwrap_or([255, 255, 255]);
    Point {
        position,
        intensity: le_u16(r, 12),
        classification: r[15] & 0x1F,
        rgb,
    }
}

/// Pulls records batch by batch from `fill` and hands decoded points to `sink`.
fn drain_records(
    h: &LasHeader,
    per_batch: usize,
    fill: &mut dyn FnMut(&mut [u8]) -> VizResult<()>,
    sink: &mut dyn FnMut(&[Point]),
) -> VizResult<u64> {
    let rec_len = h.record_len as usize;
    // Bound the buffer in bytes: a record can be 65535 bytes, so a fixed record count could
    // ask for tens of gigabytes.
    let per_batch = per_batch.min(MAX_BATCH_BYTES / rec_len.max(1)).max(1);
    let mut buf = vec![0u8; rec_len * per_batch];
    let mut points = Vec::with_capacity(per_batch);
    let mut remaining = h.point_count;
    let mut read_total = 0u64;
    while remaining > 0 {
        let n = remaining.min(per_batch as u64) as usize;
        fill(&mut buf[..n * rec_len])?;
        points.clear();
        points.extend(
            buf[..n * rec_len]
                .chunks_exact(rec_len)
                .map(|r| decode_las_record(h, r)),
        );
        sink(&points);
        remaining -= n as u64;
        read_total += n as u64;
    }
    Ok(read_total)
}

/// LAS 1.2/1.4 reader for uncompressed point formats 0–3. Points stream in batches.
///
/// LASzip-compressed files (LAZ) are rejected with `Unsupported`; see [`LAZ_UNSUPPORTED`].
#[derive(Debug, Clone, Copy, Default)]
pub struct LasLoader;

impl PointLoader for LasLoader {
    fn format(&self) -> PointCloudFormat {
        PointCloudFormat::Las
    }

    fn load(
        &self,
        input: &mut dyn BufRead,
        batch: usize,
        sink: &mut dyn FnMut(&[Point]),
    ) -> VizResult<u64> {
        let mut head = vec![0u8; LAS_MIN_HEADER];
        input.read_exact(&mut head)?;
        let header_size = le_u16(&head, 94) as usize;
        if header_size < LAS_MIN_HEADER {
            return Err(VizError::Format(format!(
                "header size {header_size} too small"
            )));
        }
        // Read the rest of the header, then the VLR block up to the point data.
        let mut full = head;
        full.resize(header_size, 0);
        input.read_exact(&mut full[LAS_MIN_HEADER..header_size])?;
        let h = parse_las_header(&full)?;
        if h.compressed {
            return Err(VizError::Unsupported(LAZ_UNSUPPORTED.into()));
        }
        let vlr_len = (h.offset_to_points as usize)
            .checked_sub(header_size)
            .ok_or_else(|| {
                VizError::Format("offset to point data precedes end of header".into())
            })?;
        if vlr_len > MAX_VLR_BYTES {
            return Err(VizError::Format(format!(
                "VLR block of {vlr_len} bytes exceeds the {MAX_VLR_BYTES}-byte limit"
            )));
        }
        let mut vlr_block = vec![0u8; vlr_len];
        input
            .read_exact(&mut vlr_block)
            .map_err(|e| VizError::Format(format!("truncated VLR block: {e}")))?;

        let per_batch = batch.clamp(1, 1 << 20);
        drain_records(
            &h,
            per_batch,
            &mut |out| {
                input
                    .read_exact(out)
                    .map_err(|e| VizError::Format(format!("truncated point data: {e}")))
            },
            sink,
        )
    }
}

// ---------------------------------------------------------------------------
// PTS / XYZ (ASCII)
// ---------------------------------------------------------------------------

/// Whitespace-separated text point files.
///
/// Column layouts: `x y z`, `x y z i`, `x y z r g b`, and `x y z i r g b` (PTS).
/// PTS files may start with a single line giving the point count; it is skipped.
/// Lines starting with `#` are comments.
#[derive(Debug, Clone, Copy)]
pub struct AsciiLoader {
    pub format: PointCloudFormat,
}

fn parse_ascii_line(line: &str) -> VizResult<Option<Point>> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.is_empty() || tokens[0].starts_with('#') {
        return Ok(None);
    }
    let num = |s: &str| -> VizResult<f64> {
        s.parse::<f64>()
            .map_err(|_| VizError::Format(format!("not a number: {s:?}")))
    };
    if tokens.len() < 3 {
        return Err(VizError::Format(format!(
            "expected at least 3 columns: {line:?}"
        )));
    }
    let position = DVec3::new(num(tokens[0])?, num(tokens[1])?, num(tokens[2])?);
    let mut p = Point::at(position);
    let (intensity_col, rgb_at) = match tokens.len() {
        3 => (None, None),
        4 => (Some(3), None),
        6 => (None, Some(3)),
        7 => (Some(3), Some(4)),
        n => {
            return Err(VizError::Format(format!(
                "unsupported column count {n}: {line:?}"
            )))
        }
    };
    if let Some(i) = intensity_col {
        p.intensity = num(tokens[i])?.clamp(0.0, u16::MAX as f64).round() as u16;
    }
    if let Some(i) = rgb_at {
        let mut rgb = [0u8; 3];
        for (k, c) in rgb.iter_mut().enumerate() {
            let v = num(tokens[i + k])?;
            // 16-bit colour sources are scaled down to 8 bits.
            *c = if v > 255.0 {
                (v / 257.0).round() as u8
            } else {
                v as u8
            };
        }
        p.rgb = rgb;
    }
    Ok(Some(p))
}

impl PointLoader for AsciiLoader {
    fn format(&self) -> PointCloudFormat {
        self.format
    }

    fn load(
        &self,
        input: &mut dyn BufRead,
        batch: usize,
        sink: &mut dyn FnMut(&[Point]),
    ) -> VizResult<u64> {
        let batch = batch.clamp(1, 1 << 20);
        let mut line = String::new();
        let mut points = Vec::with_capacity(batch.min(1 << 16));
        let mut total = 0u64;
        let mut first_content_line = true;
        let mut line_no = 0u64;
        loop {
            if read_bounded_line(input, &mut line)? == 0 {
                break;
            }
            line_no += 1;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if first_content_line {
                first_content_line = false;
                // PTS header: a lone integer point count.
                if self.format == PointCloudFormat::Pts
                    && trimmed.split_whitespace().count() == 1
                    && trimmed.parse::<u64>().is_ok()
                {
                    continue;
                }
            }
            // A malformed line stops the load and reports its line number. A NaN or infinite
            // position is dropped, since no octree or LOD can place it.
            let parsed = parse_ascii_line(trimmed)
                .map_err(|e| VizError::Format(format!("line {line_no}: {e}")))?;
            if let Some(p) = parsed.filter(|p| p.position.is_finite()) {
                points.push(p);
                total += 1;
                if points.len() == batch {
                    sink(&points);
                    points.clear();
                }
            }
        }
        if !points.is_empty() {
            sink(&points);
        }
        Ok(total)
    }
}

/// Longest text line accepted by the ASCII readers (64 KiB). A longer line is refused rather
/// than buffered without bound.
const MAX_LINE_BYTES: usize = 64 << 10;

/// Reads one line into `line`, refusing lines longer than `MAX_LINE_BYTES`. Returns the number
/// of bytes read; 0 at end of input.
fn read_bounded_line(input: &mut dyn BufRead, line: &mut String) -> VizResult<usize> {
    let mut buf = Vec::new();
    let mut limited = (&mut *input).take(MAX_LINE_BYTES as u64 + 1);
    let n = limited.read_until(b'\n', &mut buf)?;
    if n > MAX_LINE_BYTES {
        return Err(VizError::Format(format!(
            "line longer than {MAX_LINE_BYTES} bytes"
        )));
    }
    *line = String::from_utf8(buf)
        .map_err(|_| VizError::Format("point file is not UTF-8 text".into()))?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn pts_skips_count_and_reads_intensity_and_rgb() {
        let text = "3\n1 2 3 10 255 0 0\n# comment\n4 5 6 20 0 255 0\n7 8 9 30 0 0 255\n";
        let loader = AsciiLoader {
            format: PointCloudFormat::Pts,
        };
        let pts = load_points(
            &loader,
            &mut Cursor::new(text),
            LoadStrategy::Streaming { batch_size: 2 },
        )
        .unwrap();
        assert_eq!(pts.len(), 3);
        assert_eq!(pts[0].position, DVec3::new(1.0, 2.0, 3.0));
        assert_eq!(pts[0].intensity, 10);
        assert_eq!(pts[1].rgb, [0, 255, 0]);
    }

    #[test]
    fn xyz_rejects_bad_columns() {
        let loader = AsciiLoader {
            format: PointCloudFormat::Xyz,
        };
        assert!(load_points(&loader, &mut Cursor::new("1 2\n"), LoadStrategy::Bulk).is_err());
        assert!(load_points(&loader, &mut Cursor::new("1 2 x\n"), LoadStrategy::Bulk).is_err());
    }

    #[test]
    fn strategy_selection() {
        assert_eq!(select_strategy(1_000, 10_000), LoadStrategy::Bulk);
        assert!(matches!(
            select_strategy(10_000, 10_000),
            LoadStrategy::Streaming { .. }
        ));
    }

    #[test]
    fn unsupported_formats_are_reported() {
        assert!(matches!(
            loader_for(PointCloudFormat::E57),
            Err(VizError::Unsupported(_))
        ));
        assert!(matches!(
            loader_for(PointCloudFormat::Laz),
            Err(VizError::Unsupported(msg)) if msg == LAZ_UNSUPPORTED
        ));
    }
}
