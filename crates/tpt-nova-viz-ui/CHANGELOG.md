# Changelog

All notable changes to `tpt-nova-viz-ui` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

This crate is not published (`publish = false`), so its versions are for the workspace only.

## [Unreleased]

### Added
- Desktop viewer `tpt-nova-viz-viewer`: a wgpu viewport drawn inside an egui window, with
  `run(frame_limit)` as the entry point. `TPT_VIEWER_FRAMES` exits after a set number of frames.
- Viewport rendered by `tpt-nova-viz-render` on the same device that draws the egui panels.
- Volume view of a synthetic phantom, with window and level controls.
- Points view of a demo point grid, with a point-size control.
- Transfer-function editor for colour and opacity control points, with add, edit, remove and
  reset.
- DICOM folder loading from a path, read on a worker thread (`PendingLoad`), with a status line.
- Image export at 1x to 4x the viewport size, rendered on a worker thread with its own GPU
  renderer (`start_export`).
- X11 and Wayland windowing through egui-winit.
- Public `viewer_ui`, `ViewerState`, `demo_scene`, `camera` and `POINT_SIZE_RANGE`.

### Not yet included
- Mouse orbit, pan or zoom. The camera is fixed.
- Opening files other than DICOM folders from the window.
- Picking, measurement and annotation from the viewport.
