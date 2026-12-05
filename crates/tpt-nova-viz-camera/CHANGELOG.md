# Changelog

All notable changes to `tpt-nova-viz-camera` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

### Added
- `VizCamera` and `VizCameraMode` (orbit, fly, walk) with `f64` state. Angles are radians
  and the world is Y-up.
- Orbit, pan, zoom, fly and walk operations, and `view_proj` for a given aspect ratio.
- Projections through the `ProjectionDriver` trait: `PerspectiveProjection`,
  `OrthographicProjection` and `FisheyeProjection`.
- `CameraConstraints` for distance, pitch and roll limits (`apply_constraints`).
- Zoom-to-fit with `fit_distance` and `CameraFitRequest`.
- Smooth damping with `damp`.
- ECS systems: `viz_camera_input_system`, `viz_camera_fit_system` and
  `viz_camera_update_system`, with `CameraInput`, `Viewport` and `ActiveVizCamera` resources.
