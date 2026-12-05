// SPDX-License-Identifier: MIT OR Apache-2.0
use std::path::Path;
use tpt_nova_viz_core::DVec3;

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
