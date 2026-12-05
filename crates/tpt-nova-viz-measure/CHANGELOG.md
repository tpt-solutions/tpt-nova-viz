# Changelog

All notable changes to `tpt-nova-viz-measure` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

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

### Not yet included
- Rendering of measurements (`measurement_render_system`, `measurement_render_driver`).
- Arc rendering for angle and radius measurements.
