# tpt-nova-viz-ui

Desktop viewer for [tpt-nova-viz](../../README.md). A wgpu viewport is drawn inside an egui window, so the scene is rendered and shown on one GPU device.

This crate is a spike. It shows the subsystems working together on screen. It is not published (`publish = false`).

## Running

```sh
cargo run -p tpt-nova-viz-ui --release
```

The binary is `tpt-nova-viz-viewer`. Set `TPT_VIEWER_FRAMES` to a number of frames to exit after that many, which is useful for smoke tests.

Windowing uses winit with X11 and Wayland enabled, through egui-winit.

## What it shows

Two views, chosen with **Show**:

- **Volume** (the default): a synthetic phantom, direct volume rendered on the GPU with `tpt-nova-viz-render`. The volume is 64 voxels on a side.
- **Points**: a grid of coloured points, drawn as round sprites.

## Controls

- **Window** and **Level**: the window width and centre applied to the volume's scalar range.
- **DICOM folder**: type a path and press **Load**. The series is read on a worker thread, so the window keeps responding. The GPU upload happens on the frame thread when the read finishes. The status line shows progress.
- **Point size**: sprite size in pixels for the point view.
- **Transfer function**: colour and opacity control points, with **Add** and **Reset** buttons. Each point has sliders for its position and value, and an **x** button to remove it.
- **Save image as**: exports the current view at 1x to 4x the viewport size, on a worker thread with its own GPU renderer. The large export does not stall the window.

The camera is fixed. There is no mouse orbit or zoom yet.

## Code layout

| Module | Role |
|---|---|
| `app` | Window, winit events, the wgpu surface and one egui frame per redraw |
| `ui` | The egui layout and the transfer-function editor |
| `scene` | The demo point grid, the phantom volume, cameras and `ViewerState` |
| `load` | DICOM series loading on a worker thread (`PendingLoad`) |
| `export` | Image export on a worker thread (`start_export`) |

`run(frame_limit)` opens the window. `viewer_ui`, `ViewerState`, `demo_scene`, `camera` and `POINT_SIZE_RANGE` are public, so the same layout can be reused.

## Testing

```sh
cargo test -p tpt-nova-viz-ui
```

Tests that render need a GPU adapter. See `tpt-nova-viz-render` for how missing adapters are reported.

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) for the full crate list.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
