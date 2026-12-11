# Drivers

Hot-swappable behaviour for tpt-nova-viz. Three components are registered as real `tpt_nova_drivers::Driver`s and loaded through `DriverRegistry`:

- `measurement_calc` (`MeasurementCalcDriver`), hot-swap tested in `crates/tpt-nova-viz/tests/hot_swap.rs`
- `pointcloud_lod` (`PointCloudLodDriver`)
- `viz_camera_control` (`CameraControlDriver`)

`pointcloud_loader` (`PointCloudLoaderDriver`) is also a registered `Driver`, but `install_drivers` does not register it. A host registers it when it wants file-backed clouds loaded through the registry.

`tpt_nova_viz::install_drivers` registers and activates the first three for the enabled subsystems.

The other entries are trait-based strategies inside each crate. They can be selected in code, but they are not registered as `Driver`s and have no `.nova` manifest yet.

| Driver | Where | How it is implemented |
|---|---|---|
| `measurement_calc_driver` | `tpt-nova-viz-measure` (`MeasurementCalcDriver`: Euclidean, geodesic) | `tpt_nova_drivers::Driver`, hot-swap tested |
| `pointcloud_lod_driver` | `tpt-nova-viz-pointcloud` (`PointCloudLodDriver`) | `tpt_nova_drivers::Driver`; runs the screen-error LOD pass |
| `viz_camera_control_driver` | `tpt-nova-viz-camera` (`CameraControlDriver`) | `tpt_nova_drivers::Driver`; runs input, fit and update |
| `cad_parser_driver` | `tpt-nova-viz-cad` (`CadParser`, `CadParserRegistry`: OBJ, STL, glTF, STEP, IFC) | Trait and registry |
| `cad_material_driver` | `tpt-nova-viz-cad` (`MaterialModel`: Phong, PBR) | Trait; the CPU PBR model in `tpt-nova-viz-cad` and the PBR shading in `tpt-nova-viz-soft` implement the same model |
| `pointcloud_loader_driver` | `tpt-nova-viz-pointcloud` (`PointCloudLoaderDriver`: bulk or streaming load) | `tpt_nova_drivers::Driver`, not registered by `install_drivers` |
| — | `tpt-nova-viz-pointcloud` (`PointLoader`: LAS, PTS, XYZ) | Trait, selected by `loader_for`; no driver name yet |
| `annotation_layout_driver` | `tpt-nova-viz-annotate` (`AnnotationLayoutDriver`: word wrap) | Trait |
| `annotation_render_driver` | `tpt-nova-viz-annotate` (`AnnotationRenderDriver`: `CoverageGlyphDriver`, `DistanceFieldGlyphDriver`) | Trait; chosen when a text atlas is created |
| `cad_tessellation_driver` | `tpt-nova-viz-cad` (`CadTessellationDriver`: `EarClipTessellator`) | Trait; used for B-rep faces in STEP |
| `viz_camera_projection_driver` | `tpt-nova-viz-camera` (`ProjectionDriver`: perspective, orthographic, fisheye) | Trait |
| `export_encoder_driver` | `tpt-nova-viz-export` (`ImageEncoder`: PNG, JPEG) | Trait |
| `export_scene_driver` | `tpt-nova-viz-export` (`SceneExporter`: OBJ, STL, glTF) | Trait |
| `measurement_render_driver`, `pointcloud_render_driver`, `volume_loader_driver`, `volume_render_driver`, `volume_transfer_driver` | — | Not implemented as drivers (see TODO.md). The behaviour exists as functions: `measurement_render_system`, `pointcloud_render_system`, `load_volume`, `render_dvr_gpu`, `TransferFunction` |

No `.nova` driver manifests or dynamic (`native-loader`) drivers are shipped yet.
