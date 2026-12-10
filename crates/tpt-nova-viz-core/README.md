# tpt-nova-viz-core

Shared types for [tpt-nova-viz](../../README.md):

- `Aabb` and `Frustum` in `f64`, so large scenes keep precision.
- `ViewParams` (eye, view-projection, field of view and viewport height) for the active camera.
- `rebase` converts world positions to camera-relative `f32` for rendering, and `widen` lifts an `f32` transform to `f64`.
- `Color`, `RgbaImage` (with blit), and `VizError` / `VizResult`.
- `FrameTime`, the per-frame delta resource.
- A software line rasteriser: `project_to_pixels`, `draw_line` (with dashes and clipping) and `draw_world_polyline`. The CPU overlays in the measure and annotate crates use these.
- `OcclusionMap`: a per-cell depth map of solid geometry for one view, built from triangles. A point, label or line is hidden only when it is certainly behind a surface, so the test is conservative. Used by the point cloud and annotation crates.

There are no GPU or windowing dependencies.

## Usage

Keep world positions in `f64` and convert to camera-relative `f32` only at the render boundary. Large coordinates such as UTM or site-survey values lose precision if they are cast to `f32` first:

```rust
use tpt_nova_viz_core::{rebase, Aabb, DVec3};

let points = [
    DVec3::new(1_000_000.0, 0.0, 0.0),
    DVec3::new(1_000_002.5, 4.0, 1.0),
];
let bounds = Aabb::from_points(points);
let eye = DVec3::new(1_000_001.0, 2.0, 0.0);

// Exact in f64; the f32 result is small because it is relative to the eye.
let local_min = rebase(bounds.min, eye);
```

Fallible functions in the library crates return `VizResult<T>`, whose error type is `VizError`.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Testing

```sh
cargo test -p tpt-nova-viz-core
```

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
