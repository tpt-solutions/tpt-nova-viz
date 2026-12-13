# tpt-nova-viz

Visualization domain extension for [tpt-nova](#upstream-dependencies), by **TPT Solutions**.

Where `tpt-nova-games` prioritizes real-time interactivity and `tpt-nova-sim` prioritizes determinism, `tpt-nova-viz` prioritizes **precision, scale, and professional-grade data representation** for engineering, architecture, scientific research and industrial data analysis.

> Status: Draft v0.1. The subsystems are implemented and tested on the CPU, with a command line, an MCP server, and Python bindings. Rendering is CPU-only in the main path (`tpt-nova-viz-soft`, drawn into a `tpt-window` window). Optional Vulkan compute for volume rendering is in `tpt-nova-viz-gpu`, off by default. CAD covers mesh-level STEP and IFC, planar, cylindrical, conical, B-spline and rational B-spline B-rep faces, and marching-tetrahedra isosurfaces. Not yet implemented: general solid B-rep geometry, ECS driver manifests, and a WebGPU viewer. See [TODO.md](TODO.md) for the item-by-item status and [spec.txt](spec.txt) for the design spec.

## Crates

| Crate | Purpose |
|---|---|
| `tpt-nova-viz` | Root facade crate; feature flags per subsystem |
| `tpt-nova-viz-core` | Shared f64 bounds, frustum, colour, image, view and error types |
| `tpt-nova-viz-pointcloud` | Point cloud loading (LAS/PTS/XYZ/E57), out-of-core octree builds, and LOD streaming |
| `tpt-nova-viz-cad` | CAD parsing (OBJ, glTF/GLB, STL, mesh-level STEP and IFC, planar and curved B-rep faces), assembly tools, picking, exploded view, sections, CPU rendering |
| `tpt-nova-viz-measure` | Distance, angle, area, volume, radius and diameter measurement, with a CPU overlay |
| `tpt-nova-viz-annotate` | 3D text, arrows, callouts, clouds, layers, and text from a glyph atlas |
| `tpt-nova-viz-volume` | Volume loaders (DICOM, NRRD, raw), transfer functions, isosurfaces, CPU direct volume rendering |
| `tpt-nova-viz-camera` | Precision camera controls and projections |
| `tpt-nova-viz-export` | PNG/JPEG, tiled background export, PDF, OBJ/STL/glTF, MP4 via ffmpeg |
| `tpt-nova-viz-soft` | CPU software renderer: points, lines, triangles, glyphs and volume raycasting into an RGBA image. No GPU and no `unsafe` |
| `tpt-nova-viz-window` | Shows CPU frames in a `tpt-window` window (`present_rgba`) |
| `tpt-nova-viz-gui` | Immediate-mode widgets (label, button, slider, text field, colour, curve) drawn with `tpt-nova-viz-soft`, plus native file dialogs |
| `tpt-nova-viz-gpu` | Optional Vulkan compute path (via `ash`) for volume raycasting. Contains the workspace's only `unsafe` FFI |
| `tpt-nova-viz-ui` | Desktop viewer (`tpt-nova-viz-viewer`): volume, point and slice modes with measurement, transfer-function and report controls, drawn on the CPU. Not published |
| `tpt-nova-viz-cli` | Headless `tpt-nova-viz` command: `info`, `measure`, `convert`, `diff`, `render`, and `mcp` (an MCP server over stdio for AI agents) |
| `tpt-nova-viz-python` | Python bindings (`tpt_nova_viz`) built with maturin |
| `tpt-nova-viz-web` | Browser slice viewer: a CPU slice of a volume drawn to a canvas through wasm-bindgen, with the page in `web/`. Not WebGPU, and not browser-tested yet |

Every crate in the workspace must be named `tpt-nova-viz-*` (except the root facade).

The math types come from `glam`, the same library `tpt-nova-ecs` uses. The workspace does not depend on `tpt-math` or `tpt-nova-render`.

## Quick start

Requirements: Rust stable (see `rust-toolchain.toml`). A GPU is optional; the GPU paths skip or fail clearly without one (see `TPT_GPU_REQUIRED` below).

```sh
git clone https://github.com/tpt-solutions/tpt-nova-viz.git
cd tpt-nova-viz
cargo test --workspace
cargo run -p tpt-nova-viz --example pipeline
```

The pipeline example measures a CAD span, exports an annotation as JSON and writes a volume slice as PNG. Its core is:

```rust
use tpt_nova_ecs::World;
use tpt_nova_viz::annotate::{add_layer, create_annotation, export_json, AnnotationKind, AnnotationStyle, LineStyle};
use tpt_nova_viz::cad::{parse_obj, CadModel, CadSource, CadUnits};
use tpt_nova_viz::core::{Color, DVec3, VizResult};
use tpt_nova_viz::measure::{Measurement, MeasurementKind, MeasurementUnit};

fn main() -> VizResult<()> {
    let parts = parse_obj("v 0 0 0\nv 250 0 0\nv 0 40 0\nf 1 2 3\n", None)?;
    let model = CadModel::from_parts(CadSource::Obj { path: "bracket.obj".into() }, parts);
    let to_m = |p: DVec3| p * CadUnits::Millimeters.meters_per_unit();
    let v = &model.meshes[0].vertices;
    let m = Measurement::new(MeasurementKind::Distance, MeasurementUnit::Millimeters,
                             vec![to_m(v[0].as_dvec3()), to_m(v[1].as_dvec3())]);
    println!("span = {}", m.formatted(2));

    let mut world = World::new();
    let layer = add_layer(&mut world, "review");
    create_annotation(&mut world, layer,
        AnnotationKind::Callout { target: to_m(v[1].as_dvec3()), line_style: LineStyle::Dashed },
        to_m(v[0].as_dvec3()), "span", AnnotationStyle { color: Color::rgb(1.0, 0.2, 0.2), ..Default::default() })
        .expect("layer is unlocked");
    println!("{}", export_json(&world).expect("serialisable"));
    Ok(())
}
```

More runnable examples live in `crates/tpt-nova-viz/examples/` (`measure_part`, `pts_lod`, `dicom_window_level`, `annotated_report`), and sample files in `samples/` (regenerate with `cargo run -p tpt-nova-viz --example make_samples`).

Command line: `cargo run -p tpt-nova-viz-cli -- info samples/bracket.obj`, or `-- measure samples/bracket.obj volume --units mm`. `cargo run -p tpt-nova-viz-cli -- mcp` starts the MCP server.

Python: build the wheel with `maturin build` in `crates/tpt-nova-viz-python`, then `pip install` it.

A viewer project template is in `templates/viewer-app/`.

Enable the pre-commit hook once per clone with `git config core.hooksPath .githooks`.

### Environment variables

- `TPT_GPU_REQUIRED=1`: a missing GPU adapter fails the GPU tests instead of printing `SKIPPED`.

## Guides

- [Getting started](docs/getting-started.md): a 60-second tour, the formats each tool reads, and troubleshooting.
- [Cookbook](docs/cookbook.md): recipes for the command line, Python, MCP and the viewer.
- [Extending](docs/extending.md): the extension points, and which ones are plug-ins.
- [Ideas](docs/ideas.md): the ideas evaluated, with a verdict for each.
- [Templates](templates/README.md): starting points for a report tool, a batch job, a Python script and a web page.

## Upstream dependencies

`tpt-nova` (core runtime) is the only upstream dependency. It is a git dependency pinned to commit `2ff71ab` in the workspace `Cargo.toml`, so a fresh clone builds without any sibling checkout. Source: <https://github.com/tpt-solutions/tpt-nova>.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

### Dependency policy (differs from spec.txt)

`spec.txt` v0.1 states "MIT only", and that rule still applies to dependencies. Apache-2.0-only dependencies are banned. A dual `MIT OR Apache-2.0` crate is accepted through its MIT option.

- **Allowed:** MIT, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0
- **Banned:** Apache-2.0 on its own, GPL, AGPL, LGPL, MPL, SSPL
- Video encoding: no linked ffmpeg bindings; MP4 export shells out to an external `ffmpeg` binary.

Enforced with `cargo-deny`.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
