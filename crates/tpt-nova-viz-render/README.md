# tpt-nova-viz-render

Headless GPU rendering for [tpt-nova-viz](../../README.md), built on wgpu 30.

## What it draws

- **Points** as single pixels, or as square sprites when `ScenePoint::size` is above 1 (`ScenePoint`).
- **Lines** as one-pixel segments (`SceneLine`). No anti-aliasing and no dashes.
- **Triangles** with flat shading and two-sided Lambert lighting (`SceneTriangle`).
- **Volumes**: `GpuRenderer::render_volume` is a front-to-back DVR with the same sampling, window/level, clip plane and opacity correction as the CPU `render_dvr`. The transfer function is passed as a lookup table. The volume crate's `render_dvr_gpu` builds that table.

`GpuRenderer::render` draws a `Scene` through a `ViewParams` into an `RgbaImage` and reads it back. Positions are rebased to the eye in `f64` before the cast to `f32`. The projection's GL depth range is remapped to wgpu's 0..1.

## Testing

```sh
cargo test -p tpt-nova-viz-render
```

The tests need a GPU adapter. Without one each test prints `SKIPPED <test>` to stderr and returns early, so it passes without checking anything. On a machine with a GPU, set `TPT_GPU_REQUIRED=1` to turn a missing adapter into a failure. Run with `-- --nocapture` to see which adapter was used.

GPU-less CI runners leave the variable unset, so their GPU tests skip. The GPU tests therefore have to be run on a GPU machine to count as checked.

## Not yet implemented

- Round or textured point sprites (sprites are squares).
- Anti-aliased or dashed lines (the CPU overlays draw dashes).
- PBR shading (triangles use flat Lambert only).
- Depth-tested annotation text.

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
