# tpt-nova-viz-camera

Precision camera controls for [tpt-nova-viz](../../README.md).

## Features

- **Modes**: orbit, pan, zoom, fly and walk (`VizCamera`, `VizCameraMode`).
- **Projections**: perspective, orthographic and equidistant fisheye, through `ProjectionDriver`.
- **Precision**: camera state is `f64`. Positions are rebased relative to the eye for rendering, so the scene can sit far from the origin.
- **Constraints**: distance limits, pitch limits and optional roll (`CameraConstraints`).
- **Fit**: `viz_camera_fit_system` frames a bounding box with a margin.
- **Damping**: exponential smoothing towards goals (`damp`).
- **Systems**: `viz_camera_input_system` (applies `CameraInput`), `viz_camera_fit_system` and `viz_camera_update_system` (publishes `ViewParams`).
- **Driver**: `CameraControlDriver` runs input, fit and update in order as a registered `tpt_nova_drivers::Driver`.

## Testing

```sh
cargo test -p tpt-nova-viz-camera
```

Precision is checked in `f64` at 1000 km from the origin. There is no check on real hardware.

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
