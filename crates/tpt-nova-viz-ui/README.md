# tpt-nova-viz-ui

Desktop viewer for [tpt-nova-viz](../../README.md). The panels are drawn on the CPU with `tpt-nova-viz-gui` and `tpt-nova-viz-soft`, and the frame is shown in a `tpt-window` window through `tpt-nova-viz-window`. The volume can optionally be drawn on the GPU through Vulkan (`tpt-nova-viz-gpu`) with the `gpu` feature, which is off by default.

This crate is a spike. It shows the subsystems working together on screen. It is not published (`publish = false`).

## Running

```sh
cargo run -p tpt-nova-viz-ui --release
```

The binary is `tpt-nova-viz-viewer`. Set `TPT_VIEWER_FRAMES` to a number of frames to exit after that many, which is useful for smoke tests.

## What it shows

Four modes, chosen with the sidebar or the keys below:

- **Volume** (`V`, the default): a synthetic phantom, drawn with direct volume rendering. The **Renderer** line shows whether it is CPU or GPU.
- **Points** (`P`): a grid of coloured points.
- **Slice** (`S`): a slice of the volume, with a two-click distance measurement. Each click adds a point, and the distance in millimetres is added to the list.
- **CAD** (`C`): a CAD model (OBJ, STL, glTF, GLB, STEP, IFC) drawn over the background, orbited by dragging in the viewport and zoomed with the wheel. The CAD model is read on a worker thread.

## Controls

- **Open**: give a path on the command line, or drop a file on the window. A volume, a point cloud, a CAD model or a session file (`*.nviz.json`) opens in the matching mode.
- **Recent**: the sources opened lately, newest first, in the sidebar. The list is kept in your config folder: `%APPDATA%\tpt-nova-viz\recent.json` on Windows, or `~/.config/tpt-nova-viz/recent.json` elsewhere.
- **Window** and **Level**: the window width and centre applied to the volume's scalar range.
- **Browse...** or a typed path, then **Load**: reads a DICOM folder on a worker thread, so the window keeps responding. The status line shows progress.
- **Point size**: sprite size in pixels for the point view.
- **Transfer function**: colour and opacity control points, with **Add** and **Reset** buttons. Each point has sliders for its position and value, and an **x** button to remove it.
- **Save image as**: exports the current view at 1x to 4x the viewport size, on a worker thread.
- **Save report (PDF)**: writes a one-page PDF with the current slice, the measurement list and a title. Viewer annotations are not included yet.
- Measurements can be undone and redone (see the shortcuts).

### Keyboard shortcuts

| Keys | Action |
|---|---|
| `V`, `P`, `S`, `C` | Show the volume, the points, a slice, or the CAD model |
| `R` | Reset the CAD orbit |
| `Ctrl+S` | Save a session file next to the source (`<source>.nviz.json`) |
| `Ctrl+Z` | Undo the last measurement |
| `Ctrl+Y` or `Ctrl+Shift+Z` | Redo a measurement |
| `?` or `F1` | Show or hide the shortcut list |
| `Esc` | Close the shortcut list |

The camera is fixed in Volume, Points and Slice. In CAD mode, drag in the viewport to orbit, middle-drag to pan, and use the wheel to zoom. Selection, explode and section are not available yet.

A session file records the source, mode, window and level, point size, and the CAD orbit and pan. It does not record annotations or measurements.

## Code layout

| Module | Role |
|---|---|
| `main` | Entry point; runs the window loop |
| `app` | The viewer state machine: input, modes, the frame, and the slice and measurement wiring |
| `ui` | The panel layout, the transfer-function editor and the shortcut list (`SHORTCUTS`) |
| `scene` | The demo point grid, the phantom volume, cameras and `ViewerState` |
| `load` | DICOM series loading on a worker thread |
| `cloud` | Point cloud loading on a worker thread |
| `export` | Image export on a worker thread |
| `report` | The PDF measurement report |
| `gpu` | Optional GPU volume path, built with the `gpu` feature |

`run(frame_limit)` opens the window. `viewer_ui`, `ViewerState`, `demo_scene` and `POINT_SIZE_RANGE` are public, so the same layout can be reused.

## Testing

```sh
cargo test -p tpt-nova-viz-ui
```

Tests that use the GPU need an adapter. Set `TPT_GPU_REQUIRED=1` to make a missing adapter a failure. See the [workspace README](../../README.md#environment-variables).

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) for the full crate list.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
