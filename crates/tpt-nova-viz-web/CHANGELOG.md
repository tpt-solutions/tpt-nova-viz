# Changelog

All notable changes to `tpt-nova-viz-web` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

### Added
- `WebVolume`, a wasm-bindgen class holding a volume in WebAssembly memory.
- `WebVolume::new` from dimensions, voxel spacing and `f32` data; `WebVolume::phantom` for a synthetic test volume.
- `slice_count`, `slice_size`, `spacing` and `slice_rgba`, which draws one axial, coronal or sagittal slice as RGBA bytes with window and level.
- The browser page in `web/`, which shows the slice view on a canvas.
