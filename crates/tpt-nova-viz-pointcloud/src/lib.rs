// SPDX-License-Identifier: MIT OR Apache-2.0
//! Point cloud loading, octree level-of-detail and streaming for tpt-nova-viz.
//!
//! Supported on the CPU side today: LAS 1.2/1.4 (point formats 0–3, uncompressed; LAZ is
//! rejected with `Unsupported`, TODO M6),
//! PTS and XYZ text files, a generated grid source, octree and k-d tree chunking,
//! screen-error LOD selection with frustum culling, a disk-backed chunk store for
//! node-by-node reads, colour mapping, the `pointcloud_*` systems and E57 (via the `e57` crate,
//! path-based through [`load_file`]).
//! Streaming pages node points in from the chunk store and releases them on eviction, so the
//! resident point budget bounds memory. CPU point rendering lives in `tpt-nova-viz-soft`.
//! [`partition_file`] handles inputs larger than RAM: it streams the file into grid buckets on
//! disk, then builds one bucket's octree at a time with [`Partition::states`].

mod chunk_store;
mod color;
mod components;
mod driver;
mod e57_reader;
mod generator;
mod kdtree;
mod loader;
mod octree;
mod partition;
mod point;
#[cfg(feature = "render")]
mod render_scene;
mod stream;
mod streamed;

pub use chunk_store::ChunkStore;
pub use color::{attenuate_point_size, map_colors};
pub use components::{ColorMode, PointCloud, PointCloudSource};
pub use driver::PointCloudLodDriver;
mod loader_driver;
pub use generator::{GridGenerator, PointGenerator};
pub use kdtree::KdTree;
pub use loader::{
    load_file, load_points, loader_for, parse_las_header, select_strategy, AsciiLoader, LasHeader,
    LasLoader, LoadStrategy, PointLoader, LAZ_UNSUPPORTED,
};
pub use loader_driver::{loader_mode_for_size, LoaderMode, PointCloudLoaderDriver};
pub use octree::{LodSelection, LodSettings, Octree, OctreeIndex, OctreeNode};
pub use partition::{partition_file, Bucket, BucketStates, Partition, PartitionOptions};
pub use point::{ChunkId, Point, PointCloudFormat};
#[cfg(feature = "render")]
pub use render_scene::{
    occluders_from_scene, pointcloud_chunks, pointcloud_render_system, pointcloud_scene,
    pointcloud_scene_occluded, pointcloud_scene_with_budget, FRAME_POINT_BUDGET,
};
pub use stream::{
    pointcloud_cleanup_system, pointcloud_lod_system, pointcloud_stream_system, ChunkStreamer,
    StreamState,
};
pub use streamed::{build_octree_from_file, OctreeBuilder};
pub use tpt_nova_viz_core::{OcclusionMap, DEFAULT_GRID};
