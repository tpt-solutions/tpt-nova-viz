# tpt-nova-viz

Visualization domain extension for [tpt-nova](#upstream-dependencies), by **TPT Solutions**.

Where `tpt-nova-games` prioritizes real-time interactivity and `tpt-nova-sim` prioritizes determinism, `tpt-nova-viz` prioritizes **precision, scale, and professional-grade data representation** for engineering, architecture, scientific research and industrial data analysis.

> Status: Draft v0.1 — CPU-side subsystems implemented and tested, including mesh-level STEP and IFC and planar, cylindrical and conical B-rep faces. GPU rendering is headless and wgpu-based (`tpt-nova-viz-render`): round point sprites, lines, PBR and Lambert triangles, GPU direct volume rendering, and depth-tested annotation text. A desktop viewer spike (`tpt-nova-viz-ui`) shows a volume and a point grid with window/level, transfer-function and export controls. Not yet implemented: general B-rep geometry (spheres, B-splines, solids), marching cubes, and ECS driver manifests. See [TODO.md](TODO.md) for the item-by-item status and [spec.txt](spec.txt) for the design spec.

## Crates

| Crate | Purpose |
|---|---|
| `tpt-nova-viz` | Root facade crate; feature flags per subsystem |
| `tpt-nova-viz-core` | Shared f64 bounds, frustum, colour, image, view and error types |
| `tpt-nova-viz-pointcloud` | Massive point cloud loading (LAS/LAZ/PTS/XYZ/E57), out-of-core octree builds, LOD streaming and GPU point rendering |
| `tpt-nova-viz-cad` | CAD parsing (OBJ, glTF/GLB, STL, mesh-level STEP and IFC, planar and curved B-rep faces), assembly tools, picking, exploded view, sections, CPU and GPU rendering |
| `tpt-nova-viz-measure` | Distance, angle, area, volume, radius and diameter measurement, with a CPU overlay |
| `tpt-nova-viz-annotate` | 3D text, arrows, callouts, clouds, layers, and GPU text from a glyph atlas |
| `tpt-nova-viz-volume` | Volume loaders (DICOM, NRRD, raw), transfer functions, isosurfaces, CPU and GPU DVR raycasting |
| `tpt-nova-viz-camera` | Precision camera controls and projections |
| `tpt-nova-viz-export` | PNG/JPEG, tiled background export, PDF, OBJ/STL/glTF, MP4 via ffmpeg |
| `tpt-nova-viz-render` | Headless wgpu renderer: round point sprites, lines, Lambert or PBR triangles, glyph atlas text and GPU volume raycasting, drawn to an offscreen image with readback |
| `tpt-nova-viz-ui` | Desktop viewer (`tpt-nova-viz-viewer`): a wgpu viewport inside an egui window. Not published |

Every crate in the workspace must be named `tpt-nova-viz-*` (except the root facade).

The math types come from `glam`, the same library `tpt-nova-ecs` uses. The workspace does not depend on `tpt-math` or `tpt-nova-render`.

## Upstream dependencies

`tpt-nova` (core runtime), `tpt-math` and `tpt-media`. Sources: <https://github.com/tpt-solutions/tpt-nova>, <https://github.com/tpt-solutions/tpt-math>, <https://github.com/tpt-solutions/tpt-media>.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

### Dependency policy (differs from spec.txt)

`spec.txt` v0.1 states "MIT only" with Apache-2.0-only dependencies banned. This project is instead dual-licensed `MIT OR Apache-2.0`, and the dependency policy is relaxed accordingly:

- **Allowed:** MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, BSL-1.0
- **Banned:** GPL, AGPL, LGPL, MPL, SSPL
- Video encoding: no linked ffmpeg bindings; MP4 export shells out to an external `ffmpeg` binary.

Enforced with `cargo-deny`.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
