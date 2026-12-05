# Changelog

All notable changes to `tpt-nova-viz-volume` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

### Added
- `VolumeData`, `VolumeDataSource`, `VolumeFormat`, `TransferFunction` and
  `TransferControlPoint` components.
- Raw loader (`load_raw`, `parse_raw_format`) and a unified `load_volume` entry point.
- NRRD loader (`load_nrrd`, `parse_nrrd`).
- DICOM slice loader (`load_dicom_slices`, `DicomInfo`).
- Window and level adjustment (`window_level`) and transfer-function curves (`Curve`).
- Multi-slice extraction along `Axis` (`render_slice`).
- Clipping planes (`ClipPlane`).
- CPU reference direct volume renderer (`render_dvr`, `render_dvr_region`) with
  `RayCamera` and `RenderOptions`.
- `VolumeGenerator` trait for procedural volumes.

### Not yet included
- GPU 3D-texture upload and a GPU raycasting path.
- Marching-cubes isosurface extraction.
- Interactive transfer-function editor.
