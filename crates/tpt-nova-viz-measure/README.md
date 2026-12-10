# tpt-nova-viz-measure

Precision measurement tools for [tpt-nova-viz](../../README.md). All calculations run in `f64`.

## What it measures

- **Distance**, Euclidean, or approximate geodesic over a surface (`MeasurementCalcDriver` swaps between them).
- **Angles**: three-point and between two lines.
- **Area** of a polygon and **volume** of a closed triangle mesh.
- **Radius** and **diameter** of the circle through three points.

Input points must be in metres. Convert model units with `CadUnits::convert` first. `MeasurementUnit` converts between metric and imperial units and checks that the unit matches the kind of measurement.

## Interaction

- `MeasurementTool` places points, finishes or cancels a measurement.
- `snap_to_surface` snaps a point to the nearest triangle of a surface.
- `measurement_input_system` takes a resolved world point. Mapping a mouse or touch to a world point is up to the host.
- `MeasurementHistory` records measurements and exports them to JSON.

## Overlay

`render_measurement` draws each visible measurement into an RGBA image: distance as an open polyline, angles as two legs with an arc at the vertex (`angle_arc`), radius and diameter as the circle through their three points (`circle_through`), and area as a closed outline. Volumes draw nothing.

`render_measurement_label` draws the value as text above the measurement (`label_anchor`), rasterised with the bundled font from `tpt-nova-viz-annotate` and cached between frames. Pass occluders to hide a label whose anchor is behind solid geometry. `measurement_render_system` runs the whole overlay over a world. It is a CPU overlay, so it is drawn after the frame and is not hidden by geometry unless occluders are given.

## Not yet implemented

- Depth-tested line overlays. Lines are drawn with the CPU rasteriser and ignore depth.
- The `measurement_render_driver` as a registered `Driver`.

Tracked in [TODO.md](../../TODO.md) under Phase 3.

## Usage

Points are in metres. The unit on a `Measurement` only changes how the value is formatted:

```rust
use tpt_nova_viz_core::DVec3;
use tpt_nova_viz_measure::{Measurement, MeasurementKind, MeasurementUnit};

let a = DVec3::new(0.0, 0.0, 0.0);
let b = DVec3::new(0.25, 0.0, 0.0); // 0.25 m

let span = Measurement::new(
    MeasurementKind::Distance,
    MeasurementUnit::Millimeters,
    vec![a, b],
);
assert_eq!(span.formatted(1), "250.0 mm");
```

For a model in other units, convert the points first, for example with `tpt_nova_viz_cad::CadUnits::convert`. `MeasurementHistory` keeps a list of measurements and writes them to JSON.

## Testing

```sh
cargo test -p tpt-nova-viz-measure
```

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
