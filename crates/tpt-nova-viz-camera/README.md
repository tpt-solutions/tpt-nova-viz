# tpt-nova-viz-camera

Precision camera controls for [tpt-nova-viz](../../README.md): orbit, pan, zoom, fly and walk, with perspective, orthographic and fisheye projections, zoom-to-fit, constraints and damping.

Every camera calculation is done in `f64`. The eye position and view matrices are computed in double precision, and the renderer receives positions relative to the eye. This keeps sub-millimetre control on scenes that span kilometres.

## Status

Implemented and tested (10 unit tests passing). The crate computes camera state and view-projection matrices. It does not read input devices: the caller maps mouse, keyboard and touch events to `CameraInput`.

## Features

**Camera modes**

- `VizCamera` holds the state: target, distance, yaw, pitch, roll, near and far planes, field of view, and orthographic scale.
- `VizCameraMode` selects the control scheme: **orbit** (the default, around `target` at `distance`), **fly** and **walk**.
- Angles are in radians. The world is Y-up.

**Motion**

- `orbit(d_yaw, d_pitch)`, `pan(dx, dy)` and `zoom(factor)` for orbit control.
- `fly(forward, right, up)` for free flight, and `walk(forward, right)` for ground-level movement.
- `eye`, `forward`, `basis` and `offset_dir` describe the current pose.

**Projections**

Selected through the `ProjectionDriver` trait:

- `PerspectiveProjection`
- `OrthographicProjection`
- `FisheyeProjection`

`view_proj(aspect)` returns the combined matrix for the current projection.

**Framing and constraints**

- `fit_distance(bounds, fov_y, margin)` returns the distance that frames an `Aabb`. `CameraFitRequest` asks the fit system to do this for the active camera.
- `CameraConstraints` limits distance, pitch and roll. `apply_constraints` enforces them.
- `damp(current, goal, lambda, dt)` gives frame-rate-independent smoothing towards a goal.

**ECS systems**

- `viz_camera_input_system` applies `CameraInput` to the active camera.
- `viz_camera_fit_system` handles `CameraFitRequest`.
- `viz_camera_update_system` publishes `ViewParams` for the frame, which the point cloud and other renderers use for culling and LOD.

## Not yet implemented

- Input device mapping. Callers translate events into `CameraInput`.
- Occlusion-aware framing.

Tracked in [TODO.md](../../TODO.md) under Phase 6.

## Installation

Not yet published to crates.io:

```toml
[dependencies]
tpt-nova-viz-camera = { git = "https://github.com/tpt-solutions/tpt-nova-viz" }
tpt-nova-viz-core = { git = "https://github.com/tpt-solutions/tpt-nova-viz" }
```

## Usage

Frame a bounding box and read the matrix for a 16:9 viewport:

```rust
use tpt_nova_viz_camera::{fit_distance, VizCamera};
use tpt_nova_viz_core::{Aabb, DVec3};

fn main() {
    let bounds = Aabb::from_points([DVec3::new(-5.0, 0.0, -5.0), DVec3::new(5.0, 3.0, 5.0)]);

    let mut camera = VizCamera::default();
    camera.target = bounds.center();
    camera.distance = fit_distance(&bounds, camera.fov, 1.1);

    camera.orbit(0.1, -0.05);
    let view_proj = camera.view_proj(16.0 / 9.0);
    println!("{view_proj:?}");
}
```

## Key types

| Type | Role |
|---|---|
| `VizCamera`, `VizCameraMode` | Camera state and control mode |
| `CameraConstraints` | Distance, pitch and roll limits |
| `ProjectionDriver`, `PerspectiveProjection`, `OrthographicProjection`, `FisheyeProjection` | Projection models |
| `CameraInput`, `CameraFitRequest` | Per-frame input and framing requests |
| `Viewport`, `ActiveVizCamera` | Resources: viewport size and the camera in use |

## Testing

```sh
cargo test -p tpt-nova-viz-camera
```

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
