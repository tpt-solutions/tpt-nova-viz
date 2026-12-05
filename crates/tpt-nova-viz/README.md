# tpt-nova-viz

The root facade for [tpt-nova-viz](../../README.md): a visualization domain extension for [tpt-nova](https://github.com/tpt-solutions/tpt-nova), built for precision, scale and professional-grade data representation in engineering, architecture, scientific research and industrial data analysis.

Where `tpt-nova-games` prioritizes real-time interactivity and `tpt-nova-sim` prioritizes determinism, `tpt-nova-viz` prioritizes **precision, scale, and professional-grade data representation**.

## What it provides

The facade re-exports each subsystem crate under a short module name, so an application can depend on one crate and reach everything:

| Module | Crate | Purpose |
|---|---|---|
| `core` | [`tpt-nova-viz-core`](../tpt-nova-viz-core/README.md) | Shared math, bounds, colour, view and error types (always on) |
| `pointcloud` | [`tpt-nova-viz-pointcloud`](../tpt-nova-viz-pointcloud/README.md) | Point cloud loading, octree LOD and streaming |
| `cad` | [`tpt-nova-viz-cad`](../tpt-nova-viz-cad/README.md) | CAD mesh parsing (OBJ, glTF, STL) and assembly tools |
| `measure` | [`tpt-nova-viz-measure`](../tpt-nova-viz-measure/README.md) | Distance, angle, area, volume and radius measurement |
| `annotate` | [`tpt-nova-viz-annotate`](../tpt-nova-viz-annotate/README.md) | 3D annotations, markup and layers |
| `volume` | [`tpt-nova-viz-volume`](../tpt-nova-viz-volume/README.md) | Volumetric data (raw, NRRD, DICOM) and CPU raycasting |
| `camera` | [`tpt-nova-viz-camera`](../tpt-nova-viz-camera/README.md) | Precision camera controls and projections |
| `export` | [`tpt-nova-viz-export`](../tpt-nova-viz-export/README.md) | PNG, JPEG, PDF, OBJ, STL, glTF and MP4 export |

## Feature flags

Each subsystem except `core` is behind a feature of the same name. All are enabled by default.

```toml
[dependencies]
# Only point clouds and measurement:
tpt-nova-viz = { git = "https://github.com/tpt-solutions/tpt-nova-viz", default-features = false, features = ["pointcloud", "measure"] }
```

Available features: `pointcloud`, `cad`, `measure`, `annotate`, `volume`, `camera`, `export`.

## Integration with tpt-nova

The facade connects the enabled subsystems to a `tpt-nova-ecs` world and schedule:

- `install_resources(&mut World)` inserts the default resources the enabled subsystems expect, such as `FrameTime`, `CameraInput`, `Viewport`, `MeasurementTool` and `MeasurementHistory`.
- `install_systems(&mut Schedule)` adds one stage per subsystem, in the order given by the `stages` module: `viz.input`, `viz.camera`, `viz.measure`, `viz.pointcloud`, `viz.cad`, `viz.annotate`, `viz.export`.
- Drivers are registered with `tpt-nova-drivers`. The `measurement_calc` hot-swap is exercised through its `DriverRegistry` in the tests.

## Example

`examples/pipeline.rs` is a headless example that wires the subsystems together without a window:

```sh
cargo run -p tpt-nova-viz --example pipeline
```

## Status

Early development. The integration layer and the example are in place, but several subsystems are still being implemented (see each crate's README). The facade re-exports whatever the subsystem crates currently provide, so an API that a subsystem marks as not yet implemented is absent from it too.

Planned work is tracked in [TODO.md](../../TODO.md) under Phase 8.

## Installation

Not yet published to crates.io. Depend on the git repository:

```toml
[dependencies]
tpt-nova-viz = { git = "https://github.com/tpt-solutions/tpt-nova-viz" }
```

The upstream tpt-nova crates are currently resolved as sibling path dependencies (`../tpt-nova/crates/...`), so a build also needs the `tpt-nova` repository checked out next to this one.

## Naming rule

Every workspace crate is named `tpt-nova-viz` (this facade) or starts with `tpt-nova-viz-`.

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
