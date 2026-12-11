# Cookbook

Short recipes for common jobs. Every command here was run against the files in `samples/`. Run
them from the repository root, or change the paths. Build the command line first:

```sh
cargo build --release -p tpt-nova-viz-cli     # binary: target/release/tpt-nova-viz
```

Files carry no unit. A number in a file is what you say it is, so state the unit you mean.

## Inspect a file

```sh
tpt-nova-viz info samples/bracket.obj          # counts, bounds, units metadata
tpt-nova-viz info samples/scan.pts --json      # the same as JSON, for scripts
```

`info` on a CAD model also lists warnings, such as a material library that is not on disk.

## Convert between CAD formats

```sh
tpt-nova-viz convert samples/bracket.obj bracket.glb
tpt-nova-viz convert samples/bracket.obj bracket.stl
```

The output format follows the extension: `.obj`, `.stl` (binary), `.gltf` or `.glb`. STEP and IFC
are read too, for the tessellated geometry the parsers support. Full B-rep tessellation is not
implemented.

## Compare two revisions of a part

```sh
tpt-nova-viz diff old/bracket.obj new/bracket.obj
```

Parts are matched by their names. Two files in different formats name their parts differently,
so `diff` shows every part as removed and added. Compare files of the same format.

## Measure in a chosen unit

```sh
tpt-nova-viz measure samples/bracket.obj distance 0,0,0 120,0,0 --units cm
tpt-nova-viz measure samples/bracket.obj area --units in
tpt-nova-viz measure samples/bracket.obj volume --units m
```

`--units` says what the numbers in the file mean: `mm` (the default), `cm`, `m`, `in` or `ft`.
Measuring a closed mesh gives a volume; an open mesh gives a value that is not meaningful.

## Render a picture of a model

```sh
tpt-nova-viz render samples/bracket.obj front.png --view front --size 320x240
tpt-nova-viz render samples/bracket.obj iso.png --view iso --size 800x600
```

Views are `front`, `top` and `iso`. The size is `WxH`, at most 4096 on a side and 16 million
pixels in all.

## Look at a slice of a volume

```sh
tpt-nova-viz render samples/ball.nrrd ball-axial.png --axis axial --index 8
tpt-nova-viz render samples/dicom coronal.png --axis coronal
```

`--axis` is `axial`, `coronal` or `sagittal`. `--index` is the slice number. `--window` and
`--level` are fractions of the value range, so `--window 0.5 --level 0.5` shows the middle half.

## Thin a large point cloud

```sh
tpt-nova-viz decimate samples/scan.pts scan-quarter.xyz --every 4
```

This keeps every fourth point, so it is a quick preview, not a survey-grade reduction. The output
is `.xyz` or `.pts`, and `decimate` says how many points it kept.

## Prepare a cloud too big for memory

A cloud of tens of millions of points should not be read whole. The example below streams the
file into buckets on disk and builds an octree for each bucket, one at a time:

```sh
cargo run --release -p tpt-nova-viz-pointcloud --example partition_large_cloud -- \
    big-cloud.las work/ 8
```

The last argument is the number of grid cells per axis. More cells mean smaller buckets, and each
bucket must fit in memory when it is built. The chunks are written under `work/chunks/`. The
example is in `crates/tpt-nova-viz-pointcloud/examples/partition_large_cloud.rs`, and it is a good
starting point for your own pipeline.

## Run several steps from a file

Write the steps as a job file:

```toml
# nightly.toml
[[step]]
command = "info"
input = "samples/bracket.obj"

[[step]]
command = "render"
input = "samples/bracket.obj"
output = "out/bracket-iso.png"
view = "iso"
size = "800x600"
```

```sh
tpt-nova-viz run nightly.toml
```

Each step takes the same arguments as its command, written as keys. Steps run in order. The first
failure stops the job, and the output of the steps before it is still printed. The
`templates/headless-batch` folder has a ready-made version of this.

## Let an AI agent use the tools

Start the MCP server with the folders it may read and write:

```sh
tpt-nova-viz mcp --root ./projects --root ./exports
```

Without `--root`, the server may use the current folder. A tool that names a file outside those
folders gets an error. The tools are `info`, `measure`, `convert`, `diff`, `render`, `screenshot`,
`annotate` and `run_job`. The server also lists the bundled samples as resources, under
`tpt-nova-viz://samples/`.

Adding a note to a model, from an agent:

```json
{"name": "annotate", "arguments": {
  "path": "projects/bracket.obj",
  "point": "60,20,0",
  "text": "Check this hole diameter",
  "annotations": "projects/bracket.notes.json"}}
```

The note goes to the JSON file. The model is not changed, and the note's position is in the
model's own units. A point outside the model's bounds is still saved, with a warning.

## Use it from Python

```python
import tpt_nova_viz as viz

print(viz.measure_area("samples/bracket.obj", unit="cm"))
for line in viz.run_job("nightly.toml"):
    print(line)
```

`run_job` raises `RuntimeError` when a step fails. The message includes the output of the steps
that finished before it. Relative paths are relative to the Python process's folder.

## Open a model in the viewer, save the view, reopen it

```sh
cargo run --release -p tpt-nova-viz-ui --bin tpt-nova-viz-viewer -- samples/bracket.obj
```

Or drop a file on the window. In the CAD view, drag to orbit, scroll to zoom, and press `R` to
reset. Press `Ctrl+S` to save a session beside the model, as `bracket.obj.nviz.json`. Opening
that session file (from the command line or by dropping it) reopens the model and the view.
