# tpt-nova-viz-measure

Precision measurement tools for [tpt-nova-viz](../../README.md): distance, angle, area, volume, radius and diameter, computed in `f64`.

## Status

Calculations, unit conversion, placement state, snapping, history and the ECS update path are implemented and unit-tested. Drawing measurements (lines, arcs, labels) is not implemented, so the crate reports values but does not render them.

## Features

**Measurement kinds**

| Kind | Points needed | Function |
|---|---|---|
| Distance | 2 | Euclidean, or approximate geodesic via `DistanceStrategy` |
| Angle | 3 (or 2 lines) | `angle_three_point`, `angle_between_lines` |
| Area | polygon (open-ended) | `polygon_area` |
| Volume | closed mesh | `triangle_mesh_volume` |
| Radius | 3 (circle through them) | `circle_radius` |
| Diameter | 3 | Derived from radius |

**Numerics**

- All calculations run in `f64`.
- Angles are returned in **radians**, in the range `0..=π`.
- `MeasurementUnit` covers millimetres, centimetres, metres, kilometres, inches and feet, plus degrees and radians for angles. `convert` returns `MeasureError` for mismatched dimensions.
- Input points must already be in metres. Convert model units first with `CadUnits::convert` from `tpt-nova-viz-cad`.

**Interaction**

- `MeasurementTool` collects points one at a time with `place`, `finish`, and `cancel`.
- `snap_to_surface` moves a point to the nearest triangle within a radius, using `closest_point_on_triangle`.

**History and output**

- `MeasurementHistory` stores entries and exports them with `export_json`.
- `format_value` and `Measurement::formatted` produce display strings at a given precision.

**ECS**

- Components: `Measurement`, `MeasurementTool`.
- Systems: `measurement_update_system` recalculates values, and `measurement_input_system` routes placement input.
- `MeasurementCalcDriver` selects the distance strategy at runtime (Euclidean or geodesic).

## Not yet implemented

- `measurement_render_system` and `measurement_render_driver` (arrows, dashed lines, labels).
- Arc rendering for angle and radius measurements.

Tracked in [TODO.md](../../TODO.md) under Phase 3.

## Installation

Not yet published to crates.io:

```toml
[dependencies]
tpt-nova-viz-measure = { git = "https://github.com/tpt-solutions/tpt-nova-viz" }
tpt-nova-viz-core = { git = "https://github.com/tpt-solutions/tpt-nova-viz" }
```

## Usage

```rust
use tpt_nova_viz_core::DVec3;
use tpt_nova_viz_measure::{
    angle_three_point, polygon_area, Measurement, MeasurementKind, MeasurementUnit,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Right angle at the origin, in radians.
    let angle = angle_three_point(DVec3::X, DVec3::ZERO, DVec3::Y)?;
    println!("angle: {angle:.4} rad");

    // Area of a closed polygon in the XY plane.
    let area = polygon_area(&[
        DVec3::ZERO,
        DVec3::X,
        DVec3::new(1.0, 1.0, 0.0),
        DVec3::Y,
    ])?;
    println!("area: {area} m²");

    // A stored measurement that can be recalculated when points move.
    let mut distance = Measurement::new(
        MeasurementKind::Distance,
        MeasurementUnit::Meters,
        vec![DVec3::ZERO, DVec3::new(3.0, 4.0, 0.0)],
    );
    distance.recalculate()?;
    println!("{}", distance.formatted(2));
    Ok(())
}
```

## Key types

| Type | Role |
|---|---|
| `Measurement` | A stored measurement: kind, unit, points, value |
| `MeasurementKind`, `MeasurementUnit` | What is measured and how it is displayed |
| `MeasurementTool` | Point-by-point placement state |
| `DistanceStrategy`, `EuclideanDistance`, `GeodesicDistance` | Distance algorithms |
| `MeasurementHistory`, `HistoryEntry` | Recorded results and JSON export |
| `MeasureError` | Error type for invalid input and conversions |

## Testing

```sh
cargo test -p tpt-nova-viz-measure
```

Unit tests cover the calculation functions, unit conversion, the tool state machine, snapping, history export, and the ECS update path. The crate's `tests/` directory is currently empty.

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
