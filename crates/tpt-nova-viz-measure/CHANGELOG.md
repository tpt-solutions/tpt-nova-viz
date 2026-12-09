# Changelog

All notable changes to `tpt-nova-viz-measure` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

## [0.1.0](https://github.com/tpt-solutions/tpt-nova-viz/releases/tag/tpt-nova-viz-measure-v0.1.0) - 2026-12-09

### Other

- Use compat projections in measure crate
- Add assembly diff, measurement history, PDF images and sample data
- Update READMEs and changelogs to the current GPU, streaming and viewer state
- Wire annotate, CAD, pointcloud, and measure to GPU render systems
- Cache rasterised label text for measurement values
- Draw measurement values as text above their span
- Add GPU volume rendering, point sprites, measurement arcs and TF editing
- Add GPU render crate, LAZ and E57 loaders, and volume isosurfaces
- Add tpt-nova-viz workspace crates, schemas, and project config

### Added
- `Measurement`, `MeasurementKind` (distance, angle, area, volume, radius, diameter),
  `MeasurementUnit` and `MeasurementTool`.
- Distance calculation: Euclidean and approximate geodesic (`DistanceStrategy`,
  `EuclideanDistance`, `GeodesicDistance`).
- Angle calculation: three-point (`angle_three_point`, radians) and two-line
  (`angle_between_lines`).
- Polygon area (`polygon_area`) and closed-mesh volume (`triangle_mesh_volume`).
- Radius and diameter from three points (`circle_radius`).
- Unit conversion through `MeasurementUnit::convert`, with `MeasureError` for mismatched
  dimensions.
- Point placement state machine on `MeasurementTool` (`place`, `finish`, `cancel`).
- Snap-to-surface (`snap_to_surface`, `closest_point_on_triangle`).
- Measurement history with JSON export (`MeasurementHistory`).
- ECS integration: `measurement_update_system`, `measurement_input_system`, and the
  `MeasurementCalcDriver` hot-swap between distance strategies.
- CPU overlay (`render_measurement`): polylines for distance, area and angle legs, an arc at the
  vertex of an angle (`angle_arc`), and the circle through three points for radius and diameter
  (`circle_through`).
- Value labels (`render_measurement_label`, `label_anchor`), rasterised once and cached, with
  optional occlusion so a label behind solid geometry is skipped.
- `measurement_render_system`, which draws every visible measurement in a world.

### Not yet included
- Depth-tested line overlays. Lines are drawn on the CPU and ignore depth.
- The `measurement_render_driver` as a registered `tpt_nova_drivers::Driver`.
