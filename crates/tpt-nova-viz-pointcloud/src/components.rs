// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::{ChunkId, PointGenerator};
use std::collections::HashSet;
use std::path::PathBuf;
use tpt_nova_ecs::Component;
use tpt_nova_viz_core::{Aabb, Color};

use crate::PointCloudFormat;

/// Where a point cloud's points come from.
pub enum PointCloudSource {
    File {
        path: PathBuf,
        format: PointCloudFormat,
    },
    Stream {
        uri: String,
    },
    Generated {
        generator: Box<dyn PointGenerator>,
    },
}

impl Component for PointCloudSource {}

/// How points are coloured.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColorMode {
    Uniform(Color),
    /// Linear ramp over the cloud's Z range from `min` (bottom) to `max` (top).
    ByHeight {
        min: Color,
        max: Color,
    },
    ByIntensity,
    ByClassification,
    ByRgb,
}

/// A point cloud entity.
pub struct PointCloud {
    pub source: PointCloudSource,
    pub total_points: u64,
    pub bounds: Aabb,
    pub color_mode: ColorMode,
    pub point_size: f32,
    /// Chunks currently resident in memory; maintained by [`crate::pointcloud_stream_system`].
    pub loaded_chunks: HashSet<ChunkId>,
}

impl Component for PointCloud {}
