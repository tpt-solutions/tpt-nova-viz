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

`render_measurement` draws each visible measurement into an RGBA image: distance as an open polyline, angles as two legs with an arc at the vertex, radius and diameter as the circle through their three points, and area as a closed outline. Volumes draw nothing. Text labels are not drawn.

## Not yet implemented

- Text labels (needs a font).
- The `measurement_render_driver` as a registered driver.

Tracked in [TODO.md](../../TODO.md) under Phase 3.

## Testing

```sh
cargo test -p tpt-nova-viz-measure
```

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
