# Changelog

All notable changes to `tpt-nova-viz-pointcloud` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

### Added
- `PointCloud`, `PointCloudSource`, `PointCloudFormat` and `ColorMode` components.
- LAS 1.2 and 1.4 loader for uncompressed point formats 0–3, with `parse_las_header`.
- PTS and XYZ text loader (`AsciiLoader`).
- `PointGenerator` trait and a `GridGenerator` for generated sources.
- `select_strategy`: chooses bulk or streaming load from file size and RAM budget.
- `Octree` chunking with a configurable maximum points per chunk and depth.
- Screen-space error LOD selection (`Octree::select`) with `LodSettings`
  (default `max_screen_error_px = 2.0`).
- Frustum culling of octree nodes and `detail_weight` for cross-fading between levels.
- `ChunkStreamer` with a point budget and a per-tick load limit.
- Systems: `pointcloud_stream_system`, `pointcloud_lod_system`, `pointcloud_cleanup_system`.
- Colour mapping (`map_colors`) by uniform, height, intensity, classification or RGB.
- Distance-based point size attenuation (`attenuate_point_size`).

### Not yet included
- LAZ and E57 loaders. Both formats are named in `PointCloudFormat` but return
  `Unsupported`.
- GPU point-sprite rendering, occlusion culling and asynchronous disk streaming.
