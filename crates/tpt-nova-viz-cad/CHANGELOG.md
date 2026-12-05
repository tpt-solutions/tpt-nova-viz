# Changelog

All notable changes to `tpt-nova-viz-cad` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

### Added
- `CadModel`, `CadMesh`, `CadMaterial`, `CadNode`, `CadParts`, `CadMetadata`, `CadSource`
  and `CadUnits` (millimetres, centimetres, metres, inches, feet) with unit conversion.
- OBJ parser with MTL support (`parse_obj`, `parse_mtl`).
- Binary and ASCII STL parser (`parse_stl`).
- glTF 2.0 and GLB parser for triangle primitives, node hierarchy and PBR materials
  (`parse_gltf`, `base64_decode`).
- `CadParser` trait and `CadParserRegistry`, which dispatches on file extension (`load_cad`).
- Background parsing: `parse_async`, `request_cad_load` and `cad_parse_system`, with failures
  recorded in `CadFailure`.
- Picking (`pick`) returning the nearest `PickHit`.
- Selection and isolation through `CadSelection` and `cad_select_system`.
- Exploded views: `explode_offsets`, `ExplodeAnimation` and `cad_explode_system`.
- Section clipping: `SectionPlane`, `clip_model`, `clip_triangle` and `plane_segments`.
- CPU material models `PhongModel` and `PbrModel` behind the `MaterialModel` trait
  (`material_model`).

### Not yet included
- STEP and IFC parsers, and B-rep tessellation.
- GPU render system (`cad_render_system`).
