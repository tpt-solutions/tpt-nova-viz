// SPDX-License-Identifier: MIT OR Apache-2.0
//! Volumetric data for tpt-nova-viz: raw, NRRD and DICOM loaders, transfer functions,
//! window/level, multi-slice extraction, clipping, and a CPU reference DVR raycaster.
//!
//! The raycaster is the reference implementation; there is no GPU 3D-texture path and no
//! interactive transfer-function editor yet. Isosurfaces are extracted by marching tetrahedra
//! rather than marching cubes.

mod components;
mod dicom;
mod gpu_render;
mod isosurface;
mod loader;
mod nrrd;
mod render;
mod rle;
mod transfer;
mod upload_system;
mod volume;

pub use components::{
    TransferControlPoint, TransferFunction, VolumeData, VolumeDataSource, VolumeFormat,
};
pub use dicom::{load_dicom_dir, load_dicom_slices, DicomInfo};
pub use gpu_render::{
    render_dvr_gpu, render_dvr_uploaded, render_dvr_uploaded_into, upload_volume, GpuVolume,
};
pub use isosurface::{extract_isosurface, IsoMesh};
pub use loader::{load_raw, load_volume, parse_raw_format, source_for_path};
pub use nrrd::{load_nrrd, parse_nrrd};
pub use render::{
    lookup_table, render_dvr, render_dvr_region, render_slice, Axis, ClipPlane, RayCamera,
    RenderOptions, LUT_SIZE,
};
pub use transfer::{window_level, Curve};
pub use upload_system::{volume_upload_system, GpuVolumes, VolumeUploadReport};
pub use volume::{Volume, VolumeGenerator};
