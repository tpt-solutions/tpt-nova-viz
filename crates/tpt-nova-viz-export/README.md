# tpt-nova-viz-export

Export for [tpt-nova-viz](../../README.md): PNG and JPEG images, tiled background rendering with progress and cancellation, vector PDF, scene export to OBJ, binary STL and glTF, and MP4 video through an external `ffmpeg` process.

## Status

The encoders, job system, PDF writer, scene exporters and GPU capture are implemented and compile with the workspace. GPU capture is checked by tests that need an adapter (see `tpt-nova-viz-render`).

## Features

**Images**

- `encode_png` and `encode_jpeg` turn an `RgbaImage` into encoded bytes.
- `write_image(img, path)` picks the format from the file extension.
- `ImageEncoder` is the trait the encoders implement, so other formats can be added.

**Background jobs**

- `spawn_export` runs export work on a background thread and returns an `ExportHandle`.
- `ExportControl` lets the work report progress and check for cancellation.
- `ExportJob`, `ExportJobs`, `ExportSettings` (tile size, default 512 px) and `ExportFormat` describe jobs. `ExportStatus` tracks them.
- `export_progress_system` publishes progress to the ECS world.

Tiled rendering keeps memory bounded for high-resolution output: the image is produced one tile at a time and assembled.

**Vector PDF**

- `write_pdf(page)` writes a single `PdfPage` of `PdfText` and `PdfLine` elements. `PageSize` sets the page size.

**Scene export**

- `write_obj`, `write_stl_binary` and `write_gltf` export scene geometry. `SceneExporter` is the trait they share.

**GPU capture**

- `export_gpu_frame` renders a `Scene` through a `ViewParams` on the GPU at a given size and writes it to a file, with the format taken from the extension.
- `export_capture_system` handles a `CaptureRequest`: it draws the frame named by the request and writes it, recording the outcome in `CaptureResult`.
- `capture_target_system` writes the frame already drawn into a `RenderTarget`. The viewer uses it to save what the screen shows, without drawing the scene again.

**Video**

- `encode_mp4` runs an external `ffmpeg` binary over a sequence of frame images. `ffmpeg_args` builds the argument list, which can be inspected.
- No ffmpeg library is linked. If `ffmpeg` is not found, the call returns `VizError::MissingTool`.

## Not yet implemented

- Tiling a single GPU frame larger than the render target. The viewer's export renders at a multiple of the viewport on a worker thread instead.
- The `export_encoder_driver` and `export_scene_driver` as registered drivers. Encoders and exporters are traits, `ImageEncoder` and `SceneExporter`.

Tracked in [TODO.md](../../TODO.md) under Phase 7.

## Installation

Not yet published to crates.io:

```toml
[dependencies]
tpt-nova-viz-export = { git = "https://github.com/tpt-solutions/tpt-nova-viz" }
```

MP4 export needs `ffmpeg` on the `PATH`, or the path to a binary passed to `encode_mp4`.

## Usage

Write a rendered image to disk and check the encoder output:

```rust
use std::path::Path;
use tpt_nova_viz_core::RgbaImage;
use tpt_nova_viz_export::{encode_png, write_image};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let img = RgbaImage::new(640, 480);

    // Format is chosen from the extension.
    write_image(&img, Path::new("frame.png"))?;

    let png_bytes = encode_png(&img)?;
    println!("{} bytes", png_bytes.len());
    Ok(())
}
```

## Key types

| Type | Role |
|---|---|
| `ImageEncoder`, `PngEncoder`, `JpegEncoder` | Image encoding |
| `ExportJob`, `ExportJobs`, `ExportHandle`, `ExportControl` | Background work, progress and cancellation |
| `ExportSettings`, `ExportFormat`, `ExportStatus` | Job configuration and state |
| `PdfPage`, `PdfText`, `PdfLine`, `PageSize` | Vector PDF content |
| `SceneExporter` | Scene geometry export |
| `CaptureRequest`, `CaptureResult` | GPU frame capture through ECS |

## Testing

```sh
cargo test -p tpt-nova-viz-export
```

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
