# Changelog

All notable changes to `tpt-nova-viz-cad` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

## [0.1.0](https://github.com/tpt-solutions/tpt-nova-viz/releases/tag/tpt-nova-viz-cad-v0.1.0) - 2026-12-09

### Other

- Use compat projections in cad crate
- Add assembly diff, measurement history, PDF images and sample data
- Commit in-progress GPU, CAD and annotation work; add review follow-up tasks
- Update READMEs and changelogs to the current GPU, streaming and viewer state
- Wire annotate, CAD, pointcloud, and measure to GPU render systems
- Take PBR metallic and roughness from each triangle's material
- Read STEP colours from styled items onto tessellated faces
- Shade GPU points and meshes with the PBR model
- Add GPU render crate, LAZ and E57 loaders, and volume isosurfaces
- Add tpt-nova-viz workspace crates, schemas, and project config

### Added
- `CadModel`, `CadMesh`, `CadMaterial`, `CadNode`, `CadParts`, `CadMetadata`, `CadSource`
  and `CadUnits` (millimetres, centimetres, metres, inches, feet) with unit conversion.
- OBJ parser with MTL support (`parse_obj`, `parse_mtl`).
- Binary and ASCII STL parser (`parse_stl`).
- glTF 2.0 and GLB parser for triangle primitives, node hierarchy and PBR materials
  (`parse_gltf`, `base64_decode`).
- Mesh-level STEP reader (`parse_step`) for `TRIANGULATED_FACE` and
  `TRIANGULATED_SURFACE_SET`, with units from `SI_UNIT` and colours from styled items.
- Mesh-level IFC4 reader (`parse_ifc`) for `IfcTriangulatedFaceSet`, applying
  `IfcLocalPlacement` chains. Unread representations are counted in `skipped_representations`.
- B-rep tessellation of STEP faces (`brep_faces`) on planar, cylindrical and conical surfaces,
  with the `CadTessellationDriver` trait and the default `EarClipTessellator`. Faces that are
  not tessellated are counted in `skipped_faces`.
- `CadParser` trait and `CadParserRegistry`, which dispatches on file extension (`load_cad`).
- Background parsing: `parse_async`, `request_cad_load` and `cad_parse_system`, with failures
  recorded in `CadFailure`.
- Picking (`pick`) returning the nearest `PickHit`.
- Selection and isolation through `CadSelection` and `cad_select_system`.
- Exploded views: `explode_offsets`, `ExplodeAnimation` and `cad_explode_system`.
- Section clipping: `SectionPlane`, `clip_model`, `clip_triangle` and `plane_segments`.
- CPU material models `PhongModel` and `PbrModel` behind the `MaterialModel` trait
  (`material_model`).
- GPU scene building (feature `render`): `cad_scene`, `cad_world_scene` and
  `cad_render_system`, with Lambert or PBR shading. Each triangle's metallic and roughness
  come from its material.

### Not yet included
- B-rep geometry beyond planar, cylindrical and conical faces: spheres, B-splines, faces with
  holes on curved surfaces, and solid (`MANIFOLD_SOLID_BREP`) bodies.
- Textures on CAD materials.
- The `cad_tessellation_driver` as a registered `tpt_nova_drivers::Driver`.
