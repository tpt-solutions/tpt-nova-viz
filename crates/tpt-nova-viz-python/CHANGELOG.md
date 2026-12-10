# Changelog

All notable changes to `tpt-nova-viz` (the Python package, built from `tpt-nova-viz-python`) are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this package follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

### Added
- `tpt_nova_viz` package with a native module, `tpt_nova_viz.tpt_nova_viz_native`, built with maturin.
- `measure_distance`, `measure_volume` and `measure_area` for CAD measurement.
- `load_cad_summary` and `point_cloud_summary`, returning dictionaries of counts and bounds.
- `convert` between OBJ, binary STL, glTF and GLB.
- `render_slice_file` writes one windowed slice of a volume (NRRD or DICOM folder) to PNG or JPEG.
- Errors are raised as `ValueError`.
