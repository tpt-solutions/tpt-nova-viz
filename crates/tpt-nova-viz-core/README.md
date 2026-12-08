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
