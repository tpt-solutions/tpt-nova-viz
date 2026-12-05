# Changelog

All notable changes to `tpt-nova-viz-core` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

### Added
- `Aabb`: double-precision axis-aligned bounds with `from_points`, `include`, `union`,
  `center`, `size`, `diagonal`, `contains`, `intersects`, `corners` and `octant`.
- `Frustum`: six-plane view frustum built from a view-projection matrix, with point and
  AABB tests.
- `Color`: RGBA colour with `from_rgb8`, `lerp` and `to_rgba8`.
- `RgbaImage`: RGBA8 pixel buffer with `get`, `set` and `blit`.
- `ViewParams` and `FrameTime`: per-frame camera and timing data.
- `rebase` and `widen`: conversion between `f64` world space and `f32` camera-relative space.
- `VizError` and `VizResult`: shared error type with `std::error::Error` and `From<std::io::Error>`.
- Re-exports of the `glam` math types used across the workspace.
