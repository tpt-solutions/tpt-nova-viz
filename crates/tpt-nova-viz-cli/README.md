# tpt-nova-viz-cli

Headless command line for [tpt-nova-viz](../../README.md). It inspects, measures, converts and renders files without a window or GPU, and its `mcp` command runs the same operations as a [Model Context Protocol](https://modelcontextprotocol.io) server over stdio, so AI agents can call them as tools.

The binary is named `tpt-nova-viz`. The crate also ships a library (`tpt_nova_viz_cli`) with the operations behind the commands, so other front ends can reuse them. `tpt-nova-viz-python` does not use it; it depends on the library crates directly.

This crate is a tool, not a library for publication. It is `publish = false`.

## Install and run

From the workspace root:

```sh
cargo run -p tpt-nova-viz-cli -- --help
cargo install --path crates/tpt-nova-viz-cli   # installs the `tpt-nova-viz` binary
```

## Commands

```text
tpt-nova-viz info <file-or-dicom-folder>
tpt-nova-viz measure <cad-file> distance <x,y,z> <x,y,z> [--units mm]
tpt-nova-viz measure <cad-file> area|volume [--units mm]
tpt-nova-viz convert <cad-file> <out.obj|out.stl|out.gltf|out.glb>
tpt-nova-viz diff <old-cad-file> <new-cad-file>
tpt-nova-viz render <volume-file-or-dicom-folder> <out.png|out.jpg>
                    [--axis axial|coronal|sagittal] [--index N]
                    [--window W] [--level L]
tpt-nova-viz render <cad-file-or-point-cloud> <out.png|out.jpg>
                    [--view front|top|iso] [--size WxH]
tpt-nova-viz decimate <cloud.las|pts|xyz> <out.xyz|out.pts> [--every N]
tpt-nova-viz completions <bash|zsh|powershell>
tpt-nova-viz run <job.toml>
tpt-nova-viz mcp [--root DIR]...
```

| Command | What it does |
|---|---|
| `info` | Describes a point cloud (LAS, PTS, XYZ, E57), a CAD model (OBJ, STL, glTF, GLB, STEP, IFC), a volume (NRRD) or a DICOM folder: counts, bounds and spacing. `--json` prints the same as JSON. |
| `measure` | Distance between two points, or surface area or enclosed volume of a CAD model. |
| `convert` | Writes OBJ, binary STL, glTF or GLB, chosen by the output extension. |
| `diff` | Compares two revisions of a CAD file. Parts are matched by assembly path and reported as added, removed, changed or unchanged. |
| `render` | Renders one slice of a volume to PNG or JPEG. For a CAD model or point cloud, draws a standard `front`, `top` or `iso` view at `--size WxH` (default 800x600). |
| `decimate` | Writes every N-th point of a point cloud to XYZ or PTS (`--every N`). |
| `completions` | Prints shell completion for bash, zsh or PowerShell. |
| `run` | Runs a batch job: a TOML file of `[[step]]` tables, each taking a command's arguments as keys. All steps are checked before the first runs. The first failure stops the job, and the output of earlier steps is kept. See `templates/headless-batch/`. |
| `mcp` | Serves the MCP tools (below) over stdio. Tools may read and write only under the `--root` folders; the default is the current folder. |

Units: `--units` takes `mm`, `cm`, `m`, `in` or `ft` (default `mm`). Files carry no unit, so the numbers are what you say they are.

Render: slice values are normalised to 0..1 over the volume's range before windowing, so `--window` and `--level` are fractions of that range. The default is window 1.0, level 0.5 (the full range). `--index` defaults to the middle slice.

Point clouds support `info`, `render` and `decimate`. Coordinates are reported as stored in the file.

### Examples

```sh
tpt-nova-viz info samples/bracket.obj
tpt-nova-viz measure samples/bracket.obj distance 0,0,0 250,0,0 --units mm
tpt-nova-viz measure samples/bracket.obj volume --units mm
tpt-nova-viz convert samples/bracket.obj bracket.glb
tpt-nova-viz diff rev1.step rev2.step
tpt-nova-viz render samples/ball.nrrd slice.png --axis coronal --window 0.6 --level 0.4
```

Exit status is 0 on success. A usage error (unknown command, wrong arguments, bad numbers) prints the message and the usage text to stderr and exits 2. A run failure, such as an unreadable file, prints the error to stderr and exits 1.

## MCP server

`tpt-nova-viz mcp` reads JSON-RPC messages from stdin, one per line, and writes replies to stdout. It implements `initialize`, `ping`, `tools/list`, `tools/call`, `resources/list` and `resources/read`. Notifications get no reply.

Tools and their arguments:

| Tool | Arguments |
|---|---|
| `info` | `path` |
| `measure` | `path`, `kind` (`distance`, `area` or `volume`), `points` (two `x,y,z` strings for distance), `units` (default `mm`) |
| `convert` | `input`, `output` |
| `diff` | `old`, `new` |
| `render` | `input`, `output`, `axis` (default `axial`), `index`, `window` (default 1.0), `level` (default 0.5); for CAD and point clouds, `view` and `size` instead |
| `screenshot` | `input`, `output`, `view` (`front`, `top` or `iso`, default `iso`), `size` (default `800x600`). A headless render of the file, not a capture of a live window. |
| `annotate` | `path`, `point` (`x,y,z` in the model's units), `text` (up to 500 characters), `annotations` (JSON sidecar, created if missing). The model file is not changed. |
| `run_job` | `path` (a job file). Every path a step names must be inside the roots, and nothing runs if one is not. |

Bundled sample files are resources under `tpt-nova-viz://samples/`; `resources/read` returns a listed name and nothing else.

A tool that fails returns an error inside its result (`isError`), not a protocol error, so the agent can read the message and retry.

Example client configuration (Claude Desktop style):

```json
{
  "mcpServers": {
    "tpt-nova-viz": {
      "command": "tpt-nova-viz",
      "args": ["mcp"]
    }
  }
}
```

If you run it from a checkout instead of an installed binary, use `"command": "cargo"` with `"args": ["run", "-q", "-p", "tpt-nova-viz-cli", "--", "mcp"]` and set the working directory to the workspace root.

## Library

The `commands` module exposes the operations as functions returning the printed report as a `String`:

- `commands::info`, `measure`, `convert`, `diff` and `render`, with `RenderOptions`.
- Parsers shared with the binary: `parse_units`, `parse_point`, `parse_axis` and `file_kind`.

The `mcp` module exposes `serve(input, output)` for any `BufRead`/`Write` pair, and `handle(&Value)` for a single message.

## Testing

```sh
cargo test -p tpt-nova-viz-cli
```

The unit tests cover the MCP layer: the handshake, notifications, unknown methods, a failing tool call reported inside the result, a `measure` call over the wire that checks the units are applied, and line-by-line serving. The command functions and the argument parsers have no tests of their own yet; they are exercised through the MCP tests and the sample files.

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
