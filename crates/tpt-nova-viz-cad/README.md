# tpt-nova-viz-cad

CAD mesh parsing and assembly tools for [tpt-nova-viz](../../README.md): load OBJ, STL and glTF/GLB models, then pick, isolate, explode and section them.

## Status

Parsing and assembly logic are implemented and tested (15 unit tests and 10 integration tests passing). The crate does not draw to a GPU. It produces CPU-side mesh and material data for a renderer to consume.

## Features

**Formats**

| Format | Support |
|---|---|
| OBJ (with MTL) | `parse_obj`; materials from `mtllib` through `parse_mtl` |
| STL | Binary and ASCII, through `parse_stl` |
| glTF 2.0 | `.gltf` and `.glb`: triangle primitives, node hierarchy and PBR materials, through `parse_gltf` |
| STEP, IFC, B-rep | Not implemented. These return `Unsupported`. |

**Loading**

- `load_cad(path)` picks a parser from the file extension through `CadParserRegistry`.
- `parse_async(path)` parses on a background thread and returns a channel.
- ECS integration: `request_cad_load` queues a load for an entity, and `cad_parse_system` attaches the result when it arrives. Failures are recorded in `CadFailure`.

**Assembly and inspection**

- **Hierarchy**: a `CadNode` tree with parts and sub-assemblies (`CadParts`, `root_nodes`, `mesh_owners`).
- **Picking**: `pick(model, origin, dir)` returns the nearest hit as a `PickHit`.
- **Selection and isolation**: `CadSelection` with `select`, `clear`, `isolate`, `show_all` and per-node visibility. `cad_select_system` runs the ECS side.
- **Exploded views**: `explode_offsets` computes per-part offsets. `ExplodeAnimation` eases towards a target factor, and `cad_explode_system` drives it.
- **Section clipping**: `SectionPlane` with `clip_model`, `clip_triangle` and `plane_segments` for cross-section outlines.
- **Metadata**: author, creation time, `CadUnits` (mm, cm, m, in, ft) and free-form properties. `CadUnits::convert` converts values between units.

**Materials**

- `material_model(name)` returns a CPU shading model: `PhongModel` or `PbrModel`, both behind the `MaterialModel` trait.

## Not yet implemented

- STEP and IFC parsers, and B-rep tessellation.
- A GPU render system (`cad_render_system`) and PBR drawing.
- The planned hot-swappable drivers (`cad_parser_driver`, `cad_material_driver`, `cad_tessellation_driver`). Parsers are registered in code with `CadParserRegistry::register`.

Tracked in [TODO.md](../../TODO.md) under Phase 2.

## Installation

Not yet published to crates.io:

```toml
[dependencies]
tpt-nova-viz-cad = { git = "https://github.com/tpt-solutions/tpt-nova-viz" }
```

## Usage

Load a model and report its size:

```rust
use std::path::Path;
use tpt_nova_viz_cad::load_cad;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let model = load_cad(Path::new("assets/bracket.obj"))?;
    println!("{} triangles", model.triangle_count());
    Ok(())
}
```

Convert units when a model's native unit differs from the scene:

```rust
use tpt_nova_viz_cad::CadUnits;

let metres = CadUnits::Millimeters.convert(250.0, CadUnits::Meters);
```

Parse OBJ text that is already in memory. With no `mtllib` lookup, `base_dir` is `None`:

```rust
use tpt_nova_viz_cad::parse_obj;

let parts = parse_obj("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n", None)?;
```

## Key types

| Type | Role |
|---|---|
| `CadModel` | A loaded model: source, parts, materials, metadata, bounds |
| `CadSource` | Where the model came from (STEP, IFC, OBJ, glTF, STL) |
| `CadMesh`, `CadMaterial`, `CadNode` | Geometry, appearance and hierarchy |
| `CadMetadata`, `CadUnits` | Descriptive data and unit system |
| `CadParser`, `CadParserRegistry` | Extension-based format dispatch |
| `CadSelection`, `PickHit` | Selection state and ray-pick results |
| `SectionPlane` | Clipping plane |
| `CadExplode`, `ExplodeAnimation` | Exploded-view state |

## Testing

```sh
cargo test -p tpt-nova-viz-cad
```

Integration tests in `tests/cad.rs` load `tests/fixtures/cube.obj` (with `cube.mtl`) and `plate.gltf`. They cover golden OBJ output, GLB round-trips, STL binary and ASCII loading, picking, sections, explode and isolation, and async attachment.

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
