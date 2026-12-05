# tpt-nova-viz-core

Shared math, bounds, colour, view and error types for the [tpt-nova-viz](../../README.md) workspace.

Every other `tpt-nova-viz-*` crate depends on this one. Its only runtime dependency is [`glam`](https://crates.io/crates/glam), so it can be used on its own for precision-sensitive geometry.

## Why it exists

Engineering and scientific scenes often span kilometres but need millimetre accuracy. This crate stores world-space positions in `f64` and produces `f32` values only relative to a camera origin, which is what the GPU receives. [`rebase`](#precision-model) and [`widen`](#precision-model) handle the conversion in each direction.

## Status

Implemented and unit-tested (5 tests passing). The API is pre-1.0 and may change.

## Features

- **Math re-exports** from `glam`: `DVec2`, `DVec3`, `DVec4`, `DMat3`, `DMat4`, `DQuat`, `Vec2`, `Vec3`, `Vec4`, `Mat3`, `Mat4`, `Quat`, `UVec3`.
- **`Aabb`**: double-precision axis-aligned bounding box.
  - Construction and growth: `from_points`, `include`, `union`.
  - Queries: `center`, `size`, `diagonal`, `contains`, `intersects`, `corners`.
  - Subdivision: `octant`, used by the point cloud octree.
- **`Frustum`**: six-plane view frustum built from a view-projection matrix (`from_view_proj`). It supports point tests (`contains_point`) and box tests (`intersects_aabb`) for culling.
- **`Color`**: RGBA colour with `from_rgb8`, `lerp` and `to_rgba8`.
- **`RgbaImage`**: an RGBA8 pixel buffer with `new`, `get`, `set` and `blit`. The export pipeline uses it for tiles.
- **`ViewParams`**: per-frame eye position, view-projection matrix, field of view and viewport height. Systems pass it between each other.
- **`FrameTime`**: per-frame timing data.
- **`rebase` / `widen`**: conversion between `f64` world space and `f32` camera-relative space.
- **`VizError` / `VizResult`**: the error type shared across the workspace. It implements `std::error::Error` and converts from `std::io::Error`.

## Installation

Not yet published to crates.io. Depend on the git repository:

```toml
[dependencies]
tpt-nova-viz-core = { git = "https://github.com/tpt-solutions/tpt-nova-viz" }
```

## Usage

```rust
use tpt_nova_viz_core::{rebase, Aabb, Color, DVec3};

fn main() {
    // Bounds of a scene in world space (metres).
    let bounds = Aabb::from_points([
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(10.0, 5.0, 2.0),
    ]);
    let origin = bounds.center();

    // A point far from the origin keeps its precision when rebased.
    let point = DVec3::new(1_000_000.25, 2_000_000.5, 3.0);
    let local = rebase(point, origin); // f32, relative to the scene centre

    let red = Color::from_rgb8(255, 0, 0);
    let rgba = red.to_rgba8();
    println!("{local:?} {rgba:?}");
}
```

## Precision model

| Quantity | Type | Notes |
|---|---|---|
| World positions, bounds | `f64` (`DVec3`, `Aabb`) | Keeps sub-millimetre accuracy over large extents. |
| Camera-relative render positions | `f32` (`Vec3`) | Produced by `rebase(point, origin)`. |
| CPU matrices | `DMat4` | Used for culling and camera maths. |
| GPU matrices | `Mat4` | `widen` lifts an `f32` matrix to `f64`. |

## Testing

```sh
cargo test -p tpt-nova-viz-core
```

## Part of tpt-nova-viz

| Crate | Purpose |
|---|---|
| `tpt-nova-viz-core` | Shared types (this crate) |
| `tpt-nova-viz-pointcloud` | Point cloud loading, octree LOD and streaming |
| `tpt-nova-viz-cad` | CAD mesh parsing and assembly tools |
| `tpt-nova-viz-measure` | Distance, angle, area, volume measurement |
| `tpt-nova-viz-annotate` | 3D annotations and layers |
| `tpt-nova-viz-volume` | Volumetric data and CPU raycasting |
| `tpt-nova-viz-camera` | Precision camera controls |
| `tpt-nova-viz-export` | Image, PDF, scene and video export |
| `tpt-nova-viz` | Root facade |

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
