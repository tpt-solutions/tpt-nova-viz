# tpt-nova-viz-python

Python bindings for [tpt-nova-viz](../../README.md), built with [PyO3](https://pyo3.rs) and [maturin](https://www.maturin.rs). The package is `tpt_nova_viz`. It gives Python access to CAD measurement and conversion, point cloud summaries, and volume slice rendering.

The bindings are thin wrappers over the Rust crates (`tpt-nova-viz-cad`, `-measure`, `-pointcloud`, `-volume`, `-export`). The crate depends on those directly, not on `tpt-nova-viz-cli`, so the two front ends stay separate. Errors are raised as `ValueError`.

This crate is `publish = false`. Nothing is on PyPI yet; build a wheel from source.

## Build and install

Requirements: Python 3.9 or later, a Rust toolchain (see `rust-toolchain.toml`), and maturin 1.5 or later.

```sh
cd crates/tpt-nova-viz-python
pip install maturin
maturin develop            # builds and installs into the active virtualenv
# or
maturin build --release    # writes a wheel to target/wheels/
pip install ../../target/wheels/tpt_nova_viz-*.whl
```

The Python source is in `python/tpt_nova_viz/`. The compiled module is `tpt_nova_viz.tpt_nova_viz_native`, re-exported by the package.

## API

Lengths are given in the units you name. Files carry no unit field, so the caller decides what the numbers mean.

Units accepted by the functions that take a `unit` argument: `"mm"`, `"cm"`, `"m"`, `"in"` and `"ft"`.

| Function | Returns |
|---|---|
| `measure_distance(a, b)` | Straight-line distance between two `(x, y, z)` tuples, in the units of the inputs. |
| `measure_volume(path, unit)` | Enclosed volume of a closed CAD mesh, in cubic `unit`. |
| `measure_area(path, unit)` | Total surface area of a CAD model, in square `unit`. |
| `load_cad_summary(path)` | `dict` with `meshes`, `triangles`, `nodes`, `materials`, `units` (as stored in the file), and `bounds_min` / `bounds_max`. |
| `point_cloud_summary(path)` | `dict` with `points` and, when there are any, `bounds_min` / `bounds_max`. Coordinates are as stored in the file. |
| `convert(input, output)` | Writes a CAD file as OBJ, binary STL, glTF or GLB, chosen by the output extension. Returns `None`. |
| `render_slice_file(input, output, axis_name="axial", index=None, window=1.0, level=0.5)` | Renders one slice of a volume (NRRD or DICOM folder) to a PNG or JPEG file. |

`render_slice_file` normalises values to 0..1 over the volume's range before windowing, so `window` and `level` are fractions of that range. `axis_name` is `"axial"`, `"coronal"` or `"sagittal"`. `index` defaults to the middle slice and is clamped to the volume.

## Examples

```python
from tpt_nova_viz import (
    convert,
    load_cad_summary,
    measure_area,
    measure_distance,
    measure_volume,
    point_cloud_summary,
    render_slice_file,
)

# Distance in whatever unit the coordinates use.
print(measure_distance((0.0, 0.0, 0.0), (250.0, 0.0, 0.0)))  # 250.0

# Volume and area of a CAD part, reported in millimetres.
print(measure_volume("samples/bracket.obj", "mm"))
print(measure_area("samples/bracket.obj", "mm"))

# Summaries.
print(load_cad_summary("samples/bracket.obj"))
print(point_cloud_summary("samples/scan.pts"))

# Format conversion.
convert("samples/bracket.obj", "bracket.glb")

# A slice of a volume, with a narrow window around the middle of the range.
render_slice_file("samples/ball.nrrd", "slice.png", axis_name="coronal",
                  window=0.4, level=0.5)
```

Paths are relative to the working directory of the Python process.

Run a batch job (the same `[[step]]` file that `tpt-nova-viz run` takes) and get one line per output line back. A failing job raises `RuntimeError`, and the message includes the output of the steps that ran before the failure:

```python
from tpt_nova_viz import run_job

for line in run_job("job.toml"):
    print(line)
```

## Testing

The bindings have no test suite of their own yet. Check a build by installing the wheel and running the examples above. The functions themselves are tested in the crates they wrap.

```sh
cargo check -p tpt-nova-viz-python
```

Running `cargo test` on this crate is not recommended: the `extension-module` feature is meant for a Python-loaded library, and a standalone test binary may fail to link against the Python symbols.

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
