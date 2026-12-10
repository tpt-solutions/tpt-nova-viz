# Changelog

All notable changes to `tpt-nova-viz-cli` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

### Added
- `tpt-nova-viz` binary with the commands `info`, `measure`, `convert`, `diff`, `render` and `mcp`.
- `info` describes point clouds (LAS, PTS, XYZ, E57), CAD models, NRRD volumes and DICOM folders.
- `measure` reports the distance between two points, or the area or volume of a CAD model, in `mm`, `cm`, `m`, `in` or `ft`.
- `convert` writes OBJ, binary STL, glTF or GLB, chosen by the output extension.
- `diff` compares two revisions of a CAD file, matching parts by assembly path.
- `render` writes one windowed slice of a volume to PNG or JPEG, with `--axis`, `--index`, `--window` and `--level`.
- `mcp` serves the same operations as an MCP server over stdio, with tools `info`, `measure`, `convert`, `diff` and `render`.
- Library `tpt_nova_viz_cli`: the `commands` and `mcp` modules, reusable by other front ends.
- Usage errors exit with status 2; run failures exit with status 1.
