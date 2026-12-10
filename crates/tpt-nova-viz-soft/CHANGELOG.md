# Changelog

All notable changes to `tpt-nova-viz-soft` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

### Added
- `SoftRenderer` with `render` and `render_into`: a CPU renderer for `Scene`s, with no GPU or unsafe code.
- Points (discs above one pixel), one-pixel lines and depth-tested two-sided triangles.
- `Shading::Lambert` and `Shading::Pbr` (Cook-Torrance GGX, the same model as the CPU `PbrModel` in `tpt-nova-viz-cad`).
- Screen-space triangles and text glyphs from a `GlyphAtlas`, coverage or signed distance field.
- `SoftRenderer::render_volume`: front-to-back direct volume rendering with `RaycastParams` and `RayView`, matching the GPU raycaster. Output does not depend on the thread count.
- `new_image`, which rejects zero-sized images.
