# Changelog

All notable changes to `tpt-nova-viz-export` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

## [0.1.0](https://github.com/tpt-solutions/tpt-nova-viz/releases/tag/tpt-nova-viz-export-v0.1.0) - 2026-12-09

### Other

- Use compat projections in export, render, ui and example code
- Add assembly diff, measurement history, PDF images and sample data
- Update READMEs and changelogs to the current GPU, streaming and viewer state
- Wire annotate, CAD, pointcloud, and measure to GPU render systems
- Add an ECS system that writes a requested GPU frame
- Make missing GPU adapters visible in GPU tests
- Add GPU volume rendering, point sprites, measurement arcs and TF editing
- Add tpt-nova-viz workspace crates, schemas, and project config

### Added
- PNG and JPEG encoding through the `ImageEncoder` trait (`encode_png`, `encode_jpeg`,
  `write_image`).
- Background export jobs: `ExportJob`, `ExportJobs`, `ExportHandle`, `ExportControl`,
  `ExportSettings`, `ExportFormat` and `ExportStatus`, with `spawn_export`, progress
  reporting, cancellation and `export_progress_system`.
- Vector PDF writer (`write_pdf`, `PdfPage`, `PdfText`, `PdfLine`, `PageSize`).
- Scene export to OBJ, binary STL and glTF (`write_obj`, `write_stl_binary`, `write_gltf`,
  `SceneExporter`).
- MP4 encoding through an external `ffmpeg` process (`encode_mp4`, `ffmpeg_args`). No ffmpeg
  library is linked. If `ffmpeg` is missing, the call returns `VizError::MissingTool`.
- GPU frame capture (`export_gpu_frame`) that renders a scene through `tpt-nova-viz-render`
  and writes it to a file, with the format taken from the extension.
- `export_capture_system` (with `CaptureRequest` and `CaptureResult`) and
  `capture_target_system`, which writes the frame already drawn into a render target.

### Not yet included
- Tiling one GPU frame larger than the render target.
- The `export_encoder_driver` and `export_scene_driver` as registered drivers.
