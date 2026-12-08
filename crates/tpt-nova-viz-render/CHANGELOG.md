# Changelog

All notable changes to `tpt-nova-viz-render` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

### Added
- `GpuRenderer` on wgpu 30: `new`, `from_device` (to share a device with a host such as the
  viewer), `render`, `render_into` and `read_target`, with a reusable `RenderTarget`.
- Scene types `Scene`, `ScenePoint`, `SceneLine` and `SceneTriangle`. Positions are rebased to
  the eye in `f64` before the cast to `f32`.
- `Shading::Lambert` (flat, two-sided) and `Shading::Pbr` (Cook-Torrance GGX matching
  `PbrModel` in `tpt-nova-viz-cad`), with per-triangle metallic and roughness.
- Round point sprites: fragments outside the inscribed circle are discarded.
- Glyph drawing: `GlyphAtlas` and `ScreenGlyph`. Glyphs are depth-tested without writing depth.
- Chunk caching: `render_with_chunks` keeps point chunks in GPU buffers between frames under a
  byte budget (`set_point_budget`), and `cache_stats` reports `CacheStats`.
- Instanced sprite drawing, with uploads split under the device's buffer limit.
- GPU volume raycasting: `GpuVolume`, `RaycastParams` and `RayView`, with `render_volume`,
  `upload_volume` and `render_uploaded_volume` (and `render_uploaded_volume_into`). The shader
  matches the CPU `render_dvr` in sampling, window/level, clip plane and opacity correction.
- `gpu_for_test`. Set `TPT_GPU_REQUIRED=1` to turn a missing adapter into a test failure.

### Not yet included
- Textured point sprites, anti-aliased or dashed lines, shadows and image-based lighting.
- Tiled capture of one frame larger than the render target.
