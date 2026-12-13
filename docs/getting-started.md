# Getting started

Written for: people who have just cloned the repository and want to see something work.

## Try it in 60 seconds

You need Rust stable (see `rust-toolchain.toml`). Run these from the repository root.

```sh
# 1. Describe a CAD model
cargo run -q -p tpt-nova-viz-cli -- info samples/bracket.obj

# 2. Measure its volume, in millimetres (the file carries no unit, so you say which)
cargo run -q -p tpt-nova-viz-cli -- measure samples/bracket.obj volume --units mm

# 3. Render it to a PNG from the isometric view
cargo run -q -p tpt-nova-viz-cli -- render samples/bracket.obj bracket.png --view iso --size 480x360
```

Then try a point cloud and a volume slice:

```sh
cargo run -q -p tpt-nova-viz-cli -- render samples/scan.pts scan.png --size 480x360
cargo run -q -p tpt-nova-viz-cli -- render samples/ball.nrrd ball.png --axis axial --index 32
```

Three images from those commands, rendered from the sample files in `samples/`:

| CAD model (`bracket.obj`) | Point cloud (`scan.pts`) | Volume slice (`ball.nrrd`, slice 32) |
|---|---|---|
| ![CAD model rendered from the iso view](images/cad-iso.png) | ![Point cloud rendered from the iso view](images/points-iso.png) | ![Axial slice of the ball volume](images/volume-middle.png) |

### In the browser

The viewer is the page in `web/`. Its published copy is built by `.github/workflows/pages.yml`. To run it locally, build the package and serve the page from a folder that also holds the samples, because the page fetches `samples/...` from its own folder:

```sh
wasm-pack build crates/tpt-nova-viz-web --target web --out-dir ../../site/pkg
cp web/index.html site/ && mkdir -p site/samples
cp samples/ball.nrrd site/samples/ && cp samples/real/CT_small.dcm site/samples/CT_small.dcm
# serve the site folder with any static server on localhost
```

Open the page and click **Load NRRD sample**. The slice view is drawn on the CPU. **Show 3D (WebGPU)** draws a maximum-intensity view on the GPU, if the browser has WebGPU. Drag the **Turn** slider to rotate it.

![WebGPU maximum-intensity view of the ball sample](images/webgpu-volume.png)

## Which formats are read

| Kind | Read | Write (`convert` or `render`) | Notes |
|---|---|---|---|
| CAD | `.obj`, `.stl`, `.gltf`, `.glb`, `.step`, `.stp`, `.ifc` | `convert` to `.obj`, `.stl` (binary), `.gltf`, `.glb` | STEP and IFC are read at mesh level, not as B-rep. |
| Point cloud | `.las`, `.laz`, `.e57`, `.pts`, `.xyz` | `convert` and `decimate` to `.xyz` or `.pts` | Coordinates are as stored; the file has no unit. |
| Volume | `.nrrd`, `.nhdr` | none (use `render` for a PNG or JPEG slice) | Window and level are fractions of the volume's value range. |
| DICOM | a folder of single-series files, or the files in the browser | none | One series per call. |
| Images | none | `render` to `.png` or `.jpg` | `--size` is capped at 4096 per side. |

Anything else is refused with a message that names the extensions it accepts.

## Troubleshooting

**"WebGPU is not available" in the browser.** The browser has no WebGPU, or the page is not in a secure context. Serve it from `localhost` or over HTTPS, not from a `file://` address. The slice view still works without WebGPU.

**The slice view is black.** The slider starts at the first slice, which can be outside the object. Move the slider to the middle.

**The CT sample is almost all white in the 3D view.** The sample is one slice thick, so an oblique ray through it passes many bright pixels. Use a thicker volume, or turn the view close to flat.

**`render` says a turntable needs a folder.** With `--turntable N`, the output argument is a folder. The frames are written as `frame_000.png` onwards. `N` must be from 1 to 360.

**`--size` is refused.** Each side must be from 1 to 4096 pixels, and the total must be at most 16 million pixels.

**`measure` gives a number with no unit.** Files carry no unit. Pass `--units mm`, `cm`, `m`, `in` or `ft` to say what the numbers mean. The default is millimetres.

**`--json` output has `message`, not separate fields.** Most commands return their text in `message`. `diff --json` is the exception: it lists `added`, `removed`, `changed` and `unchanged`.

**The MCP tools refuse a path.** The tools only touch files under the folders given with `--root`. With no `--root`, that is the current folder.

**`cargo` prints "invalid character" errors while loading.** These came from the `tpt-window` template folders and are gone at the pinned commit `6339ebb`. If they come back, the pin has moved.

**STEP or IFC geometry looks wrong.** These are read as meshes, not as solid models. Edges and faces from the original kernel are not available, so measurements of curved or thin features can differ from the CAD tool.
