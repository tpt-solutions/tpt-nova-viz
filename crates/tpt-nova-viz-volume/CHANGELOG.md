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
- DICOM slice loader (`load_dicom_slices`, `DicomInfo`) with RLE-compressed frames, and
  `load_dicom_dir` for a folder. Slices are stacked by position along the slice normal.
- Window and level adjustment (`window_level`) and transfer-function curves (`Curve`).
- Multi-slice extraction along `Axis` (`render_slice`).
- Clipping planes (`ClipPlane`).
- CPU reference direct volume renderer (`render_dvr`, `render_dvr_region`) with
  `RayCamera` and `RenderOptions`.
- GPU direct volume rendering (`render_dvr_gpu`) on `tpt-nova-viz-render`, with a 256-entry
  transfer-function table (`LUT_SIZE`).
- Upload once, render many: `upload_volume`, `render_dvr_uploaded` and
  `render_dvr_uploaded_into`, with the `GpuVolume` handle.
- `volume_upload_system`, an ECS system that uploads each volume entity once, with
  `GpuVolumes` and `VolumeUploadReport`.
- Isosurface extraction (`extract_isosurface`, `IsoMesh`) by marching tetrahedra, which
  needs no lookup tables. The mesh is closed and outward-facing.
- `VolumeGenerator` trait for procedural volumes.
- Isosurface benchmark (`benches/isosurface.rs`).

### Not yet included
- Marching cubes. Isosurfaces use marching tetrahedra.
- Compressed DICOM transfer syntaxes other than RLE. These return `Unsupported`.
- A transfer-function editor in this crate. The interactive editor is in `tpt-nova-viz-ui`.
