# tpt-nova-viz-cad

CAD mesh parsing and assembly tools for [tpt-nova-viz](../../README.md).

## Formats

- **OBJ** with MTL materials (`parse_obj`, `parse_mtl`).
- **STL**, binary and ASCII (`parse_stl`).
- **glTF 2.0** and **GLB**, with node hierarchy, PBR materials and base64 data URIs (`parse_gltf`).
- **STEP** (ISO 10303-21), mesh level (`parse_step`). Reads `TRIANGULATED_FACE` and `TRIANGULATED_SURFACE_SET` entities. Units come from `SI_UNIT` (millimetre, centimetre or metre); a file with no `SI_UNIT` is taken as millimetres. B-rep files return `Unsupported`.
- **IFC4**, mesh level (`parse_ifc`). Reads `IfcTriangulatedFaceSet` and applies `IfcLocalPlacement` chains. Extrusions, swept solids, B-rep and mapped items are not read; they are counted in the `skipped_representations` metadata property.

## Assembly and interaction

- Node hierarchy (`CadNode`, `CadModel::root_nodes`), part picking (`pick`), isolation (`CadSelection`), exploded views (`explode_offsets`, `cad_explode_system`), and section clipping (`SectionPlane`, `clip_model`, `plane_segments`).
- Async parsing through the ECS: `request_cad_load` and `cad_parse_system`.
- Format dispatch through `CadParserRegistry`, where each format is a `CadParser`.

## Rendering

`render_model` is a CPU software renderer: z-buffered, flat-shaded triangles with the Phong or PBR model from `material_model`. It has no textures, shadows or anti-aliasing. Triangles with a vertex at or behind the eye are skipped rather than clipped, so keep the camera outside the model. There is no GPU path.

## Not yet implemented

- B-rep STEP and IFC geometry (extrusions, swept solids, faceted B-rep). Tessellation of B-rep is a v0.2 item.
- GPU rendering (`cad_render_system`) and the `cad_tessellation_driver`.

Tracked in [TODO.md](../../TODO.md) under Phase 2.

## Testing

```sh
cargo test -p tpt-nova-viz-cad
```

Golden fixtures are in `tests/fixtures/`: `cube.obj`, `plate.gltf` and `cube_tessellated.stp`.

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
