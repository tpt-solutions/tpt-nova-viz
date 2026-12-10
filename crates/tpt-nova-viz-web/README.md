# tpt-nova-viz-web

Browser entry point for [tpt-nova-viz](../../README.md). A volume is held in WebAssembly memory, and one slice at a time is drawn on the CPU into RGBA bytes. The page in [`web/`](../../web/) puts those bytes on a `<canvas>` with `ImageData`.

This is a slice viewer. It is not the WebGPU path, and it has not been tested in a browser yet. The crate is built with [wasm-bindgen](https://rustwasm.github.io/wasm-bindgen/); the build output is written to `web/pkg/`, which is git-ignored.

## Why it does not depend on the volume crate

`tpt-nova-viz-volume` does not build for `wasm32`: its GPU types are not `Send`, which the ECS requires. So this crate depends only on `tpt-nova-viz-core`, and repeats the slice and window/level rule from `tpt_nova_viz_volume::render_slice`. If that rule changes, change it here too.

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

The page draws a synthetic phantom on load, so it works without a data file. The **Rebuild phantom** button regenerates it.

## JavaScript API

The module exports one class, `WebVolume`.

| Member | Description |
|---|---|
| `new WebVolume(nx, ny, nz, spacing, data)` | A volume from `data` (a `Float32Array`, x fastest, then y, then z) with `spacing` as three voxel sizes in metres. Fails if the lengths do not match. |
| `WebVolume.phantom(side)` | A synthetic phantom `side` voxels along each edge. |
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

The two native unit tests cover the slice orientation and window/level mapping, and the rejection of a data length that does not match the dimensions. Running the page in a browser is not automated yet.

## Limitations

- Slices only. No 3D view, no transfer function editor and no GPU rendering.
- Not browser-tested in CI.
- The whole volume is copied into WebAssembly memory, so large volumes are limited by the browser's memory.

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
