// SPDX-License-Identifier: MIT OR Apache-2.0
use std::path::Path;
use tpt_nova_viz_core::DVec3;

/// Maps a position to a value in `[0, 1)` with a 64-bit mix of its bit patterns. Points are
/// ordered by this value, so taking a prefix of the order draws a stable, nested subset.
pub(crate) fn unit_hash(p: DVec3) -> f64 {
    let mut h = p.x.to_bits() ^ p.y.to_bits().rotate_left(21) ^ p.z.to_bits().rotate_left(42);
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    h ^= h >> 33;
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// Sorts points by [`unit_hash`] of their position, ascending. Each hash is computed once. The
/// hash is in `[0, 1)`, so its bit pattern orders the same way its value does.
pub(crate) fn sort_by_hash(points: &mut [Point]) {
    points.sort_by_cached_key(|p| unit_hash(p.position).to_bits());
}

/// One LiDAR/scan sample. Positions are kept in `f64`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub position: DVec3,
    pub intensity: u16,
    pub classification: u8,
    pub rgb: [u8; 3],
}

impl Point {
    pub const fn at(position: DVec3) -> Self {
        Self {
            position,
            intensity: 0,
            classification: 0,
            rgb: [255, 255, 255],
        }
    }
}

/// Identifier of a spatial chunk (octree node) within one point cloud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChunkId(pub u64);

/// On-disk point cloud formats named by the spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PointCloudFormat {
    Las,
    Laz,
    Pts,
    Xyz,
    E57,
}

impl PointCloudFormat {
    /// Infers the format from a file extension (case-insensitive).
    pub fn from_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "las" => Some(Self::Las),
            "laz" => Some(Self::Laz),
            "pts" => Some(Self::Pts),
            "xyz" => Some(Self::Xyz),
            "e57" => Some(Self::E57),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_sort_matches_the_comparator_order_and_is_ascending() {
        let mut pts: Vec<Point> = (0..5_000)
            .map(|i| {
                let f = i as f64;
                Point::at(DVec3::new(f.sin() * 1e3, (f * 0.37).cos() * 1e3, f * 0.001))
            })
            .collect();
        let mut reference = pts.clone();
        reference.sort_by(|a, b| unit_hash(a.position).total_cmp(&unit_hash(b.position)));
        sort_by_hash(&mut pts);
        assert_eq!(pts, reference);
        assert!(pts
            .windows(2)
            .all(|w| unit_hash(w[0].position) <= unit_hash(w[1].position)));
    }
}
