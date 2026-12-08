# tpt-nova-viz-render

Headless GPU rendering for [tpt-nova-viz](../../README.md), built on wgpu 30.

## What it draws

- **Points** as single pixels, or as discs when `ScenePoint::size` is above 1. Sprites are round: fragments outside the inscribed circle are discarded (`ScenePoint`).
- **Lines** as one-pixel segments (`SceneLine`). No anti-aliasing and no dashes.
- **Triangles** with a `Shading` mode set on the scene. `Shading::Lambert` is flat, two-sided Lambert lighting. `Shading::Pbr` is Cook-Torrance GGX with a fixed directional light, the same model as the CPU `PbrModel` in `tpt-nova-viz-cad`. Each triangle carries its own metallic and roughness (`SceneTriangle`).
- **Text** from a `GlyphAtlas` of coverage or distance-field glyphs. Each `ScreenGlyph` is drawn screen-aligned over a world point. Glyphs are depth-tested but do not write depth, so text is hidden by solid geometry and never hides other text.
- **Volumes**: `GpuRenderer::render_volume` is a front-to-back DVR with the same sampling, window/level, clip plane and opacity correction as the CPU `render_dvr`. The volume is a 3D texture. `render_volume` uploads it and renders in one call; to view one volume from many cameras, upload it once as a `GpuVolume` and call `render_uploaded_volume`. The transfer function is passed as a lookup table. The volume crate's `render_dvr_gpu` builds that table.

`GpuRenderer::render` draws a `Scene` through a `ViewParams` into an `RgbaImage` and reads it back. Positions are rebased to the eye in `f64` before the cast to `f32`. The projection's GL depth range is remapped to wgpu's 0..1.

For repeated frames, `render_with_chunks` keeps point chunks in GPU buffers between frames, under a byte budget set with `set_point_budget`. `cache_stats` reports the cached chunk count, bytes held and the budget. `create_render_target`, `render_into` and `read_target` render into a reusable target, so a viewer can show the frame without reading it back.

## Testing

```sh
cargo test -p tpt-nova-viz-render
```

The tests need a GPU adapter. Without one each test prints `SKIPPED <test>` to stderr and returns early, so it passes without checking anything. On a machine with a GPU, set `TPT_GPU_REQUIRED=1` to turn a missing adapter into a failure. Run with `-- --nocapture` to see which adapter was used.

GPU-less CI runners leave the variable unset, so their GPU tests skip. The GPU tests therefore have to be run on a GPU machine to count as checked.

## Not yet implemented

- Textured point sprites (sprites are round, but flat-coloured).
- Anti-aliased or dashed lines (the CPU overlays draw dashes).
- Shadows, textures on triangles, and image-based lighting.
- Tiled capture of one frame larger than the render target (the viewer's export renders at a multiple of the viewport on a worker thread instead).

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
