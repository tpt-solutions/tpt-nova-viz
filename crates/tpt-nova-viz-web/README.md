# tpt-nova-viz-web

Browser entry point for [tpt-nova-viz](../../README.md). A volume is held in WebAssembly memory, and one slice at a time is drawn on the CPU into RGBA bytes. The page in [`web/`](../../web/) puts those bytes on a `<canvas>` with `ImageData`.

This is a slice viewer. It is not the WebGPU path. The project has not run the page in a browser; the wasm calls the page makes were run under Node against the bundled samples. The crate is built with [wasm-bindgen](https://rustwasm.github.io/wasm-bindgen/); the build output is written to `web/pkg/`, which is git-ignored.

## Readers and the slice rule

NRRD and DICOM are read by `tpt-nova-viz-volume`, which builds for `wasm32`. The slice and window/level rule is repeated here from `tpt_nova_viz_volume::render_slice`, so the page does not depend on the renderer. If that rule changes, change it here too.

## Build

Requirements: the `wasm32-unknown-unknown` target and [`wasm-pack`](https://rustwasm.github.io/wasm-pack/).

```sh
rustup target add wasm32-unknown-unknown
wasm-pack build crates/tpt-nova-viz-web --target web --out-dir ../../web/pkg
```

`--target web` produces the ES module the page imports (`web/pkg/tpt_nova_viz_web.js`) along with the `.wasm` file and TypeScript declarations.

## Run the page

Serve the `web/` folder over HTTP. Browsers refuse to load ES modules and WebAssembly from `file://` URLs, so opening `index.html` directly will not work.

```sh
cd web
python -m http.server 8000
# then open http://localhost:8000
```

The page draws a synthetic phantom on load, so it works without a data file. Drop an NRRD file (`.nrrd` or `.nhdr`) onto the page, or drop the DICOM files of one series together. The **Open files** picker does the same. **Load NRRD sample** and **Load CT slice** open files the site ships with. The files are read in the browser and never uploaded. **Rebuild phantom** regenerates the phantom.

## JavaScript API

The module exports one class, `WebVolume`.

| Member | Description |
|---|---|
| `new WebVolume(nx, ny, nz, spacing, data)` | A volume from `data` (a `Float32Array`, x fastest, then y, then z) with `spacing` as three voxel sizes in metres. Fails if the lengths do not match. |
| `WebVolume.phantom(side)` | A synthetic phantom `side` voxels along each edge. |
| `WebVolume.fromNrrd(bytes)` | A volume from the bytes of an NRRD file (a `Uint8Array`). Fails on a malformed file. |
| `WebVolume.fromDicom(files)` | A volume from DICOM files, one `Uint8Array` per file, in a JavaScript array. Fails on files that do not form one series.
| `slice_count(axis)` | Number of slices along `axis`. |
| `slice_size(axis)` | `[width, height]` in pixels of one slice. |
| `spacing()` | The three voxel sizes. |
| `slice_rgba(axis, index, window, level)` | One slice as RGBA bytes, row by row from the top. `index` is clamped to the volume. `window` and `level` are in `0..=1`. |

`axis` is `0` for axial, `1` for coronal and `2` for sagittal.

Minimal use:

```js
import init, { WebVolume } from "./pkg/tpt_nova_viz_web.js";

await init();
const volume = WebVolume.phantom(64);
const [w, h] = volume.slice_size(0);
const bytes = volume.slice_rgba(0, Math.floor(volume.slice_count(0) / 2), 1.0, 0.5);
const canvas = document.querySelector("canvas");
canvas.width = w;
canvas.height = h;
canvas.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(bytes), w, h), 0, 0);
```

## Testing

```sh
cargo test -p tpt-nova-viz-web
```

The native unit tests cover the slice orientation and window/level mapping, the rejection of a data length that does not match the dimensions, and loading the bundled NRRD sample. Running the page in a browser is not automated yet.

## Limitations

- Slices only. No 3D view, no transfer function editor and no GPU rendering.
- Not run in a browser by the project.
- The whole volume is copied into WebAssembly memory, so large volumes are limited by the browser's memory.

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
