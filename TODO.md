# tpt-nova-viz Progress

License: `MIT OR Apache-2.0` · Owner: TPT Solutions · Spec: [spec.txt](spec.txt) (Draft v0.1)

> Deviations from spec.txt: dual license (spec says MIT only); Apache-2.0 deps allowed; ffmpeg stays an external process only; tpt-nova range is `>=0.1.0,<0.2.0` (spec says `>=0.4.0,<0.6.0`); math uses `glam` (f64 `DVec3`/`DMat4`/`DQuat` for precision, f32 for GPU-facing data) instead of `tpt-math`; `tpt-nova-render` is not a dependency; chrono was replaced by `time` 0.3 (RUSTSEC unmaintained advisory); an extra `tpt-nova-viz-core` crate holds the shared types; isosurfaces use marching tetrahedra rather than marching cubes (no lookup tables); spatial LOD uses octree and k-d trees; STEP and IFC are read at mesh level, not as B-rep; LAZ and E57 use the `laz` and `e57` crates rather than hand-written codecs.

Legend: `[x]` implemented and covered by tests. `[ ]` not done. Items that need a GPU, a window, real datasets, or B-rep kernels stay `[ ]` with a note saying why. Where an item's name says "system" or "driver" but the code provides a CPU function or trait, the note says so.

## [x] Phase 0: Project Setup
- [x] Read spec and clarify requirements.
- [x] Add `LICENSE-MIT` and `LICENSE-APACHE` (Copyright (c) 2026 TPT Solutions).
- [x] Add `README.md` with license and dependency-policy notes.
- [x] `git init`, `.gitignore` (Rust), default branch, first commit. (Verified already in place: repo initialised, Rust `.gitignore`, commit b149b40 on `master`. Default branch is `master`; rename to `main` if preferred.)
- [x] **Resolve upstream dependency sources** (crates.io name or git URL + version) for `tpt-nova`, `tpt-math`, `tpt-media`. (Resolved: all on GitHub under `tpt-solutions`. Sibling projects use sibling path deps. `tpt-math` and `tpt-media` are no longer used as dependencies; see the deviations above.)
- [x] Confirm `tpt-nova` version range matches manifest. (Changed to `>=0.1.0,<0.2.0` to match upstream tpt-nova 0.1.x; spec.txt still says `>=0.4.0,<0.6.0`.)
- [x] Decide handling of `tpt-nova-drivers` and `tpt-eve`. (Decided: `tpt-nova-drivers` is a path dependency. `tpt-eve` is not a dependency: no repo was found and the spec only uses it for runtime self-debugging.)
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
- [x] `cargo-deny` runs in CI (licenses, bans, advisories, sources). (Passes locally. Not run on GitHub yet.)
- [x] Add `license = "MIT OR Apache-2.0"` to every crate manifest.
- [x] SPDX header (`// SPDX-License-Identifier: MIT OR Apache-2.0`) on source files.
- [x] Audit each third-party format crate for license compatibility. (No format crates are used: LAS, PTS/XYZ, OBJ/MTL, STL, glTF/GLB, NRRD, DICOM, STEP, IFC and PDF are parsed or written in-house. The third-party crates are `glam`, `serde`, `serde_json`, `time` and `image` (png, jpeg only), all MIT or Apache-2.0.)

## [ ] Phase 1: Point Cloud Foundation (`tpt-nova-viz-pointcloud`)
- [x] `PointCloud`, `PointCloudSource`, `PointCloudFormat`, `ColorMode` components, `Point`, `ChunkId`. (Named `ChunkId` rather than `PointChunk`.)
- [x] `PointGenerator` trait (for generated sources), with `GridGenerator`.
- [x] Basic LAS parser (LAS 1.2 and 1.4, point formats 0–3, uncompressed).
- [x] LAZ parser. Decoded with the `laz` crate (deviation: not hand-written). Verified against PDAL `simple.laz` and `liblas-generated.laz` (`tests/fixtures`), which decode to the same 1,065 points as the uncompressed reference. Compressed data is buffered in memory.
- [x] PTS and XYZ parsers (golden-file test on `tests/fixtures/sample.pts`).
- [x] E57 parser via `load_file`, built on the `e57` crate (deviation: not hand-written). Verified against PDAL `A4.e57` (4 points, compressed vectors) and libE57Format `ColouredCubeFloat.e57` (7,680 points). `bunnyInt32.e57` was downloaded for manual checks and is not in the repo (its licence needs notices kept).
- [x] Out-of-core streaming (`pointcloud_stream_system`). (`StreamState` keeps only the node hierarchy. Points are written to `ChunkStore` once, read back when a node becomes resident, and released on eviction, so the point budget bounds memory. Tested with a paged-residency test. Not done: building the octree still needs the whole input in memory. Streaming the input is part of the next item.)
- [x] Octree chunking / preprocessing for datasets larger than RAM. (`partition_file` streams LAS, LAZ, PTS and XYZ input into grid-bucket files in two passes. `Partition::states` builds one bucket's octree at a time into a chunk store. Tested: every point lands in its cell, bucket counts sum to the total, and each bucket's root covers its points. Limits: a bucket must fit in memory, over-full buckets are not split, and E57 is not streamed.)
- [x] LOD selection by screen-space error (`pointcloud_lod_system`, shared by the octree and k-d tree).
- [ ] Instanced point-sprite rendering (`pointcloud_render_system`). (Partial: `tpt-nova-viz-render` draws round sprites of a set pixel size on the GPU, tested on an RTX 3050. `pointcloud_scene` (feature `render`) builds the scene from the streamed, selected points and is tested end to end on the GPU. Sprites are instanced: one 32-byte instance per point, with the square generated in `vs_sprite`. Uploads are split under the device's buffer limit. There is no ECS render system that owns the renderer.)
- [x] Chunk unloading and GPU memory budget. (CPU residency is bounded by `pointcloud_cleanup_system`. On the GPU, `GpuRenderer::render_with_chunks` keeps each chunk's vertex buffers between frames under a byte budget (`set_point_budget`, default 256 MiB). Least recently used chunks not drawn this frame are evicted. `pointcloud_chunks` supplies the chunks, keyed by entity, node, quantised weight and style. Tested on the GPU: cached frames match immediate frames exactly, and the budget evicts. Limits: the CPU still selects and colours points each frame, so the cache saves uploads, not CPU work. The budget is soft when the view needs more: at 50 M points the orbit kept all 50 M resident, because LOD descends to 4096-point leaves at that distance, and `pointcloud_cleanup_system` evicts only nodes that are not selected.)
- [x] Frustum culling; occlusion culling. (Frustum culling done. Occlusion: `OcclusionMap` rasterises solid triangles into a 128 x 128 screen grid and culls octree nodes hidden behind them. It is conservative and tested on the CPU. On the GPU, a wall in front gives the same frame with and without culling. A grid cell counts as an occluder when the triangles together cover it, so a seam between two triangles of one surface no longer blocks a cull. The cover test is exact polygon clipping, and a gap of any real size prevents a cull. A randomised test checks every culled box against brute-force point sampling. Limits: dense meshes with small triangles still cull little, since each cell is tested against every triangle that touches it. Perspective views only.)
- [x] Seamless LOD transitions. (Octree selection splits each node's weight with its children across the transition band, so the weights along a path sum to 1. `pointcloud_scene` draws each node's points by a stable position hash against its weight, so the drawn set shrinks nested as weight falls. Tested on the CPU. Limits: the fade is a screen-door dither, not alpha blending; a point in both a parent sample and a child sample can be drawn twice; the k-d tree uses the same selector and is tested for the same cross-fade rule.)
- [x] Color mapping: uniform, by height, intensity, classification, RGB (`ColorMode`, `map_colors`).
- [x] Point size attenuation by distance (`attenuate_point_size`).
- [ ] Drivers: `pointcloud_loader_driver`, `pointcloud_lod_driver` (quadtree/octree/k-d tree), `pointcloud_render_driver`. (`PointCloudLodDriver` is a registered `tpt_nova_drivers::Driver` covering octree and k-d tree; quadtree is 2D-only and not relevant to 3D clouds. Loaders are the `PointLoader` trait, and the render driver does not exist.)
- [ ] Hot-swap between streaming and bulk loader drivers by dataset size. (Partial: `build_octree_from_file` (`OctreeBuilder`) builds an octree out of core. It streams the file in batches, spills them to disk, and splits the spill files octant by octant, so memory is set by the chunk capacity. Internal chunks hold only their `max_points_per_chunk` smallest-hash points, which is what makes the bottom-up build bounded. Tested to match `Octree::build` node for node and chunk for chunk. Not done: the registered, swappable loader driver. `select_strategy` still picks Bulk or Streaming by size, but nothing in the app calls the streaming path yet. A leaf at the depth limit still has to fit in memory.)

## [ ] Phase 2: CAD Visualization (`tpt-nova-viz-cad`)
- [x] `CadModel`, `CadSource`, `CadMesh`, `CadMaterial`, `CadMetadata`, `CadUnits`.
- [x] OBJ parser (with MTL).
- [x] glTF parser (glTF 2.0 JSON and GLB, base64 data URIs).
- [x] STL parser (binary and ASCII).
- [x] Async parsing (`cad_parse_system`, `request_cad_load`).
- [ ] PBR rendering (`cad_render_system`). (Partial: `Shading::Pbr` in `tpt-nova-viz-render` is Cook-Torrance GGX matching the CPU `PbrModel`, tested against a reference formula on the RTX 3050. `cad_scene` (feature `render`) builds a scene from a `CadModel`. Metallic and roughness come from each triangle's material, so PBR is per material. Not done: the ECS system that owns the renderer.)
- [x] Hierarchical assembly structure (parts, sub-assemblies; `CadNode`).
- [x] Part selection and isolation (`cad_select_system`, `CadSelection`).
- [x] Exploded view animation (`cad_explode_system`).
- [x] Cross-section cutting planes. (CPU clipping and section segments; no rendered cap.)
- [x] Metadata extraction (author, units, created date, properties) from glTF, OBJ/MTL, STEP and IFC headers.
- [x] IFC parser (BIM), mesh level. (`IfcTriangulatedFaceSet` geometry with `IfcLocalPlacement` chains applied. Extrusions, swept solids, B-rep and mapped items are not read; they are counted in the `skipped_representations` property rather than dropped silently. Length defaults to metres, as IFC does.)
- [x] STEP parser, mesh level (full B-rep tessellation deferred to v0.2). (`TRIANGULATED_FACE` and `TRIANGULATED_SURFACE_SET` with `COORDINATES_LIST`. B-rep files return `Unsupported`. Without an `SI_UNIT` the length defaults to millimetres. The triangle-list choice was checked against hand-written fixtures, not against vendor exports.)
- [x] Driver: `cad_parser_driver` (`CadParser` trait with `CadParserRegistry`: OBJ, STL, glTF, STEP, IFC).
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
- [ ] Rendering of lines, arcs, labels (`measurement_render_system`). (`render_measurement` draws lines, angle arcs and radius circles on the CPU. `render_measurement_label` draws the value as text above the measurement, using the bundled font from `tpt-nova-viz-annotate`, and can skip labels behind solid geometry. `LabelCache` keeps rasterised text, so repeated values are drawn from memory. There is no ECS system.)
- [x] Point placement (`measurement_input_system`) from a resolved world point. (Binding to mouse or touch is up to the host; no device code in this crate.)
- [x] Snap-to-surface (`snap_to_surface`).
- [x] Measurement history and JSON export.
- [x] Driver: `measurement_calc_driver` (Euclidean vs geodesic); implements `tpt_nova_drivers::Driver` and is hot-swap tested.
- [x] Driver: `measurement_render_driver` (arrows/lines/dashed). (Decided: not registered as a driver. The CPU overlay is a function with no ECS component to bind to. It stays a function.)

## [ ] Phase 4: Annotation System (`tpt-nova-viz-annotate`)
- [x] `Annotation`, `AnnotationKind`, `AnnotationStyle`, `AnnotationLayer`.
- [x] 3D text with billboarding. (Decided: Roboto under the SIL OFL, bundled with its licence in `crates/tpt-nova-viz-annotate/assets/`. `label` rasterises text with `skrifa` outlines and `zeno` coverage, and `draw_label_at` draws it screen-aligned, centred above the projected anchor. Tested, and a sample was checked visually. Labels are CPU-drawn per call with no glyph atlas, and they ignore depth.)
- [x] Arrow and callout rendering. (CPU line overlay via `render_annotation`: arrow heads and leaders. Elbow routing for callouts is not applied.)
- [x] Cloud and polyline markup. (CPU line overlay via `render_annotation`.)
- [ ] Depth-tested rendering (`annotation_render_system`). (Partial, GPU: `annotation_scene_lines` (feature `render`) turns annotation segments into scene lines. The renderer draws them in the same pass as the scene's triangles, so its depth buffer hides any part behind solid geometry. Tested on the GPU with the same wall and line as the CPU test. Limits: lines are one pixel wide, and the style's `line_width` is not applied on this path. Partial, CPU: `draw_label_at_depth` hides a label whose anchor is behind solid geometry, using the conservative `OcclusionMap` in `tpt-nova-viz-core`, and `render_annotation_occluded` does the same for line overlays. Text is now drawn on the GPU too: `text_glyphs` and `annotation_text_glyphs` (feature `render`) place glyphs from a `TextAtlas`, and the renderer tests them against the same depth buffer, so a wall hides text as well. Limits: text is screen-aligned whatever its `billboard` flag, the atlas is uploaded every frame it is used, and the atlas is fixed-size and does not evict. There is no ECS system that owns the renderer.)
- [x] Create/edit/delete input (`annotation_input_system`, `AnnotationCommand`). (Command API; device binding is up to the host.)
- [x] Layer visibility and locking (`annotation_layer_system`).
- [x] Annotation locking to prevent accidental edits (`set_annotation_locked` to unlock).
- [x] Export annotations to JSON.
- [x] Export annotations to XML.
- [ ] Driver: `annotation_render_driver` (atlas/SDF/vector). (Partial: `TextAtlas` in `tpt-nova-viz-annotate` packs rasterised glyphs into a shelf atlas, reused across frames, and the renderer draws them from it (`Scene::glyphs`, `Scene::glyph_atlas`). Tested on the GPU, including depth. Not done: an SDF or vector path, so glyphs are rasterised at one pixel size each and do not scale smoothly, and there is no driver. The atlas refuses new glyphs when full rather than evicting.)
- [x] Driver: `annotation_layout_driver` (`AnnotationLayoutDriver` trait, `WordWrapLayout`).

## [ ] Phase 5: Volumetric Rendering (`tpt-nova-viz-volume`)
- [x] `VolumeData`, `VolumeDataSource`, `VolumeFormat`, `TransferFunction`.
- [x] Raw (8/16-bit unsigned, float32) loader.
- [x] NRRD loader (raw and ASCII encodings).
- [x] DICOM loader (uncompressed and RLE Lossless, implicit or explicit VR, little endian; multi-slice stacks). JPEG and other compressed syntaxes return `Unsupported`.
- [ ] 3D texture upload (`volume_upload_system`). (`upload_volume` puts a volume in a 3D texture once, and `render_dvr_uploaded` renders it from any camera without uploading it again. `render_dvr_gpu` still uploads on every call, for one-off renders. `volume_upload_system` (in `tpt-nova-viz-volume`) is the ECS system: it loads and uploads each `VolumeData` entity once, keeps the handles in the `GpuVolumes` resource, and releases them when the component is removed. Limits: loading runs on the calling thread, so a large file blocks that frame, and a failed source is reported once and not retried. Replacing an entity's data in place is not detected, so remove and re-add the component.)
- [x] Raycasting DVR with transfer function (`volume_render_system`). (`render_dvr_gpu` runs the same DVR on the GPU and matches the CPU reference within about one level per channel. The ECS system is not done; it is a function.)
- [x] Transfer function UI/editing. (`add_control_point` and `remove_control_point` keep colour points sorted. The viewer's Volume controls edit colour points (position, colour, add, remove) and opacity points (position and opacity, add, remove), with a reset to the default. The editor uses sliders and a colour button, not a drawn curve, and a file dialog is not included.)
- [x] Window/level adjustment (`window_level`).
- [x] Multi-slice views (axial, coronal, sagittal) (`render_slice`, `Axis`).
- [x] Clipping planes (`ClipPlane` in the CPU raycaster).
- [x] Marching-cubes isosurface (`volume_isosurface_system`). (Implemented as marching tetrahedra, `extract_isosurface`: closed, outward-oriented output, tested on a sphere. Marching tetrahedra uses no lookup tables, at the cost of more triangles. Not a per-frame system.)
- [x] Drivers: `volume_loader_driver`, `volume_render_driver`, `volume_transfer_driver`. (Decided: not registered as drivers. The loader, renderer and transfer editor are function APIs with no ECS component, and a driver needs a component to bind to. They stay as functions. Revisit if volumes become ECS components.)

## [x] Phase 6: Precision Camera (`tpt-nova-viz-camera`)
- [x] `VizCamera`, `VizCameraMode`, `CameraConstraints`.
- [x] Orbit, pan, zoom.
- [x] Orthographic projection.
- [x] Fly and walk modes.
- [x] Sub-millimeter precision math (`f64` state, camera-relative rebase for huge scenes; tested at 1000 km in `f64`. No rendered on-hardware check.)
- [x] Input handling (`viz_camera_input_system`, consumes `CameraInput`).
- [x] Zoom-to-fit and frame-selection (`viz_camera_fit_system`).
- [x] Constraints: distance, pitch, roll (`allow_roll`).
- [x] Smooth damping (`damp`, exponential).
- [x] Driver: `viz_camera_control_driver` (`CameraControlDriver`: input, fit and update in order, as a registered `tpt_nova_drivers::Driver`).
- [x] Driver: `viz_camera_projection_driver` (`ProjectionDriver`: perspective, orthographic, fisheye).

## [ ] Phase 7: Export System (`tpt-nova-viz-export`)
- [x] `ExportJob`, `ExportFormat`, `ExportStatus`, `ExportSettings`.
- [ ] Framebuffer/render-pass capture (`export_capture_system`). (Partial: `export_gpu_frame` renders a `Scene` on the GPU through `tpt-nova-viz-render` and writes PNG or JPEG, tested on the RTX 3050. `export_capture_system` (in `tpt-nova-viz-export`) is the ECS system: a `CaptureRequest` resource names the output size and path, the system renders the caller's scene and view, writes the frame, and leaves a `CaptureResult` resource with the outcome. Tested on the GPU. Limits: the caller builds the scene, so the system does not capture what a window is showing, and there is no live-window capture.)
- [x] PNG and JPEG export (via `image`).
- [x] High-resolution tiled capture (`ExportSettings` tile size; tile-based rendering).
- [x] Background export that does not block the caller (`spawn_export`).
- [x] Progress reporting and cancellation (`export_progress_system`, `ExportControl`).
- [x] PDF vector export (minimal in-house writer; lines and text).
- [x] glTF, OBJ, STL scene export.
- [x] MP4 video via external `ffmpeg` process (no linked dependency).
- [x] Detect missing `ffmpeg` and report a clear error (`VizError::MissingTool`).
- [x] Driver: `export_encoder_driver` (`ImageEncoder` trait: PNG, JPEG). (Decided: not registered as a `Driver`. The encoder is a trait with no ECS component to bind to. It stays a trait.)
- [x] Driver: `export_scene_driver` (`SceneExporter` trait: OBJ, STL, glTF). (Decided: not registered as a `Driver`, for the same reason as the encoder. It stays a trait.)

## [ ] Phase 8: Facade, Integration, Quality
- [x] Root `tpt-nova-viz` facade re-exports all subcrates (feature flags per subsystem).
- [x] Register components, systems and drivers with tpt-nova. (`install_resources` and `install_systems` register resources and systems. `install_drivers` registers and activates the default driver per enabled subsystem: `measurement_calc`, `pointcloud_lod`, `viz_camera_control`. Installing twice returns an error.)
- [x] Driver hot-swap integration test (`tests/hot_swap.rs`, real `DriverRegistry`).
- [x] Unit tests for each crate.
- [x] Golden-file tests for parsers (PTS, OBJ/MTL, glTF, STL, STEP tessellated cube, LAS builder).
- [x] Benchmarks (point cloud throughput, measurement accuracy). (Timings are recorded in `docs/benchmarks.md`. Measurement accuracy is checked by `crates/tpt-nova-viz-measure/tests/accuracy.rs` against analytic values, which found and fixed an origin-cancellation bug in mesh volume and polygon area far from the origin.) (Point cloud throughput (`benches/throughput.rs`) and isosurface throughput (`benches/isosurface.rs`) are dependency-free `harness = false` targets. No measurement-accuracy benchmark yet. Timings are not recorded in the repo.)
- [x] CI matrix: Linux, Windows, macOS; `fmt`, `clippy`, `test`, `deny`, `docs`. (Written in `.github/workflows/ci.yml`. It has not run on GitHub yet, so the first remote run is still to be checked.)
- [x] API docs (`cargo doc` clean with `-D warnings`), per-crate READMEs, examples (`examples/pipeline.rs`).

## [ ] Phase 9: Success Criteria (spec section 9)
- [ ] 10-billion-point LiDAR dataset loads and navigates at 30+ FPS on a mid-range GPU. (Not met, and not tested at that size. Best effort on the reference RTX 3050 with a synthetic 10 km terrain, 1280x720, cached chunks: 8.8 FPS at 10 M points and 6.7 FPS at 50 M (`cargo bench -p tpt-nova-viz-pointcloud --features render --bench scale`, results in `docs/benchmarks.md`). Before the budgeted LOD, the resident set reached 50 M points against an 8 M budget. Now LOD refinement stops at the budget, so 50 M points hold 8.0 M resident. The cost is frame rate: 2.6 FPS immediate and 6.4 FPS cached, against 3.7 and 6.7 before. Still open: the frame rate, and a test at 10 B points, which is not feasible on this machine.)
- [ ] STEP file parsed and rendered with correct materials and hierarchy. (STEP is parsed at mesh level and can be drawn by the CPU renderer. Colours are read from `STYLED_ITEM` chains (`COLOUR_RGB` through fill-area or surface styles) on tessellated faces, and each colour becomes a material. Other material properties and the assembly hierarchy are not read; each tessellated face is one node. Tested with hand-written STEP text, not vendor files.)
- [x] CAD distance measurement accurate to 0.01 mm. (Tested at model-scale coordinates in `tests/accuracy_and_export.rs`; not yet checked against a real CAD file.)
- [x] 3D annotation placed, edited and exported to JSON. (Tested in `tests/accuracy_and_export.rs`.)
- [ ] DICOM CT scan rendered with interactive transfer function adjustment. (The loader and CPU renderer exist. `tpt-nova-viz-ui` renders a volume on the GPU with window and level sliders, and a folder path field loads a DICOM series (`load_dicom_dir`). Slices stack by position along the normal (`ImagePositionPatient` with `ImageOrientationPatient`) when every file has both, and by file name otherwise. Loaded values are normalised to 0..1 for the sliders, so Hounsfield calibration is not shown. The read and parse run on a worker thread, and the frame thread only uploads the finished volume. The viewer has a transfer-function editor (see the Phase 5 transfer item). Not done: a file dialog, and testing with real CT data.)
- [x] Camera orbits, pans and zooms with sub-millimeter precision. (Software check, not a rig: 1000 pans of 0.5 mm at 1000 km from the origin end within 1 µm in `f64`, and the rebase to `f32` keeps 0.5 mm offsets within 1 µm relative to the eye. No rendered or physical test.)
- [x] High-resolution PNG export completes without blocking the UI. (The viewer's Export control renders the current view at 1x to 4x the viewport size on a worker thread, with its own GPU device, and writes PNG or JPEG by file extension. The frame thread does no rendering or readback for an export. The worker keeps a normalised CPU copy of the volume so it can upload it on its own device, which doubles the volume's memory while it is shown. Tested on the GPU at a size larger than the viewport, checking the PNG header. Not tested on a large export or a slow disk, and the window itself was not checked on screen.)
- [x] Dependency tree passes `cargo-deny` against the dual-license policy.

## Non-Goals for v0.1
- Photorealistic rendering.
- Real-time multi-user collaboration.
- Full STEP/IGES B-rep tessellation (v0.2).
- Native mobile (v0.1 targets desktop Linux/Windows/macOS).
- Proprietary CAD kernels (Parasolid, ACIS).

## Open Questions
- [x] Upstream sources/versions for `tpt-nova`, `tpt-math`, `tpt-media`. (See Phase 0.)
- [x] Is a pure-Rust MP4 encoder worth investigating later to drop the ffmpeg runtime requirement? (Decided: keep ffmpeg as an optional runtime for MP4 export. No pure-Rust MP4 encoder is mature enough to replace it. Revisit only if MP4 export becomes a release requirement. PNG and JPEG need no ffmpeg.)
- [x] 10B-point target: what reference hardware counts as "mid-range GPU"? (Decided: the benchmark machine in `docs/benchmarks.md`, an NVIDIA GeForce RTX 3050 with an Intel Core i5-13500 and 16 GB RAM, is the reference. Results must name it.)
- [x] Spec's "Layer 5" naming vs. its 7 internal "Layers": rename internal ones to phases (done here).
- [x] UI toolkit: is appfront enough, or is a lighter egui stack enough? (Decided: egui 0.38 with egui-winit and egui-wgpu, not eframe, and not appfront. appfront has no slider, colour or file widgets, and its canvas is a software framebuffer with no wgpu surface. The viewport is drawn by `tpt-nova-viz-render` into a texture on the same wgpu 30 device and shown as an egui native texture. `tpt-nova-viz-ui` is the spike. Linux windowing is on: egui-winit has the X11 and Wayland backends, without winit's Wayland client-side decorations, which pulled in the advisory crate (RUSTSEC-2026-0192). `cargo-deny` passes with no ignore entry, and `tpt-nova-viz-ui` type-checks and clippy-checks for `x86_64-unknown-linux-gnu`. Not run on a Linux display. Wayland windows get no title bar from the app, so they depend on the compositor's server-side decorations. Windows was the only platform run.)
- [x] GPU tests skip silently without an adapter, so GitHub Actions passes them without checking. (`gpu_for_test` prints `SKIPPED` for each one. `TPT_GPU_REQUIRED=1` turns a missing adapter into a failure on a GPU machine. CI stays unchanged because its runners have no GPU, so the GPU tests are checked only on a GPU machine.)
