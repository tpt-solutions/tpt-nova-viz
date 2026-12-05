// SPDX-License-Identifier: MIT OR Apache-2.0
//! Point cloud loading, octree level-of-detail and streaming for tpt-nova-viz.
//!
//! Supported on the CPU side today: LAS 1.2/1.4 (point formats 0–3, uncompressed),
//! PTS and XYZ text files, a generated grid source, octree chunking, screen-space
//! error LOD selection with frustum culling, colour mapping, and the
//! `pointcloud_*` systems. LAZ, E57 and GPU point-sprite rendering are not implemented.

mod color;
mod components;
mod generator;
mod loader;
mod octree;
mod point;
mod stream;

pub use color::{attenuate_point_size, map_colors};
pub use components::{ColorMode, PointCloud, PointCloudSource};
pub use generator::{GridGenerator, PointGenerator};
pub use loader::{
    load_points, loader_for, parse_las_header, select_strategy, AsciiLoader, LasHeader, LasLoader,
    LoadStrategy, PointLoader,
};
pub use octree::{LodSelection, LodSettings, Octree, OctreeNode};
pub use point::{ChunkId, Point, PointCloudFormat};
pub use stream::{
    pointcloud_cleanup_system, pointcloud_lod_system, pointcloud_stream_system, ChunkStreamer,
    StreamState,
};
