# Drivers

Hot-swappable behaviour for tpt-nova-viz. Only one component is registered as a real `tpt_nova_drivers::Driver`: `measurement_calc_driver`, which is loaded through `DriverRegistry` and tested for hot-swap in `crates/tpt-nova-viz/tests/hot_swap.rs`.

The other entries are trait-based strategies inside each crate. They can be selected in code, but they are not registered as `Driver`s and have no `.nova` manifest yet.

| Driver | Where | How it is implemented |
|---|---|---|
| `measurement_calc_driver` | `tpt-nova-viz-measure` (`MeasurementCalcDriver`: Euclidean, geodesic) | `tpt_nova_drivers::Driver`, hot-swap tested |
| `cad_parser_driver` | `tpt-nova-viz-cad` (`CadParser`, `CadParserRegistry`: OBJ, STL, glTF) | Trait and registry |
| `cad_material_driver` | `tpt-nova-viz-cad` (`MaterialModel`: Phong, PBR) | Trait; CPU only |
| `pointcloud_loader_driver` | `tpt-nova-viz-pointcloud` (`PointLoader`: LAS, PTS, XYZ) | Trait |
| `annotation_layout_driver` | `tpt-nova-viz-annotate` (`AnnotationLayoutDriver`: word wrap) | Trait |
| `viz_camera_projection_driver` | `tpt-nova-viz-camera` (`ProjectionDriver`: perspective, orthographic, fisheye) | Trait |
| `export_encoder_driver` | `tpt-nova-viz-export` (`ImageEncoder`: PNG, JPEG) | Trait |
| `export_scene_driver` | `tpt-nova-viz-export` (`SceneExporter`: OBJ, STL, glTF) | Trait |
| `pointcloud_lod_driver`, `pointcloud_render_driver`, `cad_tessellation_driver`, `measurement_render_driver`, `annotation_render_driver`, `volume_loader_driver`, `volume_render_driver`, `volume_transfer_driver`, `viz_camera_control_driver` | — | Not implemented (see TODO.md) |

No `.nova` driver manifests or dynamic (`native-loader`) drivers are shipped yet.
