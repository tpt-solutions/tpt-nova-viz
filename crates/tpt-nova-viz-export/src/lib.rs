// SPDX-License-Identifier: MIT OR Apache-2.0
//! Export for tpt-nova-viz: PNG and JPEG images (tiled, background, cancellable), vector
//! PDF, scene export to OBJ, STL and glTF, and MP4 through an external `ffmpeg` process.
//!
//! No ffmpeg library is linked; MP4 export needs `ffmpeg` on the PATH and reports
//! `VizError::MissingTool` otherwise. [`export_gpu_frame`] writes a frame rendered by the headless
//! GPU renderer in `tpt-nova-viz-render`. Capture from a live window is not implemented.

mod gpu_capture;
mod image_export;
mod job;
mod pdf;
mod scene;
mod video;

pub use gpu_capture::{
    capture_target_system, export_capture_system, export_gpu_frame, CaptureRequest, CaptureResult,
};
pub use image_export::{
    encode_jpeg, encode_png, write_image, ImageEncoder, JpegEncoder, PngEncoder,
};
pub use job::{
    export_progress_system, spawn_export, ExportControl, ExportFormat, ExportHandle, ExportJob,
    ExportJobs, ExportSettings, ExportStatus, PageSize,
};
pub use pdf::{write_pdf, PdfImage, PdfLine, PdfPage, PdfText};
pub use scene::{
    write_gltf, write_obj, write_stl_binary, GltfExporter, ObjExporter, SceneExporter, StlExporter,
};
pub use video::{encode_mp4, ffmpeg_args};
