# tpt-nova-viz-pointcloud

Point cloud loading, octree level-of-detail and streaming for [tpt-nova-viz](../../README.md).

Built for survey, terrestrial and aerial laser scanning, and photogrammetry output: datasets that may not fit in RAM, where the viewer needs to pick the right level of detail for the current camera.

## Status

CPU side implemented and tested (12 unit tests and 8 integration tests passing). GPU rendering is not implemented, so the crate loads, indexes, selects and colours points but does not draw them.

## Features

**Loading**

- **LAS 1.2 and 1.4** (uncompressed, point record formats 0–3) through `LasLoader` and `parse_las_header`.
- **PTS and XYZ** text files through `AsciiLoader`.
- **Generated sources** through the `PointGenerator` trait, with a ready-made `GridGenerator`.
- **Strategy selection**: `select_strategy` chooses a bulk load or a streaming load from file size and RAM budget. Parsed points take roughly 4× the file size.
- **Format dispatch**: `loader_for` returns the loader for a `PointCloudFormat`. LAZ and E57 return `Unsupported`.

**Spatial index and LOD**

- **Octree chunking** (`Octree::build`) with a maximum points per chunk and a maximum depth.
- **Screen-space error LOD** (`Octree::select`, `LodSettings`). A node is drawn once its projected size is at most `max_screen_error_px` (default 2.0).
- **Frustum culling** of octree nodes, using the view frustum from `ViewParams`.
- **Detail weighting** (`detail_weight`). It returns 1.0 within the error budget and falls to 0.0 at twice the budget, so a renderer can cross-fade between levels and avoid popping.

**Streaming**

- `ChunkStreamer` keeps resident chunks within a point budget and loads a bounded number of chunks per tick.
- Systems: `pointcloud_stream_system` (loads selected nodes), `pointcloud_lod_system` (selects nodes for the frame), and `pointcloud_cleanup_system` (unloads nodes that are no longer needed).

**Appearance**

- **Colour mapping** (`map_colors`) by `ColorMode`: uniform, height, intensity, classification, or RGB.
- **Distance-based point size attenuation** (`attenuate_point_size`).

## Not yet implemented

- LAZ (compressed LAS) and E57 loaders.
- GPU point-sprite rendering, splatting and raycasting.
- Occlusion culling and seamless LOD transitions.
- Asynchronous disk streaming. `ChunkStreamer` schedules loads, but the loading path is synchronous.

Tracked in [TODO.md](../../TODO.md) under Phase 1.

## Installation

Not yet published to crates.io:

```toml
[dependencies]
tpt-nova-viz-pointcloud = { git = "https://github.com/tpt-solutions/tpt-nova-viz" }
```

## Usage

Check a LAS file's header and decide how to load it:

```rust
use tpt_nova_viz_pointcloud::{parse_las_header, select_strategy, LodSettings};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = std::fs::read("scan.las")?;

    // Validates the header. Version, point format and point count are available on LasHeader.
    let _header = parse_las_header(&bytes)?;

    // Bulk-load if the parsed cloud fits in a 2 GiB budget, otherwise stream.
    let strategy = select_strategy(bytes.len() as u64, 2 * 1024 * 1024 * 1024);
    println!("load strategy: {strategy:?}");

    // Default: a node is drawn once it projects to 2 px or less.
    let lod = LodSettings::default();
    println!("max screen error: {} px", lod.max_screen_error_px);
    Ok(())
}
```

## Key types

| Type | Role |
|---|---|
| `PointCloud` | ECS component: source, bounds, colour mode, point size |
| `PointCloudSource` | `File`, `Stream` or `Generated` origin |
| `PointCloudFormat` | `Las`, `Laz`, `Pts`, `Xyz`, `E57` |
| `ColorMode` | How points are coloured |
| `Point`, `ChunkId` | A single sample and its chunk identifier |
| `Octree`, `OctreeNode`, `LodSelection` | Spatial index and per-frame selection |
| `LasHeader`, `LoadStrategy` | Parsed header and load choice |
| `ChunkStreamer`, `StreamState` | Residency and load budget |

## Testing

```sh
cargo test -p tpt-nova-viz-pointcloud
```

Integration tests in `tests/pointcloud.rs` use `tests/fixtures/sample.pts`.

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
