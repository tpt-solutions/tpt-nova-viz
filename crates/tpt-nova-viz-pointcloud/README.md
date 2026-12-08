# tpt-nova-viz-pointcloud

Point cloud loading, spatial chunking, level-of-detail selection and streaming for [tpt-nova-viz](../../README.md).

## Formats

- **LAS** 1.2 and 1.4, point formats 0–3 (`LasLoader`, `parse_las_header`).
- **LAZ** (LASzip-compressed LAS) through the same reader, decoded with the `laz` crate. Compressed data is buffered in memory because LASzip needs to seek to its chunk table.
- **E57** (ASTM E2807) through `load_file`, which takes a path, decoded with the `e57` crate. Only valid Cartesian points are kept.
- **PTS** and **XYZ** text (`AsciiLoader`).

`load_file` picks the reader from the extension.

`select_strategy` picks a bulk or streaming load from the file size and RAM budget. `loader_for` maps a format to its loader.

## Spatial structures

- **Octree** (`Octree::build`): splits on the octant of each node's bounds.
- **k-d tree** (`KdTree::build`): balanced median splits along the widest axis, with tight bounds per node so cells never overlap.

Both produce the same node layout and use the same screen-space-error selection (`select_nodes`), with frustum culling and a cross-fade between levels (`detail_weight`).

## Streaming and storage

- `OctreeBuilder` and `build_octree_from_file` build the octree out of core. Points are spilled to one file in batches, then each node's points are split into one file per octant, and each child is built before the next. Memory is set by the chunk capacity, not the point count. The result matches `Octree::build` for the same points, except for a leaf at the depth limit, which must fit in memory.
- `partition_file` handles inputs larger than RAM: it streams the file twice into grid-bucket files on disk. `Partition::states` then builds one bucket's octree at a time into a chunk store.
- `PointCloudLoaderDriver` is a registered `tpt_nova_drivers::Driver` that loads file-backed clouds. `loader_mode_for_size` picks the bulk or streaming version from the file size and RAM budget. Swapping the version changes how clouds not yet loaded are read.

- `pointcloud_lod_system` recomputes each cloud's selection, and `pointcloud_stream_system` makes selected nodes resident up to a per-tick load budget. `pointcloud_cleanup_system` evicts least-recently-used nodes beyond the point budget.
- `ChunkStore` writes each node's points to one file and reads them back, with validation of headers and lengths. `StreamState` keeps only the node hierarchy in memory and reads node points back from the store when they become resident.
- `PointCloudLodDriver` runs the LOD pass as a registered `tpt_nova_drivers::Driver`.
- With the `render` feature, `pointcloud_chunks` gives each selected node's drawn points as cacheable chunks for `GpuRenderer::render_with_chunks`, which keeps their buffers on the GPU between frames under a byte budget.
- With the `render` feature, `pointcloud_scene` builds a `tpt_nova_viz_render::Scene` from each cloud's selected, resident points, coloured and sized by the cloud's style. `pointcloud_scene_with_budget` caps the points per frame. `pointcloud_render_system` writes the scene into the world. Draw it with `GpuRenderer`. The feature is off by default so the crate builds without wgpu.
- With the `render` feature, `pointcloud_scene_occluded` skips nodes hidden by solid geometry. Build the occluders for a frame with `occluders_from_scene`.

## Colour

`map_colors` supports uniform, height ramp, intensity, classification and RGB. `attenuate_point_size` scales point size with distance.

## Not yet implemented

- LAS point formats 6–10, and LAZ/E57 colour and extra-byte fields beyond RGB and intensity.
- Streaming LAZ (it is buffered, not streamed) and streaming E57 (it is read in memory).
- Splitting an over-full bucket in `partition_file`. A bucket must fit in memory when it is built.
- Occlusion is conservative: `OcclusionMap` (in `tpt-nova-viz-core`) stores a depth per grid cell, so a node is culled only when it is certainly behind solid geometry.
- Textured or anti-aliased point sprites. Sprites are round and flat-coloured.

Tracked in [TODO.md](../../TODO.md) under Phase 1.

## Benchmarks

```sh
cargo bench -p tpt-nova-viz-pointcloud
```

A dependency-free harness that times octree and k-d tree build and selection on one million points. Results depend on the machine.

## Testing

```sh
cargo test -p tpt-nova-viz-pointcloud
cargo test -p tpt-nova-viz-pointcloud --features render
```

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
