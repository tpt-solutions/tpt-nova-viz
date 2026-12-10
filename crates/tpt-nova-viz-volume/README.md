# tpt-nova-viz-volume

Volumetric data for [tpt-nova-viz](../../README.md): load raw, NRRD and DICOM volumes, shape them with transfer functions and window/level, inspect them as slices, clip them, and render them with a CPU direct volume renderer.

Typical sources are medical CT and MRI scans, industrial CT, and gridded scientific simulation output.

## Status

**In active development.** The CPU and GPU renderers, the loaders, transfer functions, slicing, clipping and isosurface extraction are implemented and tested. The GPU path shares its shader with `tpt-nova-viz-render` and is checked against the CPU renderer on a GPU machine.

## Features

**Loading**

- **Raw**: `load_raw(bytes, dims, spacing, ...)` takes explicit dimensions and voxel spacing. `parse_raw_format` reads the scalar type. Raw files carry no header, so dimensions must be supplied.
- **NRRD**: `load_nrrd` and `parse_nrrd`, for raw and ASCII encodings with inline data.
- **DICOM**: `load_dicom_slices` reads a stack of slices into one volume and returns `DicomInfo`. `load_dicom_dir` does the same for a folder. Slices are stacked by `ImagePositionPatient` along the slice normal when every file has it, and by file name otherwise. Scope is grayscale with implicit or explicit VR, uncompressed or RLE-compressed (`1.2.840.10008.1.2.5`, decoded by `rle::decode_frame`).
- **Dispatch**: `load_volume` loads a `VolumeDataSource`, and `source_for_path` infers the source from a file path. A raw source cannot be loaded through `load_volume` alone, because it needs dimensions. Call `load_raw` directly.
- `VolumeData`, `VolumeFormat` and `VolumeDataSource` describe a volume and where it came from.

**Shading**

- `TransferFunction` maps scalar values to colour and opacity through `TransferControlPoint`s. `Curve` supplies the interpolation between points.
- `window_level` applies a window centre and width to a scalar range.

**Views**

- `render_slice` extracts a 2D slice along an `Axis` (x, y or z), which gives axial, coronal and sagittal views.
- `ClipPlane` removes samples on one side of a plane. Samples where `normal · p - offset >= 0` are kept.

**Rendering**

- `render_dvr_gpu` is the same renderer on the GPU (`tpt-nova-viz-render`). It takes a `GpuRenderer` and matches `render_dvr` to within about one level per channel on the test volume. The transfer function is sampled into a 256-entry table (`LUT_SIZE`). `render_dvr_gpu` uploads the volume on every call. To render one volume from many cameras, call `upload_volume` once and then `render_dvr_uploaded` or `render_dvr_uploaded_into`.
- `volume_upload_system` is an ECS system that uploads each volume entity to the GPU once, and reports the result as `VolumeUploadReport`. The uploaded volumes are kept in `GpuVolumes`.
- `render_dvr` is a CPU direct volume renderer. It casts rays from a `RayCamera` (eye, target, up and field of view) through the volume, accumulating colour and opacity along each ray. `RenderOptions` sets the quality parameters.
- `render_dvr_region` renders a sub-region, so a large image can be produced tile by tile.

**Isosurfaces**

- `extract_isosurface(volume, iso)` returns an `IsoMesh` (vertices and triangle indices) for the boundary where `value >= iso` is inside. It uses marching tetrahedra (six tetrahedra per voxel), not marching cubes, so it needs no lookup tables. The mesh is closed and outward-facing, and `IsoMesh` can report its triangle count, vertex normals and signed volume.

**Procedural**

- `VolumeGenerator` is a trait for volumes computed in code, such as analytic test data.

## Not yet implemented

- Marching cubes. Isosurfaces use marching tetrahedra instead (see above).
- Compressed DICOM transfer syntaxes other than RLE (JPEG, JPEG 2000 and the rest). These return `Unsupported`.
- A transfer-function editor in this crate. The interactive editor is in the desktop viewer, `tpt-nova-viz-ui`.

Tracked in [TODO.md](../../TODO.md) under Phase 5.

## Installation

Not yet published to crates.io:

```toml
[dependencies]
tpt-nova-viz-volume = { git = "https://github.com/tpt-solutions/tpt-nova-viz" }
```

## Usage

The typical flow is: load a volume, shape it with a transfer function and window/level, then extract a slice or render a view.

- Load a raw volume with `load_raw`, passing the bytes, the dimensions and the voxel spacing, because raw files have no header. Load NRRD or DICOM with `load_nrrd` or `load_dicom_slices`.
- Use `window_level` and a `TransferFunction` to decide what is visible.
- Extract a slice with `render_slice` along an `Axis`, or render a view with `render_dvr` from a `RayCamera`.

The exact signatures are still changing while the crate is in development. Check the crate's rustdoc for the current versions.

## Key types

| Type | Role |
|---|---|
| `Volume` | A loaded scalar grid |
| `VolumeData`, `VolumeDataSource`, `VolumeFormat` | Descriptor, origin and encoding |
| `TransferFunction`, `TransferControlPoint`, `Curve` | Scalar-to-colour mapping |
| `DicomInfo` | Metadata from a DICOM series |
| `RayCamera`, `RenderOptions` | Inputs to the raycaster |
| `ClipPlane`, `Axis` | Clipping and slicing |
| `VolumeGenerator` | Procedural volumes |

## Testing

```sh
cargo test -p tpt-nova-viz-volume
```

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
