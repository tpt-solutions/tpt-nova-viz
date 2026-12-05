# tpt-nova-viz Progress

License: `MIT OR Apache-2.0` · Owner: TPT Solutions · Spec: [spec.txt](spec.txt) (Draft v0.1)

> Deviations from spec.txt: dual license (spec says MIT only); Apache-2.0 deps allowed; ffmpeg stays an external process only; tpt-nova range is `>=0.1.0,<0.2.0` (spec says `>=0.4.0,<0.6.0`); math uses `glam` (f64 `DVec3`/`DMat4`/`DQuat` for precision, f32 for GPU-facing data) instead of `tpt-math`; `tpt-nova-render` is not a dependency; chrono was replaced by `time` 0.3 (RUSTSEC unmaintained advisory); an extra `tpt-nova-viz-core` crate holds the shared types.

Legend: `[x]` implemented and covered by tests. `[ ]` not done. Items that need a GPU, a window, real datasets, or B-rep kernels stay `[ ]` with a note saying why.

## [x] Phase 0: Project Setup
- [x] Read spec and clarify requirements.
- [x] Add `LICENSE-MIT` and `LICENSE-APACHE` (Copyright (c) 2026 TPT Solutions).
- [x] Add `README.md` with license and dependency-policy notes.
- [x] `git init`, `.gitignore` (Rust), default branch, first commit. (Verified already in place: repo initialised, Rust `.gitignore`, commit b149b40 on `master`. Default branch is `master`; rename to `main` if preferred.)
- [x] **Resolve upstream dependency sources** (crates.io name or git URL + version) for `tpt-nova`, `tpt-math`, `tpt-media`. (Resolved: all on GitHub under `tpt-solutions`: `https://github.com/tpt-solutions/tpt-nova`, `.../tpt-math`, `.../tpt-media` (default branch `master`, none published to crates.io yet). Sibling projects use sibling path deps, e.g. `../tpt-nova/crates/tpt-nova-ecs`. Wired as path deps via `[workspace.dependencies]`. `tpt-math` and `tpt-media` are no longer used as dependencies; see the deviations above.)
- [x] Confirm `tpt-nova` version range matches manifest. (Changed to `>=0.1.0,<0.2.0` to match upstream tpt-nova 0.1.x; spec.txt still says `>=0.4.0,<0.6.0`.)
- [x] Decide handling of `tpt-nova-drivers` and `tpt-eve` (spec references them; not listed as deps). (Decided: `tpt-nova-drivers` is a path dependency. `tpt-eve` is not a dependency: no repo was found and the spec only uses it for runtime self-debugging.)
- [x] Create Cargo workspace (`resolver = "2"`, `license = "MIT OR Apache-2.0"`, shared `[workspace.package]`).
- [x] Create the crates, named per the rule: `tpt-nova-viz`, `-core` (added), `-pointcloud`, `-cad`, `-measure`, `-annotate`, `-volume`, `-camera`, `-export`.
- [x] Add CI check that rejects any crate not named `tpt-nova-viz[-*]`. (`naming` job in `.github/workflows/ci.yml`.)
- [x] Add `vectis-domain.toml` (domain `viz`, version `0.1.0`, nova `>=0.1.0,<0.2.0`).
- [x] Add `schemas/components.nova.json` and `schemas/events.nova.json`. (Placeholders: component names only, no fields; no events defined.)
- [x] Add `drivers/` directory. (`drivers/README.md` lists each driver and how it is implemented.)
- [x] Choose MSRV and Rust edition; add `rust-toolchain.toml`. (edition 2021, `stable` channel; no MSRV pinned yet.)
- [x] `CONTRIBUTING.md` (issues-only contribution policy). (`CODE_OF_CONDUCT.md` and `SECURITY.md` were removed on request.)

## [x] Phase 0b: Licensing and Dependency Policy
- [x] `deny.toml`: allow MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, BSL-1.0.
- [x] `deny.toml`: deny GPL-*, AGPL-*, LGPL-*, MPL-*, SSPL. (Anything outside the allow-list is rejected.)
- [x] `cargo-deny` runs in CI (licenses, bans, advisories, sources). (Passes locally with cargo-deny 0.21. Not run on GitHub yet.)
- [x] Add `license = "MIT OR Apache-2.0"` to every crate manifest.
- [x] SPDX header (`// SPDX-License-Identifier: MIT OR Apache-2.0`) on source files.
- [x] Audit each third-party format crate for license compatibility. (No format crates are used: LAS, PTS/XYZ, OBJ/MTL, STL, glTF/GLB, NRRD, DICOM and PDF are parsed or written in-house. The third-party crates in the tree are `glam`, `serde`, `serde_json`, `time` and `image` (png, jpeg only), all MIT or Apache-2.0. `cargo-deny` licence check passes.)

## [ ] Phase 1: Point Cloud Foundation (`tpt-nova-viz-pointcloud`)
- [x] `PointCloud`, `PointCloudSource`, `PointCloudFormat`, `ColorMode` components, `Point`, `ChunkId`. (Named `ChunkId` rather than `PointChunk`.)
- [x] `PointGenerator` trait (for generated sources), with `GridGenerator`.
- [x] Basic LAS parser (LAS 1.2 and 1.4, point formats 0–3, uncompressed).
- [ ] LAZ parser. (Returns `Unsupported`; needs a compressed-stream decoder.)
- [x] PTS and XYZ parsers (golden-file test on `tests/fixtures/sample.pts`).
- [ ] E57 parser. (Returns `Unsupported`.)
- [ ] Out-of-core streaming (`pointcloud_stream_system`). (Residency and LRU budget are implemented; chunks are not read from disk on demand, so this is not out-of-core yet.)
- [ ] Octree chunking / preprocessing for datasets larger than RAM. (`Octree::build` is in-memory only.)
- [x] LOD selection by screen-space error (`pointcloud_lod_system`).
- [ ] Instanced point-sprite rendering (`pointcloud_render_system`). (GPU; not implemented.)
- [ ] Chunk unloading and GPU memory budget. (Partial: CPU residency budget with `pointcloud_cleanup_system`; no GPU memory.)
- [ ] Frustum culling; occlusion culling. (Frustum culling done; occlusion not.)
- [ ] Seamless LOD transitions. (Not done; needs rendering.)
- [x] Color mapping: uniform, by height, intensity, classification, RGB (`ColorMode`, `map_colors`).
- [x] Point size attenuation by distance (`attenuate_point_size`).
- [ ] Drivers: `pointcloud_loader_driver`, `pointcloud_lod_driver` (quadtree/octree/k-d tree), `pointcloud_render_driver`. (Loaders are the `PointLoader` trait and LOD is octree-only; none is registered as a `tpt_nova_drivers::Driver`.)
- [ ] Hot-swap between streaming and bulk loader drivers by dataset size. (`select_strategy` chooses by size; not a registered, swappable driver.)

## [ ] Phase 2: CAD Visualization (`tpt-nova-viz-cad`)
- [x] `CadModel`, `CadSource`, `CadMesh`, `CadMaterial`, `CadMetadata`, `CadUnits`.
- [x] OBJ parser (with MTL).
- [x] glTF parser (glTF 2.0 JSON and GLB, base64 data URIs).
- [x] STL parser (binary and ASCII).
- [x] Async parsing (`cad_parse_system`, `request_cad_load`).
- [ ] PBR rendering (`cad_render_system`). (CPU material models only: `PhongModel`, `PbrModel`.)
- [x] Hierarchical assembly structure (parts, sub-assemblies; `CadNode`).
- [x] Part selection and isolation (`cad_select_system`, `CadSelection`).
- [x] Exploded view animation (`cad_explode_system`).
- [x] Cross-section cutting planes. (CPU clipping and section segments; no rendered cap.)
- [x] Metadata extraction (author, units, created date, properties) from glTF `asset`/`extras` and OBJ/MTL.
- [ ] IFC parser (BIM). (Not started.)
- [ ] STEP parser (mesh-level; full B-rep tessellation deferred to v0.2). (Not started; returns `Unsupported`.)
- [x] Driver: `cad_parser_driver` (`CadParser` trait with `CadParserRegistry`: OBJ, STL, glTF).
- [x] Driver: `cad_material_driver` (`material_model`: Phong, PBR; selectable by name).
- [ ] Driver: `cad_tessellation_driver`. (Not implemented; needs B-rep input.)

## [ ] Phase 3: Measurement Tools (`tpt-nova-viz-measure`)
- [x] `Measurement`, `MeasurementKind`, `MeasurementUnit`, `MeasurementTool`.
- [x] Distance calculation.
- [x] Angle calculation (3-point and 2-line).
- [x] Area (polygon) and volume (closed mesh, divergence theorem).
- [x] Radius and diameter (three-point circle).
- [x] `f64` math throughout; unit conversion tests.
- [x] Real-time update (`measurement_update_system`).
- [ ] Rendering of lines, arcs, labels (`measurement_render_system`). (Not done; needs rendering.)
- [x] Point placement (`measurement_input_system`) from a resolved world point. (Binding to mouse or touch is up to the host; no device code in this crate.)
- [x] Snap-to-surface (`snap_to_surface`).
- [x] Measurement history and JSON export.
- [x] Driver: `measurement_calc_driver` (Euclidean vs geodesic); implements `tpt_nova_drivers::Driver` and is hot-swap tested.
- [ ] Driver: `measurement_render_driver` (arrows/lines/dashed). (Not done; needs rendering.)

## [ ] Phase 4: Annotation System (`tpt-nova-viz-annotate`)
- [x] `Annotation`, `AnnotationKind`, `AnnotationStyle`, `AnnotationLayer`.
- [ ] 3D text with billboarding. (`billboard_orientation` is computed; no text rendering.)
- [ ] Arrow and callout rendering. (Line-segment geometry is done in `geometry.rs`; drawing is not.)
- [ ] Cloud and polyline markup. (Segment geometry is done; drawing is not.)
- [ ] Depth-tested rendering (`annotation_render_system`). (Not done; needs rendering.)
- [x] Create/edit/delete input (`annotation_input_system`, `AnnotationCommand`).
- [x] Layer visibility and locking (`annotation_layer_system`).
- [x] Annotation locking to prevent accidental edits (`set_annotation_locked` to unlock).
- [x] Export annotations to JSON.
- [x] Export annotations to XML.
- [ ] Driver: `annotation_render_driver` (atlas/SDF/vector). (Not done; needs rendering.)
- [x] Driver: `annotation_layout_driver` (`AnnotationLayoutDriver` trait, `WordWrapLayout`).

## [ ] Phase 5: Volumetric Rendering (`tpt-nova-viz-volume`)
- [x] `VolumeData`, `VolumeDataSource`, `VolumeFormat`, `TransferFunction`.
- [x] Raw (8/16-bit unsigned, float32) loader.
- [x] NRRD loader (raw and ASCII encodings).
- [x] DICOM loader (uncompressed, implicit or explicit VR, little endian; multi-slice stacks).
- [ ] 3D texture upload (`volume_upload_system`). (GPU; not implemented.)
- [ ] Raycasting DVR with transfer function (`volume_render_system`). (CPU reference renderer `render_dvr` with opacity correction and clip planes; no GPU path.)
- [ ] Transfer function UI/editing. (Not started; the `TransferFunction` data model and evaluation exist.)
- [x] Window/level adjustment (`window_level`).
- [x] Multi-slice views (axial, coronal, sagittal) (`render_slice`, `Axis`).
- [x] Clipping planes (`ClipPlane` in the CPU raycaster).
- [ ] Marching-cubes isosurface (`volume_isosurface_system`). (Not started.)
- [ ] Driver: `volume_loader_driver`, `volume_render_driver`, `volume_transfer_driver`. (Not registered as drivers; the loader is a function set and rendering is a function API.)

## [ ] Phase 6: Precision Camera (`tpt-nova-viz-camera`)
- [x] `VizCamera`, `VizCameraMode`, `CameraConstraints`.
- [x] Orbit, pan, zoom.
- [x] Orthographic projection.
- [x] Fly and walk modes.
- [x] Sub-millimeter precision math (`f64` state, camera-relative rebase for huge scenes; tested at 1000 km).
- [x] Input handling (`viz_camera_input_system`, consumes `CameraInput`).
- [x] Zoom-to-fit and frame-selection (`viz_camera_fit_system`).
- [x] Constraints: distance, pitch, roll (`allow_roll`).
- [x] Smooth damping (`damp`, exponential).
- [ ] Driver: `viz_camera_control_driver`. (Not registered; control is the `VizCamera` API.)
- [x] Driver: `viz_camera_projection_driver` (`ProjectionDriver`: perspective, orthographic, fisheye).

## [ ] Phase 7: Export System (`tpt-nova-viz-export`)
- [x] `ExportJob`, `ExportFormat`, `ExportStatus`, `ExportSettings`.
- [ ] Framebuffer/render-pass capture (`export_capture_system`). (GPU; not implemented. Images come from CPU renderers.)
- [x] PNG and JPEG export (via `image`).
- [x] High-resolution tiled capture (`ExportSettings` tile size; tile-based rendering).
- [x] Background export that does not block the caller (`spawn_export`).
- [x] Progress reporting and cancellation (`export_progress_system`, `ExportControl`).
- [x] PDF vector export (minimal in-house writer; lines and text).
- [x] glTF, OBJ, STL scene export.
- [x] MP4 video via external `ffmpeg` process (no linked dependency).
- [x] Detect missing `ffmpeg` and report a clear error (`VizError::MissingTool`).
- [ ] Driver: `export_encoder_driver` (`ImageEncoder` trait: PNG, JPEG). Not registered as a `Driver`.
- [ ] Driver: `export_scene_driver` (`SceneExporter` trait: OBJ, STL, glTF). Not registered as a `Driver`.

## [ ] Phase 8: Facade, Integration, Quality
- [x] Root `tpt-nova-viz` facade re-exports all subcrates (feature flags per subsystem).
- [ ] Register components, systems and drivers with tpt-nova. (`install_resources` and `install_systems` register components/systems. Drivers are registered through `DriverRegistry` in tests, not by the facade.)
- [x] Driver hot-swap integration test (`tests/hot_swap.rs`, real `DriverRegistry`).
- [x] Unit tests for each crate.
- [x] Golden-file tests for parsers (PTS, OBJ/MTL, glTF, STL, LAS builder).
- [ ] Benchmarks (point cloud throughput, measurement accuracy). (No benchmark harness yet.)
- [x] CI matrix: Linux, Windows, macOS; `fmt`, `clippy`, `test`, `deny`, `docs`. (Written in `.github/workflows/ci.yml`. It has not run on GitHub yet, so the first remote run is still to be checked.)
- [x] API docs (`cargo doc` clean with `-D warnings`), per-crate READMEs, examples (`examples/pipeline.rs`).

## [ ] Phase 9: Success Criteria (spec section 9)
- [ ] 10-billion-point LiDAR dataset loads and navigates at 30+ FPS on a mid-range GPU. (Needs GPU rendering, out-of-core streaming and the dataset.)
- [ ] STEP file parsed and rendered with correct materials and hierarchy. (STEP not implemented.)
- [x] CAD distance measurement accurate to 0.01 mm. (Tested at model-scale coordinates in `tests/accuracy_and_export.rs`; not yet checked against a real CAD file.)
- [x] 3D annotation placed, edited and exported to JSON. (Tested in `tests/accuracy_and_export.rs`.)
- [ ] DICOM CT scan rendered with interactive transfer function adjustment. (The loader and CPU renderer exist; no interactive UI and no real CT data tested.)
- [ ] Camera orbits, pans and zooms with sub-millimeter precision. (Math is tested in `f64`; there is no rendered test on hardware.)
- [ ] High-resolution PNG export completes without blocking the UI. (Export runs on a worker thread, tested with `spawn_export`; there is no UI in this crate set.)
- [x] Dependency tree passes `cargo-deny` against the dual-license policy.

## Non-Goals for v0.1
- Photorealistic rendering.
- Real-time multi-user collaboration.
- Full STEP/IGES B-rep tessellation (v0.2).
- Native mobile (v0.1 targets desktop Linux/Windows/macOS).
- Proprietary CAD kernels (Parasolid, ACIS).

## Open Questions
- [x] Upstream sources/versions for `tpt-nova`, `tpt-math`, `tpt-media`. (See Phase 0.)
- [ ] Is a pure-Rust MP4 encoder worth investigating later to drop the ffmpeg runtime requirement?
- [ ] 10B-point target: what reference hardware counts as "mid-range GPU"?
- [x] Spec's "Layer 5" naming vs. its 7 internal "Layers": rename internal ones to phases (done here).
