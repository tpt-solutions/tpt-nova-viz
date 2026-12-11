# tpt-nova-viz Progress

License: `MIT OR Apache-2.0` · Owner: TPT Solutions · Spec: [spec.txt](spec.txt) (Draft v0.1)

> Deviations from spec.txt: dual license (spec says MIT only); Apache-2.0 only as an alternative to MIT (Apache-only deps banned in `deny.toml`); ffmpeg stays an external process only; tpt-nova range is `>=0.1.0,<0.2.0` (spec says `>=0.4.0,<0.6.0`); math uses `glam` (f64 `DVec3`/`DMat4`/`DQuat` for precision, f32 for GPU-facing data) instead of `tpt-math`; `tpt-nova-render` is not a dependency; chrono was replaced by `time` 0.3 (RUSTSEC unmaintained advisory); an extra `tpt-nova-viz-core` crate holds the shared types; isosurfaces use marching tetrahedra rather than marching cubes (no lookup tables); spatial LOD uses octree and k-d trees; STEP and IFC are read at mesh level, not as B-rep; LAZ and E57 use the `laz` and `e57` crates rather than hand-written codecs.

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
- [x] `deny.toml`: allow MIT, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, BSL-1.0. Apache-2.0 is not allowed on its own, so Apache-only dependencies are rejected (dual `MIT OR Apache-2.0` crates pass via MIT).
- [x] `target-lexicon` (Apache-only) replaced by the MIT fork `tpt-solutions/target-lexicon-mit` via `[patch.crates-io]`. `tpt-nova-viz-python` builds.
- [x] Resolve the Apache-only dependencies the ban still rejects. (Done: `cargo deny check licenses` prints `licenses ok` after M7, checked 2026-12-11. The unused `BSL-1.0` and `Unicode-DFS-2016` allowances were removed from `deny.toml`. The list below is the earlier state.) Earlier list: codespan-reporting, dpi, gethostname, gl_generator, glutin_wgl_sys, khronos_api, laz, self_cell, spirv, unicode-general-category, winit. `cargo deny check licenses` fails until they are removed. Plan: option 1, a CPU software renderer and our own UI on `tpt-window` (windowing), dropping wgpu, egui and winit. `tpt-window`'s default facade tree is MIT/Apache-dual on Windows, Linux and macOS.
- [x] `deny.toml`: deny GPL-*, AGPL-*, LGPL-*, MPL-*, SSPL. (Anything outside the allow-list is rejected.)
- [x] `cargo-deny` runs in CI (licenses, bans, advisories, sources). (Passes locally. Not run on GitHub yet.)
- [x] Add `license = "MIT OR Apache-2.0"` to every crate manifest.
- [x] SPDX header (`// SPDX-License-Identifier: MIT OR Apache-2.0`) on source files.
- [x] Audit each third-party format crate for license compatibility. (No format crates are used: LAS, PTS/XYZ, OBJ/MTL, STL, glTF/GLB, NRRD, DICOM, STEP, IFC and PDF are parsed or written in-house. The third-party crates are `glam`, `serde`, `serde_json`, `time` and `image` (png, jpeg only), all MIT or Apache-2.0.)

## [x] Phase 1: Point Cloud Foundation (`tpt-nova-viz-pointcloud`)
- [x] `PointCloud`, `PointCloudSource`, `PointCloudFormat`, `ColorMode` components, `Point`, `ChunkId`. (Named `ChunkId` rather than `PointChunk`.)
- [x] `PointGenerator` trait (for generated sources), with `GridGenerator`.
- [x] Basic LAS parser (LAS 1.2 and 1.4, point formats 0–3, uncompressed).
- [x] LAZ parser. **Superseded by M6: LAZ was removed and `.laz` is now rejected with `Unsupported` (see `docs/point-cloud-input.md`).** It was first decoded with the `laz` crate (deviation: not hand-written). Verified against PDAL `simple.laz` and `liblas-generated.laz` (`tests/fixtures`), which decode to the same 1,065 points as the uncompressed reference. Compressed data is buffered in memory.
- [x] PTS and XYZ parsers (golden-file test on `tests/fixtures/sample.pts`).
- [x] E57 parser via `load_file`, built on the `e57` crate (deviation: not hand-written). Verified against PDAL `A4.e57` (4 points, compressed vectors) and libE57Format `ColouredCubeFloat.e57` (7,680 points). `bunnyInt32.e57` was downloaded for manual checks and is not in the repo (its licence needs notices kept).
- [x] Out-of-core streaming (`pointcloud_stream_system`). (`StreamState` keeps only the node hierarchy. Points are written to `ChunkStore` once, read back when a node becomes resident, and released on eviction, so the point budget bounds memory. Tested with a paged-residency test. Not done: building the octree still needs the whole input in memory. Streaming the input is part of the next item.)
- [x] Octree chunking / preprocessing for datasets larger than RAM. (`partition_file` streams LAS, LAZ, PTS and XYZ input into grid-bucket files in two passes. `Partition::states` builds one bucket's octree at a time into a chunk store. Tested: every point lands in its cell, bucket counts sum to the total, and each bucket's root covers its points. Limits: a bucket must fit in memory, over-full buckets are not split, and E57 is not streamed.)
- [x] LOD selection by screen-space error (`pointcloud_lod_system`, shared by the octree and k-d tree).
- [x] Instanced point-sprite rendering (`pointcloud_render_system`). (`tpt-nova-viz-render` draws round sprites of a set pixel size on the GPU, tested on an RTX 3050. `pointcloud_scene` (feature `render`) builds the scene from the streamed, selected points. `pointcloud_render_system` is the ECS system: it draws the streamed clouds through the renderer's chunk cache and returns the frame. Sprites are instanced: one 32-byte instance per point, with the square generated in `vs_sprite`. Uploads are split under the device's buffer limit. Tested on the GPU: the system's frame matches the immediate frame.)
- [x] Chunk unloading and GPU memory budget. (CPU residency is bounded by `pointcloud_cleanup_system`. On the GPU, `GpuRenderer::render_with_chunks` keeps each chunk's vertex buffers between frames under a byte budget (`set_point_budget`, default 256 MiB). Least recently used chunks not drawn this frame are evicted. `pointcloud_chunks` supplies the chunks, keyed by entity, node, quantised weight and style. Tested on the GPU: cached frames match immediate frames exactly, and the budget evicts. Limits: the CPU still selects and colours points each frame, so the cache saves uploads, not CPU work. The budget is soft when the view needs more: at 50 M points the orbit kept all 50 M resident, because LOD descends to 4096-point leaves at that distance, and `pointcloud_cleanup_system` evicts only nodes that are not selected.)
- [x] Frustum culling; occlusion culling. (Frustum culling done. Occlusion: `OcclusionMap` rasterises solid triangles into a 128 x 128 screen grid and culls octree nodes hidden behind them. It is conservative and tested on the CPU. On the GPU, a wall in front gives the same frame with and without culling. A grid cell counts as an occluder when the triangles together cover it, so a seam between two triangles of one surface no longer blocks a cull. The cover test is exact polygon clipping, and a gap of any real size prevents a cull. A randomised test checks every culled box against brute-force point sampling. Limits: dense meshes with small triangles still cull little, since each cell is tested against every triangle that touches it. Perspective views only.)
- [x] Seamless LOD transitions. (Octree selection splits each node's weight with its children across the transition band, so the weights along a path sum to 1. `pointcloud_scene` draws each node's points by a stable position hash against its weight, so the drawn set shrinks nested as weight falls. Tested on the CPU. Limits: the fade is a screen-door dither, not alpha blending; a point in both a parent sample and a child sample can be drawn twice; the k-d tree uses the same selector and is tested for the same cross-fade rule.)
- [x] Color mapping: uniform, by height, intensity, classification, RGB (`ColorMode`, `map_colors`).
- [x] Point size attenuation by distance (`attenuate_point_size`).
- [x] Drivers: `pointcloud_loader_driver`, `pointcloud_lod_driver` (quadtree/octree/k-d tree), `pointcloud_render_driver`. (`PointCloudLodDriver` is a registered `tpt_nova_drivers::Driver` covering octree and k-d tree; quadtree is 2D-only and not relevant to 3D clouds. `PointCloudLoaderDriver` is registered as the `pointcloud_loader` driver, see the next item. Decided: `pointcloud_render_driver` is not a driver. `pointcloud_render_system` is a function over the world and renderer and binds to no component of its own, as with the other render paths.)
- [x] Hot-swap between streaming and bulk loader drivers by dataset size. (`PointCloudLoaderDriver` has two versions, `Bulk` and `Streaming`, both bound to `PointCloudSource`. `loader_mode_for_size` picks the mode from `select_strategy`. Swapping the active version on the registry changes how sources not yet loaded are read. Tested on the registry: a cloud loaded before the swap stays, and one loaded after it is streamed, and the streaming build matches the bulk build node for node. Limits: the caller picks the version, the driver does not choose its own mode; a leaf at the depth limit still has to fit in memory; E57 is not streamed, so the streaming version fails on E57 input.)

## [x] Phase 2: CAD Visualization (`tpt-nova-viz-cad`)
- [x] `CadModel`, `CadSource`, `CadMesh`, `CadMaterial`, `CadMetadata`, `CadUnits`.
- [x] OBJ parser (with MTL).
- [x] glTF parser (glTF 2.0 JSON and GLB, base64 data URIs).
- [x] STL parser (binary and ASCII).
- [x] Async parsing (`cad_parse_system`, `request_cad_load`).
- [x] PBR rendering (`cad_render_system`). (`Shading::Pbr` in `tpt-nova-viz-render` is Cook-Torrance GGX matching the CPU `PbrModel`, tested against a reference formula on the RTX 3050. `cad_scene` builds a scene from a `CadModel`. `cad_render_system` draws every `CadModel` entity in the world through the renderer, over a background colour. Metallic and roughness come from each triangle's material, so PBR is per material. Tested on the GPU: a red triangle draws over a black background. Limit: every model is drawn; `CadSelection` isolation is not applied.)
- [x] Hierarchical assembly structure (parts, sub-assemblies; `CadNode`).
- [x] Part selection and isolation (`cad_select_system`, `CadSelection`).
- [x] Exploded view animation (`cad_explode_system`).
- [x] Cross-section cutting planes. (CPU clipping and section segments; no rendered cap.)
- [x] Metadata extraction (author, units, created date, properties) from glTF, OBJ/MTL, STEP and IFC headers.
- [x] IFC parser (BIM), mesh level. (`IfcTriangulatedFaceSet` geometry with `IfcLocalPlacement` chains applied. Extrusions, swept solids, B-rep and mapped items are not read; they are counted in the `skipped_representations` property rather than dropped silently. Length defaults to metres, as IFC does.)
- [x] STEP parser, mesh level. (`TRIANGULATED_FACE` and `TRIANGULATED_SURFACE_SET` with `COORDINATES_LIST`. Planar B-rep faces (`ADVANCED_FACE` on a `PLANE`, straight `LINE` edges, with any number of holes) are tessellated by the default `EarClipTessellator` (see the next item). Curved or holed B-rep faces and `MANIFOLD_SOLID_BREP` are skipped and counted in the `skipped_faces` property. A file with only skipped faces returns `Unsupported`. Without an `SI_UNIT` the length defaults to millimetres. The triangle-list choice and the B-rep reading were checked against hand-written fixtures, not against vendor exports.)
- [x] Driver: `cad_parser_driver` (`CadParser` trait with `CadParserRegistry`: OBJ, STL, glTF, STEP, IFC).
- [x] Driver: `cad_material_driver` (`material_model`: Phong, PBR; selectable by name).
- [x] Driver: `cad_tessellation_driver`. (Trimmed B-spline faces are now done, see the STEP item in Phase 9. Partial before that: `CadTessellationDriver` is the trait and `EarClipTessellator` the default, in `brep.rs`. Planar faces with straight edges are triangulated, and cylindrical faces are too: a band between two full circles is zippered into a strip, and other loops are triangulated in the cylinder's (angle, height) domain, with circle edges sampled every 5 degrees. Each face becomes a mesh, oriented by the surface's outward normal and `same_sense`. Tested: a cylinder band's area is within 1% of 2 pi r h, and its normals point outward, or inward when reversed. Cones are covered where the face is a band between two circles (a frustum). Planar faces with holes are tessellated: each hole is bridged into the outline, and the ear clipper ignores the duplicated bridge points. Tested: a 10 mm square with a 4 mm hole has area 84, in either hole winding, and a holed STEP face has area 840000 mm^2. A cone that ends at its apex is a fan from the apex over its base circle (tested: the lateral area of a 500 mm cone is within 1%, and its triangles face outward). A sphere is covered where its face is a zone between two closed circles, or a cap from one circle to a pole (the zone with its second ring collapsed, tested: a cap of a 1000 mm sphere has area 2 pi R h within 1%): intermediate latitude rings are added, since a strip between the two circles alone is about 5% small (tested: a 600 mm zone of a 1000 mm sphere has area 2 pi R h within 1%, and faces outward). A torus is covered where its face is a zone between two closed circles in tube sections, with intermediate sections added. Tested: zones on the outer and the inner side of a 1000/200 mm torus have area 2 pi r (R dphi + r dsin) within 1%, and face away from the tube's centre circle. Untrimmed B-spline faces, rational or not, are tessellated (see the STEP item). Trimmed B-spline faces (holes, or outer loops that cut into the domain) are tessellated: each loop is sampled in 3D (lines, circles, B-spline edge curves), mapped into (u, v) by a seeded Gauss-Newton search, and the region is triangulated and split against a grid. Tested: a quarter of a flat patch has area 250 000 mm^2, a 500 mm hole in a 1000 mm patch leaves 750 000 mm^2, and a trimmed quadratic patch with a nonlinear parameter map has its loop's area within 1%. A face whose loop does not lie on its surface (for example straight edges that are chords of a curved patch), or whose edges are other curve types, is still skipped and counted in `skipped_faces`.)

## [x] Phase 3: Measurement Tools (`tpt-nova-viz-measure`)
- [x] `Measurement`, `MeasurementKind`, `MeasurementUnit`, `MeasurementTool`.
- [x] Distance calculation.
- [x] Angle calculation (3-point and 2-line).
- [x] Area (polygon) and volume (closed mesh, divergence theorem).
- [x] Radius and diameter (three-point circle).
- [x] `f64` math throughout; unit conversion tests.
- [x] Real-time update (`measurement_update_system`).
- [x] Rendering of lines, arcs, labels (`measurement_render_system`). (`render_measurement` draws lines, angle arcs and radius circles on the CPU. `render_measurement_label` draws the value as text above the measurement, using the bundled font from `tpt-nova-viz-annotate`, and can skip labels behind solid geometry. `LabelCache` keeps rasterised text, so repeated values are drawn from memory. `measurement_render_system` is the ECS system: it draws every visible `Measurement` in the world onto a frame and returns how many labels it drew. Limit: the system does not hide labels behind geometry, so it passes no occlusion map; use `render_measurement_label` with occluders for that.)
- [x] Point placement (`measurement_input_system`) from a resolved world point. (Binding to mouse or touch is up to the host; no device code in this crate.)
- [x] Snap-to-surface (`snap_to_surface`).
- [x] Measurement history and JSON export.
- [x] Driver: `measurement_calc_driver` (Euclidean vs geodesic); implements `tpt_nova_drivers::Driver` and is hot-swap tested.
- [x] Driver: `measurement_render_driver` (arrows/lines/dashed). (Decided: not registered as a driver. The CPU overlay is a function with no ECS component to bind to. It stays a function.)

## [x] Phase 4: Annotation System (`tpt-nova-viz-annotate`)
- [x] `Annotation`, `AnnotationKind`, `AnnotationStyle`, `AnnotationLayer`.
- [x] 3D text with billboarding. (Decided: Roboto under the SIL OFL, bundled with its licence in `crates/tpt-nova-viz-annotate/assets/`. `label` rasterises text with `skrifa` outlines and `zeno` coverage, and `draw_label_at` draws it screen-aligned, centred above the projected anchor. Tested, and a sample was checked visually. Labels are CPU-drawn per call with no glyph atlas, and they ignore depth.)
- [x] Arrow and callout rendering. (CPU line overlay via `render_annotation`: arrow heads and leaders. Elbow routing for callouts is not applied.)
- [x] Cloud and polyline markup. (CPU line overlay via `render_annotation`.)
- [x] Depth-tested rendering (`annotation_render_system`). (`annotation_scene_lines` turns annotation segments into scene lines, and `annotation_text_glyphs` places glyphs from a `TextAtlas`. `annotation_render_system` adds both to the caller's scene, so the renderer's depth buffer hides any part behind its solid geometry. It draws only the annotations that `annotation_layer_system` shows. Tested on the GPU: a visible annotation draws, and hiding its layer removes it. Limits: lines are one pixel wide, and the style's `line_width` is not applied on this path. Text is screen-aligned whatever its `billboard` flag, the atlas is uploaded every frame it is used, and the atlas is fixed-size and does not evict. The SDF or vector path is still open, see `annotation_render_driver`.)
- [x] Create/edit/delete input (`annotation_input_system`, `AnnotationCommand`). (Command API; device binding is up to the host.)
- [x] Layer visibility and locking (`annotation_layer_system`).
- [x] Annotation locking to prevent accidental edits (`set_annotation_locked` to unlock).
- [x] Export annotations to JSON.
- [x] Export annotations to XML.
- [x] Driver: `annotation_render_driver` (atlas/SDF/vector). (`AnnotationRenderDriver` has a `text_path`: `CoverageGlyphDriver` and `DistanceFieldGlyphDriver` draw from the atlas, and `VectorGlyphDriver` draws the glyph outlines through `annotation_render_vector_system` as screen triangles. `annotation_render_with_driver` dispatches on that choice. Tested: the vector driver draws exactly what the vector system draws, and differs from the atlas image; a distance-field glyph's edge is opaque where coverage is partial; vector text covers the same area as atlas text within 25% at 14 px; `vector_text` matches the rasterised ink within 3%. Not done: vector edges are hard, with no antialiasing, and the vector path does not write depth beyond what the glyph path does.)
- [x] Driver: `annotation_layout_driver` (`AnnotationLayoutDriver` trait, `WordWrapLayout`).

## [x] Phase 5: Volumetric Rendering (`tpt-nova-viz-volume`)
- [x] `VolumeData`, `VolumeDataSource`, `VolumeFormat`, `TransferFunction`.
- [x] Raw (8/16-bit unsigned, float32) loader.
- [x] NRRD loader (raw and ASCII encodings).
- [x] DICOM loader (uncompressed and RLE Lossless, implicit or explicit VR, little endian; multi-slice stacks). JPEG and other compressed syntaxes return `Unsupported`.
- [x] 3D texture upload (`volume_upload_system`). (`upload_volume` puts a volume in a 3D texture once, and `render_dvr_uploaded` renders it from any camera without uploading it again. `render_dvr_gpu` still uploads on every call, for one-off renders. `volume_upload_system` (in `tpt-nova-viz-volume`) is the ECS system: it keeps each `VolumeData` entity's upload in the `GpuVolumes` resource and releases it when the component is removed. File sources (raw, DICOM, NRRD) are read on a worker thread, so the frame that starts a read does not wait for it, and a later frame uploads the result. Generated sources are built on the calling thread, since they need no file. A changed source is detected: the upload records the dimensions, voxel size, and for file sources the path, format and modification time, and a change re-uploads the entity. Tested: an in-place file rewrite and a voxel-size change both re-upload. Limits: the upload itself runs on the frame thread, since the GPU renderer lives there; a generated source has no comparable identity, so its upload is kept until the component is removed; a failed source is reported once and retried only when its inputs change.)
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

## [x] Phase 7: Export System (`tpt-nova-viz-export`)
- [x] `ExportJob`, `ExportFormat`, `ExportStatus`, `ExportSettings`.
- [x] Framebuffer/render-pass capture (`export_capture_system`, `capture_target_system`). (`export_gpu_frame` renders a `Scene` on the GPU through `tpt-nova-viz-render` and writes PNG or JPEG, tested on the RTX 3050. `export_capture_system` is the ECS system: a `CaptureRequest` resource names the output size and path, the system renders the caller's scene and view, writes the frame, and leaves a `CaptureResult` resource with the outcome. `capture_target_system` writes the frame the viewer has already drawn into its `RenderTarget`, so the file matches the viewport without drawing again. Both are tested on the GPU. Limit: the capture covers the viewport target, not the OS window, so the egui panels and window chrome around it are not in the file.)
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

## [x] Phase 8: Facade, Integration, Quality
- [x] Root `tpt-nova-viz` facade re-exports all subcrates (feature flags per subsystem).
- [x] Register components, systems and drivers with tpt-nova. (`install_resources` and `install_systems` register resources and systems. `install_drivers` registers and activates the default driver per enabled subsystem: `measurement_calc`, `pointcloud_lod`, `viz_camera_control`. Installing twice returns an error.)
- [x] Driver hot-swap integration test (`tests/hot_swap.rs`, real `DriverRegistry`).
- [x] Unit tests for each crate.
- [x] Golden-file tests for parsers (PTS, OBJ/MTL, glTF, STL, STEP tessellated cube, LAS builder).
- [x] Benchmarks (point cloud throughput, measurement accuracy). (Timings are recorded in `docs/benchmarks.md`. Measurement accuracy is checked by `crates/tpt-nova-viz-measure/tests/accuracy.rs` against analytic values, which found and fixed an origin-cancellation bug in mesh volume and polygon area far from the origin.) (Point cloud throughput (`benches/throughput.rs`) and isosurface throughput (`benches/isosurface.rs`) are dependency-free `harness = false` targets. No measurement-accuracy benchmark yet. Timings are not recorded in the repo.)
- [x] CI matrix: Linux, Windows, macOS; `fmt`, `clippy`, `test`, `deny`, `docs`. (Written in `.github/workflows/ci.yml`. It has not run on GitHub yet, so the first remote run is still to be checked.)
- [x] API docs (`cargo doc` clean with `-D warnings`), per-crate READMEs, examples (`examples/pipeline.rs`).

## [ ] Phase 9: Success Criteria (spec section 9)
- [ ] 10-billion-point LiDAR dataset loads and navigates at 30+ FPS on a mid-range GPU. (Not met, and not tested at that size. Best effort on the reference RTX 3050 with a synthetic 10 km terrain, 1280x720, cached chunks: 8.8 FPS at 10 M points and 6.7 FPS at 50 M (`cargo bench -p tpt-nova-viz-pointcloud --features render --bench scale`, results in `docs/benchmarks.md`). Before the budgeted LOD, the resident set reached 50 M points against an 8 M budget. Now LOD refinement stops at the budget, so 50 M points hold 8.0 M resident. The cost is frame rate: 2.6 FPS immediate and 6.4 FPS cached, against 3.7 and 6.7 before. Still open: the frame rate, and a test at 10 B points, which is not feasible on this machine. Latest CPU run at 50 M points (2026-12-11, `docs/benchmarks.md`): 298 ms median, 3.4 FPS, with the render stage at 77% of the frame. The 30 FPS target is about 9x away on the CPU path, and this machine has no route to 10 B points in memory.)
- [ ] STEP file parsed and rendered with correct materials and hierarchy. (STEP is parsed at mesh level and can be drawn by the CPU renderer. Colours are read from `STYLED_ITEM` chains (`COLOUR_RGB` through fill-area or surface styles) on tessellated and planar or cylindrical B-rep faces, and each colour becomes a material. The assembly is read from the product structure (`PRODUCT`, `PRODUCT_DEFINITION`, `SHAPE_DEFINITION_REPRESENTATION`, `NEXT_ASSEMBLY_USAGE_OCCURRENCE`). Each occurrence is a node, so a product used twice appears twice. Placements (`CONTEXT_DEPENDENT_SHAPE_REPRESENTATION` with an `ITEM_DEFINED_TRANSFORMATION`) are applied to each occurrence's meshes, and faces no product links to keep their own node. Untrimmed B-spline faces are read from `B_SPLINE_SURFACE_WITH_KNOTS`, and rational ones from their complex-entity form with `RATIONAL_B_SPLINE_SURFACE` weights, and tessellated (tested: a bilinear and a quadratic patch whose parameterisation is uneven both keep their 1000 mm square area, and a rational quarter-disc has the area of its sector within 0.5%). Trimmed B-spline faces are tessellated now (Phase 2, `cad_tessellation_driver`). Not done: other material properties. Transparency (`SURFACE_STYLE_TRANSPARENT`) needs a depth-sorted, blended triangle pass in `tpt-nova-viz-soft`, and the triangle path is opaque and depth-tested only, so it is a renderer change, not a reader change. Tested with hand-written STEP text, not vendor files.)
- [x] CAD distance measurement accurate to 0.01 mm. (Tested at model-scale coordinates in `tests/accuracy_and_export.rs`; not yet checked against a real CAD file.)
- [x] 3D annotation placed, edited and exported to JSON. (Tested in `tests/accuracy_and_export.rs`.)
- [ ] DICOM CT scan rendered with interactive transfer function adjustment. (The loader and CPU renderer exist. `tpt-nova-viz-ui` renders a volume on the GPU with window and level sliders, and a folder path field loads a DICOM series (`load_dicom_dir`). Slices stack by position along the normal (`ImagePositionPatient` with `ImageOrientationPatient`) when every file has both, and by file name otherwise. Loaded values are normalised to 0..1 for the sliders, so Hounsfield calibration is not shown. The read and parse run on a worker thread, and the frame thread only uploads the finished volume. The viewer has a transfer-function editor (see the Phase 5 transfer item). The viewer has a folder dialog (Browse). Real data: `CT_small.dcm` (pydicom's MIT-licensed test file, a 128 x 128 signed 16-bit CT slice) is in `crates/tpt-nova-viz-volume/tests/fixtures`. A test loads it and checks dimensions, rescale and the first and centre pixels against a separate stdlib reader. The CLI renders it (`tpt-nova-viz render`), and the image shows the vertebral body. Not done: a full CT series, and the viewer's transfer-function editing on this data, which needs a window to drive.)
- [x] Camera orbits, pans and zooms with sub-millimeter precision. (Software check, not a rig: 1000 pans of 0.5 mm at 1000 km from the origin end within 1 µm in `f64`, and the rebase to `f32` keeps 0.5 mm offsets within 1 µm relative to the eye. No rendered or physical test.)
- [x] High-resolution PNG export completes without blocking the UI. (The viewer's Export control renders the current view at 1x to 4x the viewport size on a worker thread, with its own GPU device, and writes PNG or JPEG by file extension. The frame thread does no rendering or readback for an export. The worker keeps a normalised CPU copy of the volume so it can upload it on its own device, which doubles the volume's memory while it is shown. Tested on the GPU at a size larger than the viewport, checking the PNG header. Not tested on a large export or a slow disk, and the window itself was not checked on screen.)
- [x] Dependency tree passes `cargo-deny` against the dual-license policy.

## [ ] Phase 10: Review Follow-ups (2026-12-09 review)

### Bugs and build health
- [x] Clippy with `-D warnings` on the whole workspace (`cargo clippy --workspace --all-targets -- -D warnings`). Two `needless_range_loop` warnings were seen in the CAD crate's test code during the review. On re-run on 2026-12-09 they did not reproduce and clippy passes with zero warnings, so CI's clippy job should pass. Re-check after the next CAD change.
- [x] Commit or branch the uncommitted work: 15 modified files and 2 untracked files (`brep.rs`, `step.rs`, `gpu.rs`, `label.rs`, `bspline.rs`, `vector.rs`, and others) were not in git history. (Committed on branch `review-followups`, not pushed.)
- [x] Remove the `tpt-math` and `tpt-media` checkout steps from `.github/workflows/ci.yml`. (Done with the next item: no CI job checks out a sibling repo now.)
- [x] Remove `tpt-math` and `tpt-media` from the README "Upstream dependencies" section. (Done. The section now names only `tpt-nova`.)
- [x] Replace the sibling path dependencies (`path = "../tpt-nova/..."` in the workspace `Cargo.toml`) with a method that builds from a fresh clone. (`tpt-nova-ecs` and `tpt-nova-drivers` are git dependencies pinned to `2ff71ab`, the upstream `master` commit. `deny.toml` allows the git source. The build resolves them from GitHub. Bump the rev deliberately; both crates come from the same rev.)
- [x] Confirm whether the GPU tests run or skip on CI. (They skip: the hosted runners have no Vulkan adapter, so `gpu_for_test` prints `SKIPPED`. A new `gpu-test` job installs Mesa lavapipe and sets `TPT_GPU_REQUIRED=1`, so a missing adapter fails. The job has not run on GitHub yet.)
- [x] Review `expect("inserted above")` in [ops.rs](crates/tpt-nova-viz-annotate/src/ops.rs#L58). (Replaced. `ids` allocates from an existing counter or inserts a new one and allocates from it directly, so no lookup can fail. Not reachable from user input in any case.)
- [x] Replace the placeholder ECS schemas in `schemas/` (component names only, no fields, no events) with real field definitions, or mark them as unused. (Marked unused: the descriptions now say no code reads the files, and the components are Rust types. No field definitions were added.)

### Adoption and documentation
- [x] Add a quick start to the README: install steps, the sibling checkout (or whatever replaces it), and a 20-line example taken from `crates/tpt-nova-viz/examples/pipeline.rs`. (Done. The sibling checkout is gone, so the steps are clone and test.)
- [x] Add runnable examples: PTS point cloud to LOD render, STEP/OBJ measurement, DICOM window/level to PNG, and an annotated PDF report. (Done as `pts_lod`, `measure_part` (OBJ; STEP not in the sample set), `dicom_window_level`, and `annotated_report`, in `crates/tpt-nova-viz/examples/`. `pts_lod` reports LOD selection counts and does not draw the cloud, since drawing needs a GPU. `annotated_report` writes a PDF with a rendered slice, measurements, and an annotation.)
- [x] Add a small sample data set (LAS, OBJ, a tiny DICOM series, NRRD) in `samples/`, or a download script. The existing fixtures are inside the pointcloud tests. (Done: `samples/` holds an OBJ with MTL, a 2000-point PTS scan, a 2000-point LAS 1.2 scan (`scan.las`, read back in a test), a 64-cubed NRRD, and an 8-slice DICOM series, all written by `cargo run -p tpt-nova-viz --example make_samples`. The LAS writer is in the example.)
- [x] Add a `cargo generate` template for a viewer application. (`templates/viewer-app/`. Its placeholders were substituted and it was type-checked against the local workspace. Not run through `cargo generate` itself. The dependency is git on `master`, with a revision prompt.)
- [x] Add a docs landing page with crate-level docs and the pipeline example, so the docs.rs pages work as an entry point. (The facade's crate docs have a getting-started section with a doctest, and they list the examples.)

### Features (proposed)
- [x] Headless CLI, `tpt-nova-viz info | render | measure | convert`, for batch pipelines and CI screenshot diffs. (`crates/tpt-nova-viz-cli`, binary `tpt-nova-viz`. It also has `diff`. Not built: the screenshot diff itself. `render` writes the PNG that a diff would compare.)
- [x] MCP server that exposes load, measure, annotate, and render-to-PNG to AI agents. (`tpt-nova-viz mcp` speaks MCP over stdio, protocol 2024-11-05. Tools: `info`, `measure`, `convert`, `diff`, `render`. No annotate tool: annotations are not stored in files, so there is nothing to load and edit. Tested in unit tests and by a stdio smoke run.)
- [x] Python bindings through maturin, so the library can be used from notebooks. (`crates/tpt-nova-viz-python`, module `tpt_nova_viz`. It wraps measurement, CAD summary, point cloud summary, convert and render. A wheel built with maturin and imported in a clean venv. Not built: notebook examples and a PyPI release.)
- [ ] Browser viewer through WebGPU and WASM, using the existing wgpu renderer. (Status 2026-12-11: the licence question is settled. `wgpu` 30.0.2 with the WebGPU feature, resolved for wasm32, has only MIT-licensed or Zlib dependencies, so bringing it back does not need an Apache-only crate. Still open: the GPU stack has to return to the workspace, and that needs a browser test this machine cannot run. `tpt-nova-viz-volume` and `tpt-nova-viz-web` both build for wasm32 (`cargo check`, 2026-12-11). The earlier note that they fail was stale. The browser viewer below is CPU-only. Not browser-tested.)
- [x] Browser slice viewer: `tpt-nova-viz-web` (wasm-bindgen) draws a volume slice on the CPU into RGBA, and `web/index.html` shows it on a canvas with axis, slice, window and level controls. (Built with `wasm-pack`/`wasm-bindgen`, output in `web/pkg/` (not committed). Tested on the host: slice orientation and window/level. CI checks that it compiles for wasm32. Run as a smoke test in Node 22 (the wasm-bindgen bundle, phantom, slice and error path); the page itself has not been opened in a browser, so that check is still outstanding. No volume rendering, only the slice view.)
- [x] Assembly diff for CAD revisions, highlighting added, removed, and changed parts. (`tpt_nova_viz_cad::diff_models`: parts matched by node path, compared on triangle count, bounds and area. Exposed by `tpt-nova-viz diff` and the MCP `diff` tool. Tested. Not built: highlighting in the viewer.)
- [x] One-click measurement report: rendered view, measurements, and annotations combined into a PDF, using the existing PDF writer. (The viewer's Save report button writes a one-page PDF with the current slice, the measurement list and the report title. It is drawn from the CPU slice, not the viewport. Viewer annotations are not in the report yet. The `annotated_report` example shows annotations on a report, but the viewer does not keep annotations to include.)

### Viewer usability
- [x] Replace the typed DICOM folder path with a native file or folder picker. (A Browse button opens the system folder dialog through `rfd` on a worker thread, and the chosen path fills the field. The typed path still works.)
- [x] Add a keyboard-shortcut overlay. (`?` or F1 opens it, Esc closes it, and the Controls panel has a button. V and P switch between volume and points. The overlay lists only these shortcuts.)
- [x] Add undo for measurements. (The viewer has a slice measurement tool: click two points on the slice, and the distance in mm is added to the list. Ctrl+Z and Ctrl+Y (or Ctrl+Shift+Z) and the Undo/Redo buttons use `MeasurementHistory`. Right-click drops a pending first point. Tested in the history's unit tests; the viewer wiring compiles and runs its frame in tests but has not been driven by a person in a window.)
- [x] Add a status bar showing units, point count, and LOD level. (The bottom bar shows, by mode: the volume's voxel counts and spacing in mm; the slice index, measurement count and points placed; or the point cloud's drawn and total points and LOD node count, or a note that the demo grid is shown. The last message follows.)

### Automation
- [x] Add `cargo-semver-checks` before publishing. (A `semver` job in `ci.yml` runs `check-release` against the PR's base commit on pull requests. The crates are `publish = false`, so it currently has no published release to check and reports nothing. It becomes active when the crates are published.)
- [x] Automate changelogs with `release-plz`. The per-crate `CHANGELOG.md` files are maintained by hand. (`release-plz.toml` and `.github/workflows/release-plz.yml` open release PRs and write changelog entries. Publishing stays off. The per-crate changelogs are not yet reconciled with the generated ones, and the workflow has not run on GitHub.)
- [x] Run GPU tests in CI with Mesa lavapipe, so they run instead of skipping. (`gpu-test` job in `ci.yml`: installs `mesa-vulkan-drivers` and sets `TPT_GPU_REQUIRED=1`. Not yet run on GitHub, so it may need a tweak for the lavapipe ICD path.)
- [x] Add a benchmark regression gate. `docs/benchmarks.md` records timings, but CI does not check them. (`scripts/bench-gate.sh` times the isosurface benchmark on the PR base and on the head, on the same runner, interleaved, and fails when the head's best time is more than 15% slower. A `bench-gate` job in `ci.yml` runs it on pull requests. It has not yet run on GitHub. The gate needs a buildable base: the commit before the git-dependency change does not build from a clean checkout.)
- [x] Add `cargo-nextest` for faster test runs. (`nextest` job in `ci.yml`. Not run on GitHub yet.)
- [x] Add a pre-commit hook that runs `cargo fmt --check` and clippy. (`.githooks/pre-commit`. Enable it once per clone with `git config core.hooksPath .githooks`.)
- [x] Add Dependabot or Renovate for dependency updates. (`.github/dependabot.yml` for Cargo and GitHub Actions, weekly.)

## [ ] Phase 11: Platform Review Follow-ups (2026-12-12 review)

Leads from a read-only code review. Each bug is unverified until a failing test reproduces it.

### Bugs: untrusted-input hardening
- [x] glTF: add a depth and cycle guard to node traversal (`cad/src/gltf.rs` `visit`, around :111-132), and use a `roots` fallback that cannot loop. (Done: depth limit 256 and an instance cap of 1,000,000 in `visit`. A self-referencing node is now an error; test `self_referencing_node_is_an_error_not_a_stack_overflow`.)
- [x] glTF: checked arithmetic in `accessor_view` and `read_vec3`/`read_indices`, check `bufferView.byteLength`, and reject a NORMAL count that differs from POSITION (`gltf.rs` :143-151, :432-483). (Done: tests `oversized_or_out_of_view_accessors_are_errors` and `well_formed_accessor_still_loads`.)
- [x] glTF and OBJ: reject absolute and `..` external URIs (`gltf.rs` :260, `obj.rs` :63). (Done through a shared `join_relative` helper; test `external_references_stay_inside_the_model_folder`. Still open: a missing MTL is still skipped silently, so reporting it is a behaviour change left for later. Percent-decoding of URIs is also not done.)
- [x] STEP and IFC: limit nesting depth in `list`/`param`/`complex_parts`, and use checked arithmetic for the `i - 1` reference index (`step.rs` :225-265, :480). (Done: nesting limit 128 through a `nested` helper; `checked_sub` in `build_mesh`. Tests `deeply_nested_parameters_are_an_error_not_a_stack_overflow` and `extreme_triangle_index_is_an_error_not_a_panic`. IFC shares this parser.)
- [x] DICOM: checked size arithmetic, reject `Rows`/`Columns` of 0, check that every slice matches the first slice's dimensions, and limit undefined-length sequence recursion (`volume/src/dicom.rs` :56-60, :92, :177-198, :323, :358-368). Cap the `rle.rs` :40 allocation. (Done: tests `zero_rows_is_an_error_not_a_division_by_zero`, `slices_with_a_different_grid_are_rejected`, `nested_undefined_length_sequences_are_bounded`; RLE frame size capped at `MAX_FRAME_BYTES`.)
- [x] NRRD: checked `dims.product()`, check the size before copying the body (`volume/src/nrrd.rs` :97, `volume.rs` :25). (Done for the raw path: `nrrd_byte_len` rejects zero sizes and overflow, and the size check runs before the big-endian copy. Test `huge_or_zero_sizes_are_rejected_without_panic`. `volume.rs` `Volume::new` still multiplies unchecked, and the ASCII path is not covered.)
- [x] LAS: bounds-check `parse_las_header` for a 255-byte read, bound allocations by the file's real length, and reject NaN or infinite scale and offset (`pointcloud/src/loader.rs` :187-195, :278-306). (Done: tests `las_header_refuses_a_buffer_shorter_than_its_header` and `las_header_rejects_non_finite_or_zero_scale`; VLR and batch sizes capped.)
- [x] STL: use checked arithmetic for `84 + 50*n` so it does not overflow on wasm32 (`cad/src/stl.rs` :21-37). (Done: the length check is computed in `u64`. Test `huge_facet_count_with_short_body_is_not_binary`. The 64-bit test cannot show the wasm32 overflow itself.)
- [ ] Viewer: clamp the canvas width and height to at least 1 without writing past a row, and guard the `clamp(min, max)` and `img.width - 1` underflow (`ui/src/app.rs` :285-302, :413-440).
- [x] MCP: restrict paths to an allowlisted root, catch panics per tool call, and cap the line length read from stdin (`cli/src/mcp.rs`). (Done: `--root` folders, default cwd, symlink-aware `confine`; `catch_unwind` around each call; 4 MiB request cap. Tests `paths_must_stay_inside_the_roots` and `an_oversized_request_gets_an_error_and_the_server_keeps_going`.)
- [x] GPU: replace `wait_for_fences(u64::MAX)` with a timeout (`gpu/src/lib.rs` :674), confirm host-coherent memory or flush after writes (:735-740), and enable portability enumeration for macOS (:113-117). (Done in code: 30 s timeout, leaked objects on timeout rather than destroying in-use ones, MoltenVK portability flags on macOS. Not run on a real GPU or on macOS.)
- [x] Atomic chunk writes: write to a temp file and rename (`pointcloud/src/chunk_store.rs` :84).
- [x] ASCII loader: report or skip a malformed line instead of aborting, cap line length, and filter NaN and inf in `load_file` (`pointcloud/src/loader.rs` :360-390). (Done: errors carry "line N:", 64 KiB line cap, non-finite points dropped. Test `ascii_malformed_line_reports_its_number_and_nan_points_are_dropped`.)
- [x] E57: add a size cap or streaming path (`pointcloud/src/e57_reader.rs` :16-40). (Done: `MAX_E57_POINTS` = 2^27 enforced in the read loop. Not streaming.)

### Tests and fuzzing
- [ ] Add `cargo-fuzz` targets for STEP, IFC, glTF, OBJ, STL, DICOM, NRRD, LAS and PTS, each with a seed corpus from the existing fixtures. (Partly done: `fuzz/` has 9 targets with seeds; IFC has no seed files yet. Deterministic mutation smoke tests run on every OS. Still open: the targets have not run under libFuzzer, since Windows MSVC cannot link them, and no Linux CI job runs them.)
- [ ] Regression test for each hardening fix above, using a crafted malformed input.
- [ ] Add tests for `tpt-nova-viz-python`, `-cli`, `-gui` and `-window`.
- [ ] Test STEP and IFC with real vendor files, and DICOM with a full CT series.
- [ ] Run the never-run CI jobs on GitHub (bench-gate, semver, release-plz, nextest) and fix what fails.
- [ ] Run `cargo-deny` across all targets, not only ubuntu, and add a wasm-pack build smoke test to CI.

### Docs drift
- [x] Rewrite the README crate table and status line for the CPU/`tpt-window`/`gui`/`gpu` architecture. Remove the wgpu, egui and `tpt-nova-viz-render` references, and add `-soft`, `-window`, `-gui` and `-gpu`.
- [x] Update the `-ui`, `-soft`, `-cad`, `-export`, `-volume` and facade READMEs, and `drivers/README.md`, so they no longer describe the removed stack. The viewer README was rewritten to the current modes and shortcuts. (The `render` feature is now CPU, and the removed `render_dvr_gpu`, `volume_upload_system` and `export_gpu_frame` are gone from the docs.)
- [x] Reconcile LAZ status: README and `docs/point-cloud-input.md` say unsupported, and TODO.md Phase 1 marks it done. Make all three agree. (The Phase 1 LAZ item now says it is superseded by M6.)
- [x] Remove the stale B-rep and marching-cubes "not implemented" line from the README. (Replaced with the current status.)
- [x] Python README: replace `samples/scan.las` (gitignored) with `samples/scan.pts`.
- [x] Check `.gitignore` against the committed `web/pkg/` build output, and resolve the conflict with the "not committed" note. (No conflict: `web/pkg/` is in `.gitignore` and only `web/index.html` is tracked. The files on disk are local build output.)

### Adoption
- [ ] Add a "Try it in 60 seconds" section with screenshots or a GIF, a format-support matrix and a troubleshooting section.
- [ ] Viewer: accept a file path argument, drag-and-drop, auto-detect the mode from the extension (reuse `file_kind` in `cli/src/commands.rs`), and keep a recent-files list and a config file.
- [ ] Tag-driven release workflow that builds prebuilt Windows, Linux and macOS binaries (cargo-dist) and adds `cargo-binstall` metadata.
- [ ] Web demo on GitHub Pages with NRRD and DICOM drag-and-drop.
- [ ] Python wheels (maturin-action, abi3), `.pyi` stubs, pytest tests and a notebook example.
- [ ] Better samples: a multi-part STEP, an IFC, a coloured LAS tile and a real small CT, with `samples/README.md` recording licences and provenance.
- [ ] Make `templates/viewer-app` a real viewer. Add headless-batch, Python and web templates.
- [ ] Cookbook in `docs/`: STEP to glTF, diff revisions, LOD for a 50 M-point cloud, measuring in a chosen unit.
- [ ] Document the extension traits (`CadParser`, `PointLoader`, `SceneExporter` and others) with a worked "add a loader" example.

### Viewer and CLI features
- [ ] Viewer CAD mode with orbit, pan and zoom via `tpt-nova-viz-camera`, plus selection, explode and section controls.
- [ ] Viewer session files (`.nviz.json`) for sources, camera, transfer function, annotations and measurements. Add transfer-function presets, a menu bar, an F12 screenshot and HiDPI scaling.
- [ ] CLI: `render` for CAD and point clouds (turntable, standard views), `--json` output, shell completions, and point-cloud `convert` and `decimate` (wrapping `partition_file`). (Done: `render --view front|top|iso --size WxH` for CAD and point clouds, `info --json`, `completions bash|zsh|powershell`, `decimate` to xyz/pts. Still open: turntable, `--json` for other commands, and `convert` for point clouds.)
- [x] CLI `run job.toml` batch mode. (Done for the CLI: `tpt-nova-viz run job.toml`, in `cli/src/job.rs`. Steps are checked before any runs, and the first failure stops the job. Tests in `job.rs`; a 4-step sample job ran end to end. Not yet shared with MCP or Python.)
- [ ] MCP: add `annotate`, `screenshot` and sample-data resources.
- [ ] Measurement report: include viewer annotations, and draw the view from the viewport rather than the CPU slice.

### Ideas (to evaluate)
- [ ] Let an MCP agent drive a live viewer session and save the result to a session file.
- [ ] Review workflow that combines CAD `diff` with annotations.
- [ ] Reproducible report generator from dataset and template to PDF.
- [ ] Unit auto-detection from bounds and file headers, with mismatch warnings.
- [ ] Driver panel for live algorithm hot-swap and comparison.
- [ ] Out-of-core point clouds in the viewer with a LOD HUD.
- [ ] `thumbnail` command and golden-image kit built on the CPU renderer.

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

## Phase 9: Apache-only removal (CPU renderer replaces wgpu, egui, winit)

Goal: `cargo deny check licenses` passes with Apache-2.0 allowed only alongside MIT. Chosen route: a CPU software renderer and our own UI, with `tpt-window` for windowing.

- [x] M1. `tpt-nova-viz-soft` crate: points (1 px and discs), one-pixel lines, depth-tested two-sided triangles with Lambert and Cook-Torrance shading, screen triangles, glyphs (coverage and distance field). Ported and passing: all 20 GPU expectations for those features in `tests/gpu.rs` (no GPU, no skip). Clippy `-D warnings` clean.
- [x] M2. Point chunk cache and budget. **Decided (recommended): no CPU cache.** The octree LOD already bounds the points drawn per frame, so the cache's job (saving GPU uploads) does not apply. Tasks:
  - [x] M2.1 Drop the cache tests (`cached_chunk_*`, `budget_evicts_*`) from the port, and say so in the test file. Done: the cache-specific test was removed from `tests/render_scene.rs`.
  - [x] M2.2 Per-frame point budget on the CPU path: `pointcloud_render_system` caps each frame at `FRAME_POINT_BUDGET` (4 M). Measured at 10 M points on the reference machine (median 290 ms, 2.5 M drawn, peak residency at the 8 M budget), recorded in `docs/benchmarks.md`. The 50 M point CPU run is done (2026-12-11): median 298 ms, 3.4 FPS, peak resident 8.0 M at the 8 M budget, recorded in `docs/benchmarks.md`.
- [x] M3. Volume DVR raycasting on the CPU. `SoftRenderer::render_volume` in `crates/tpt-nova-viz-soft/src/raycast.rs` follows `volume.wgsl`: trilinear sampling with a half-voxel margin, window/level, LUT interpolation, step-length opacity correction, clip plane, early termination at alpha 0.99, and a 65536-step cap. Rows run on `std::thread::scope`; output is checked identical for 1, 5 and 64 threads. The three GPU volume tests are ported (`tests/volume.rs`), plus step-length invariance and determinism tests. 30 soft-crate tests pass; clippy `-D warnings` is clean. Output is premultiplied colour with accumulated alpha, as the GPU wrote it.
  - [x] M3.1 Parity checked on an NVIDIA RTX 3050 (`crates/tpt-nova-viz-render/tests/parity.rs`): same volume, window, step, density and clip plane. Worst channel difference 1 of 255, mean 0.006. The test is removed with the GPU crate in M7.
  - [x] M3.2 `tpt-nova-viz-volume/src/render.rs` no longer has its own raycaster. `render_dvr` and `render_dvr_region` keep their public API and call `SoftRenderer::render_volume_region` (new in soft, with tile support). `render_slice` stays in the volume crate. One raycaster remains.
  - [x] M3.3 Slice view (`render_slice`) is CPU already, and the volume export path now uses the soft crate (M4).
  - [x] M3.4 Benchmark a 512^3 volume at 1024 x 1024 on the reference machine in `docs/benchmarks.md` (`benches/raycast.rs`). CPU median 2.4–2.8 s, GPU 5.6–5.9 ms, a gap of about 400–500×. The CPU has only thread-splitting so far, so that gap is what to reduce if CPU volume needs to be interactive.
  - [x] M3.5 Decided: an explicit CPU composite step, `tpt_nova_viz_soft::composite_premultiplied_over`. It computes `src + dst * (1 - src_alpha)` in premultiplied space and returns straight alpha, so an opaque geometry frame stays opaque. Tested in the soft crate. The viewer wiring goes with M5, because the viewer is still on the GPU. Original task: decide how the viewer composites the premultiplied volume image over geometry. The GPU path drew it in the same pass; the CPU path needs an explicit composite step.
- [x] M4. Export paths on `SoftRenderer`. Done in this step:
  - The render crate's scene and raycast types are now re-exports of `tpt-nova-viz-soft`, so every consumer uses one set of types. Consumers did not need edits.
  - `tpt-nova-viz-export`: `export_frame` (CPU) replaces `export_gpu_frame`. `export_capture_system` no longer takes a renderer. Module renamed `gpu_capture.rs` to `capture.rs`. Frame tests run without a GPU and no longer skip.
  - `tpt-nova-viz-ui/src/export.rs`: PNG and JPEG exports for points, point cloud and volume render on `SoftRenderer`. The worker makes no GPU device. The viewer's export tests run without a GPU.
  - `lookup_table` and `LUT_SIZE` moved from the GPU wrapper to the volume crate's CPU module (`render.rs`).
  - Checked: `cargo clippy --workspace --all-targets -D warnings` and `cargo fmt --check` pass.
  - Ported in M4.1 to M4.4 and M5/M7: the GPU consumers now use `SoftRenderer`, and the GPU-only code was deleted with `tpt-nova-viz-render`.
  - [x] M4.1 Port the GPU consumers of `GpuRenderer` in annotate, cad and pointcloud (`render_system_gpu`, `render_scene_gpu`, `render_scene.rs`, `gpu_scene.rs`, `scene.rs`) to `SoftRenderer`. Their scene types already match.
  - [x] M4.2 The viewer's tests now draw on the CPU (`scene::tests::demo_scene_draws_points`, `phantom_draws_a_volume`).
  - [x] M4.3 Deleted: `capture_target_system`, `tpt-nova-viz-volume`'s `gpu_render.rs` and `upload_system.rs`, and the GPU half of `benches/raycast.rs`.
  - [x] M4.4 `tpt-nova-viz-pointcloud/benches/scale.rs` ported to `SoftRenderer`. It draws the same per-frame budgeted scene the viewer uses; the GPU cache mode and its stats are gone (M2). The `tpt-nova-viz-render` dev-dependency is removed.
- [x] M5. UI: replace egui with our own immediate-mode UI on `tpt-window` (windowing and input). The viewer runs on this path now (M7 removed egui). Checked on Windows: the sidebar, slice view, a measurement made with two clicks, and the volume and point views all drew. X11 is written but not run; Wayland and Cocoa `present_rgba` are still `Unsupported` in `tpt-window`, so the viewer cannot show frames on those platforms yet (M5.1 open). **Decided (recommended): our own immediate-mode UI on `tpt-window`, with text from our own bitmap font.** `ab_glyph` is Apache-only, and a bitmap font avoids a font dependency. Tasks:
  - [x] M5.1 Window and event loop on `tpt-window` (`new_event_loop`, `poll_events`), with a surface that accepts our RGBA frame. Check the facade on all three platforms. (Status 2026-12-11: unblocked. `present_rgba` now exists on Wayland (wl_shm) and macOS (CGImage in the content view) as well as Windows and X11, in `tpt-window` 078e949, which this crate pins. Both new backends are type-checked and clippy-clean for their targets. Not run: no Wayland compositor, X11 display or Mac is available to this machine, so the viewer has not been seen on those platforms.)
    - Checked (cached `tpt-window` 3c09034): the facade gives a window, its raw handles and the event loop. It has no CPU present path. The only present call is `tpt-window-wgpu`'s `present(queue)`, which is the GPU stack M7 removes. So a surface for our RGBA frame needs a decision, not just code. Options: (a) add a `present_rgba` path to `tpt-window` (their repo, so this needs your go-ahead to change and publish it); (b) write the blit per platform in our crate (GDI on Windows, X11 put_image on Linux, Cocoa on macOS). Option (b) adds platform code and may pull in Apache-only X11 or Wayland crates. Waiting on the choice.
    - Windows, done as a spike (`crates/tpt-nova-viz-window`): an example opens a tpt-window window, runs its event loop, and blits an `RgbaImage` through GDI with the HWND from `SurfaceTarget`. It ran 300 frames and exited cleanly, and a screenshot showed the gradient frame in the window. Superseded by option (a): `tpt-window` now has `Window::present_rgba` (pushed to `tpt-solutions/tpt-window` master, commit `0b9bbfa`, pinned here). `tpt-nova-viz-window` calls it. Windows (GDI) ran in the screenshot test. X11 (`XPutImage`) type-checks for Linux but has not run on a display. Wayland and macOS return `Unsupported` until their backends implement it. `tpt-window` is listed in `allow-git`.
    - The template manifests inside the tpt-window checkout make cargo print `invalid character {{project-name}}` errors. The build still succeeds. The fix belongs upstream.
  - [x] M5.2 Immediate-mode widgets in `crates/tpt-nova-viz-gui`: `label`, `button`, `choice`, `text_field`, `slider`, `colour` (three RGB sliders), and `curve` (a unit-square editor for transfer-function points). Clipping limits widgets to a region, and the sidebar scrolls by drawing into a tall image and copying the visible part. Text fields take typed characters from `ImeEvent::Commit`, which Windows sends for `WM_CHAR`. The file and folder dialogs wrap `rfd` 0.15 (MIT). The viewer uses all of them. Known gaps: no secondary-button handling beyond the slice's right-click, the transfer editor removes only the last colour or opacity point, and the viewer draws at physical pixels, so on a high-DPI screen the text is small.
  - [x] M5.3 Bitmap font for the glyph atlas. `crates/tpt-nova-viz-soft/src/font.rs` holds the 128 basic Latin glyphs as 8 × 8 rows, and `basic_atlas()` builds the `GlyphAtlas`. The rows come from Daniel Hepper's `font8x8_basic.h`, which states a public-domain licence and credits IBM's public-domain VGA font. They are copied into our crate, so there is no font dependency. Tests check the bit order and atlas layout. Labels still need the M5.2 widgets to use it.
- [x] M6. Point-cloud input. **Decided (recommended): LAS only, read by our own reader. LAZ is dropped for now.** A LAZ decoder is a large job, and LAS covers uncompressed clouds. Done: `laz` is removed from the workspace. `.laz` files and LASzip-flagged LAS headers return `Unsupported` with the message in `LAZ_UNSUPPORTED`. Tasks:
  - [x] M6.1 Write the LAS reader (`tpt-nova-viz-pointcloud`) without `laz`. Keep the existing LAS tests.
  - [x] M6.2 Remove `laz` from the point-cloud loader and its test helper (`build_laz`, `laz_round_trip_matches_uncompressed_points`). Reject `.laz` with a clear `Unsupported` error, and update the CLI's supported-format message.
  - [x] M6.3 Recorded in `docs/point-cloud-input.md`: LAZ needs a conversion to LAS first, and a LAZ decoder is the follow-up.
- [x] M7. Removed `tpt-nova-viz-render`, `wgpu`, `egui*`, `winit`, `pollster`, `bytemuck`, `rfd` 0.18 (the workspace entry) and the `gpu-test` CI job. `cargo deny check licenses` passes (`licenses ok`), with two unused-allowance warnings for `BSL-1.0` and `Unicode-DFS-2016` left in `deny.toml`. The workspace tests and `clippy -D warnings` pass on Windows. Re-run `cargo deny check licenses` with Apache-2.0 out of the allow list. After M6, the remaining rejects are: codespan-reporting, dpi, gethostname, gl_generator, glutin_wgl_sys, khronos_api, self_cell, spirv, unicode-general-category, and the GPU/UI stack (egui, epaint, naga, wgpu, winit). `arboard` and `x11rb` are also rejected now; they come in with egui and winit, so they should drop with M7.
- [x] M8. Decided: `tpt-raster` is not adopted. Nothing in the viewer or export needs it. Overlays and labels use the glyph atlas in `tpt-nova-viz-soft` (M5.3 supplies the bitmap font). Export resampling, if needed, is a box filter in the soft crate. No `allow-git` entry is added. Revisit only if vector text paths become a requirement, and then add the `deny.toml` entry in that change.

Decision log:
- `tpt-matrix` has no code. `raster` and `prism` are not on GitHub under `tpt-solutions`.
- `tpt-window` facade is clean on Windows, Linux and macOS (checked against the Apache-only list).
- `tpt-raster` depends on `libm` and the optional `tpt-simd` crates, both dual-licensed, and on local stubs inside its own repo.
- Point cache (M2): no CPU cache; octree LOD bounds the work per frame (recommended and applied to M2).
- UI (M5): our own immediate-mode UI on `tpt-window`, with our own bitmap font (recommended).
- Viewer (M5/M7): drawn on the CPU and shown with `tpt-window`'s `present_rgba`. The viewer was ported in one pass: window loop and input, then the panels, with the GPU code removed in the same change. The volume view is cached and redrawn only when its settings change, because the CPU raycast of a 512³ volume takes seconds.
- LAZ (M6): LAS only for now; LAZ dropped with a clear error (recommended).
- Volume raycasting (M3): CPU DVR in `tpt-nova-viz-soft`, matching the GPU shader. Done.
