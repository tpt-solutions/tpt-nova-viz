# Changelog

All notable changes to `tpt-nova-viz-pointcloud` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

## [0.1.0](https://github.com/tpt-solutions/tpt-nova-viz/releases/tag/tpt-nova-viz-pointcloud-v0.1.0) - 2026-12-09

### Other

- Use compat projections in pointcloud crate
- Update READMEs and changelogs to the current GPU, streaming and viewer state
- Wire annotate, CAD, pointcloud, and measure to GPU render systems
- Build octrees out of core with capped internal chunks
- Write chunks in hash order so loads do not sort
- Hash each point once when sorting chunks, and decode only kept points
- Refine LOD only within the streaming point budget
- Thin distant nodes to their screen size and add a scale benchmark
- Test the k-d tree cross-fade and correct its TODO note
- Hide labels whose anchor is behind solid geometry
- Make missing GPU adapters visible in GPU tests
- Cull point-cloud nodes hidden by solid geometry
- Keep point chunks on the GPU between frames under a byte budget
- Cap points per frame in the scene builder
- Cross-fade LOD levels across the transition band
- Build GPU render scenes from streamed point clouds
- Partition point files into grid buckets for out-of-core builds
- Page point cloud nodes from the chunk store; round point sprites
- Add GPU render crate, LAZ and E57 loaders, and volume isosurfaces
- Add tpt-nova-viz workspace crates, schemas, and project config

### Added
- `PointCloud`, `PointCloudSource`, `PointCloudFormat` and `ColorMode` components.
- LAS 1.2 and 1.4 loader for uncompressed point formats 0–3, with `parse_las_header`.
- LAZ (LASzip-compressed LAS) through the `laz` crate, buffered in memory.
- E57 (ASTM E2807) through `load_file`, decoded with the `e57` crate. Only valid Cartesian
  points are kept.
- PTS and XYZ text loader (`AsciiLoader`).
- `PointGenerator` trait and a `GridGenerator` for generated sources.
- `select_strategy`: chooses bulk or streaming load from file size and RAM budget.
- `Octree` chunking with a configurable maximum points per chunk and depth. Internal nodes keep
  a capped representative chunk, chosen by position hash.
- Screen-space error LOD selection (`Octree::select`) with `LodSettings`
  (default `max_screen_error_px = 2.0`), limited to the streaming point budget.
- Frustum culling of octree nodes, and `detail_weight` for cross-fading between levels. The
  k-d tree uses the same cross-fade rule.
- `KdTree` as an alternative spatial structure with tight bounds per node.
- `ChunkStreamer` with a point budget and a per-tick load limit.
- `ChunkStore`, a disk-backed store with one file per node, read back with header and length
  validation. Chunks are written in hash order, so loads do not sort.
- Out-of-core octree builds: `OctreeBuilder` and `build_octree_from_file`.
- Out-of-core preprocessing: `partition_file`, `Partition`, `PartitionOptions`, `Bucket` and
  `Partition::states`, which builds one grid bucket at a time.
- `PointCloudLoaderDriver`, a registered `tpt_nova_drivers::Driver` that loads file-backed
  clouds in bulk or streaming mode (`LoaderMode`, `loader_mode_for_size`).
- Systems: `pointcloud_stream_system`, `pointcloud_lod_system`, `pointcloud_cleanup_system`.
- `PointCloudLodDriver`, a registered driver that runs the LOD pass.
- Colour mapping (`map_colors`) by uniform, height, intensity, classification or RGB.
- Distance-based point size attenuation (`attenuate_point_size`).
- Occlusion culling against solid geometry, using `OcclusionMap` from `tpt-nova-viz-core`
  (feature `render`: `pointcloud_scene_occluded`, `occluders_from_scene`).
- GPU scene building (feature `render`): `pointcloud_scene`, `pointcloud_scene_with_budget`,
  `pointcloud_chunks` and `pointcloud_render_system`. Chunks stay on the GPU between frames
  under a byte budget.
- Benchmarks: `benches/scale.rs` and `benches/throughput.rs`.

### Changed
- Streaming pages points in from the chunk store and releases them on eviction, so the
  resident point budget bounds memory.
- Internal octree nodes are built from their children's chunks, so out-of-core and in-memory
  builds produce the same tree.

### Not yet included
- LAS point formats 6–10, and LAZ or E57 colour and extra-byte fields beyond RGB and intensity.
- Streaming LAZ and E57. Both are read in memory.
- Splitting an over-full bucket in `partition_file`.
- Textured or anti-aliased point sprites.
