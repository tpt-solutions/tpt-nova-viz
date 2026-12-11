// SPDX-License-Identifier: MIT OR Apache-2.0
//! DICOM RLE Lossless frame decoding (transfer syntax 1.2.840.10008.1.2.5, PS3.5 Annex G).
//!
//! Each frame starts with a 64-byte header: the segment count and up to fifteen segment
//! offsets, all little endian. Each segment is PackBits-compressed, one byte per pixel.
//! For 16-bit data there are two segments, most significant byte first.
use tpt_nova_viz_core::{VizError, VizResult};

const HEADER_LEN: usize = 64;

fn u32_le(b: &[u8], at: usize) -> VizResult<u32> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| VizError::Format("RLE header truncated".into()))
}

/// Decodes one RLE frame to little-endian samples of `bits` depth (8 or 16).
pub fn decode_frame(frame: &[u8], rows: usize, cols: usize, bits: u16) -> VizResult<Vec<u8>> {
    let bytes_per_sample = match bits {
        8 => 1,
        16 => 2,
        other => {
            return Err(VizError::Unsupported(format!(
                "{other}-bit RLE DICOM pixels"
            )))
        }
    };
    if frame.len() < HEADER_LEN {
        return Err(VizError::Format("RLE frame shorter than its header".into()));
    }
    // Header sizes come from the file: bound the allocation before making it.
    let pixels = rows
        .checked_mul(cols)
        .filter(|&p| {
            p.checked_mul(bytes_per_sample)
                .is_some_and(|b| b <= tpt_nova_viz_core::limits::MAX_FRAME_BYTES)
        })
        .ok_or_else(|| VizError::Format("RLE frame size exceeds the limit".into()))?;
    let segments = u32_le(frame, 0)? as usize;
    if segments != bytes_per_sample {
        return Err(VizError::Format(format!(
            "RLE frame has {segments} segments for {bits}-bit pixels"
        )));
    }
    let offsets = (0..segments)
        .map(|i| u32_le(frame, 4 + 4 * i).map(|v| v as usize))
        .collect::<VizResult<Vec<_>>>()?;
    let mut out = vec![0u8; pixels * bytes_per_sample];
    for (s, &start) in offsets.iter().enumerate() {
        let end = offsets.get(s + 1).copied().unwrap_or(frame.len());
        if start < HEADER_LEN || start > end || end > frame.len() {
            return Err(VizError::Format("RLE segment offsets are invalid".into()));
        }
        let seg = unpack_bits(&frame[start..end], pixels)?;
        // Segment 0 holds the most significant byte.
        let byte_index = bytes_per_sample - 1 - s;
        for (p, &v) in seg.iter().enumerate() {
            out[p * bytes_per_sample + byte_index] = v;
        }
    }
    Ok(out)
}

/// PackBits decoding: `n` in `0..=127` copies the next `n + 1` bytes, `-127..=-1` repeats the
/// next byte `1 - n` times, and `-128` is a no-op.
fn unpack_bits(src: &[u8], expected: usize) -> VizResult<Vec<u8>> {
    let mut out = Vec::with_capacity(expected);
    let mut i = 0;
    while i < src.len() && out.len() < expected {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let end = i + n as usize + 1;
            let run = src
                .get(i..end)
                .ok_or_else(|| VizError::Format("RLE literal run overruns segment".into()))?;
            out.extend_from_slice(run);
            i = end;
        } else if n != -128 {
            let v = *src
                .get(i)
                .ok_or_else(|| VizError::Format("RLE repeat run overruns segment".into()))?;
            i += 1;
            out.resize(out.len() + (1 - n as isize) as usize, v);
        }
    }
    if out.len() < expected {
        return Err(VizError::Format(format!(
            "RLE segment decodes to {} bytes, expected {expected}",
            out.len()
        )));
    }
    out.truncate(expected);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(segments: &[Vec<u8>]) -> Vec<u8> {
        let mut header = vec![0u8; HEADER_LEN];
        header[..4].copy_from_slice(&(segments.len() as u32).to_le_bytes());
        let mut offset = HEADER_LEN;
        for (i, s) in segments.iter().enumerate() {
            header[4 + 4 * i..8 + 4 * i].copy_from_slice(&(offset as u32).to_le_bytes());
            offset += s.len();
        }
        let mut out = header;
        for s in segments {
            out.extend_from_slice(s);
        }
        out
    }

    #[test]
    fn packbits_literal_and_repeat_runs() {
        // literal run of 2 bytes, repeat 9 three times, no-op, literal run of 1 byte
        let seg = [0x01, 1, 2, 0xFE, 9, 0x80, 0x00, 7];
        assert_eq!(unpack_bits(&seg, 6).unwrap(), vec![1, 2, 9, 9, 9, 7]);
    }

    #[test]
    fn eight_bit_frame_decodes() {
        let f = frame(&[vec![0xFF, 5, 0xFE, 8]]); // repeat 5 twice, then 8 three times
        assert_eq!(decode_frame(&f, 1, 5, 8).unwrap(), vec![5, 5, 8, 8, 8]);
    }

    #[test]
    fn sixteen_bit_segments_are_recombined_little_endian() {
        // Pixel values 0x0102 and 0x0304: MSB segment [1, 3], LSB segment [2, 4].
        let f = frame(&[vec![0x01, 1, 3], vec![0x01, 2, 4]]);
        assert_eq!(
            decode_frame(&f, 1, 2, 16).unwrap(),
            vec![0x02, 0x01, 0x04, 0x03]
        );
    }

    #[test]
    fn malformed_frames_are_rejected() {
        assert!(decode_frame(&[0u8; 10], 1, 1, 8).is_err());
        let f = frame(&[vec![0x05, 1]]); // literal run claims 6 bytes, only 1 present
        assert!(decode_frame(&f, 1, 6, 8).is_err());
        let f = frame(&[vec![0x00, 1]]); // only 1 pixel where 2 are expected
        assert!(decode_frame(&f, 1, 2, 8).is_err());
        let wrong = frame(&[vec![0x00, 1]]);
        assert!(decode_frame(&wrong, 1, 1, 16).is_err());
    }
}
