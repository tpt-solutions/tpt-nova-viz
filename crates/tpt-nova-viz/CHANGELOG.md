# Changelog

All notable changes to `tpt-nova-viz` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

## [0.1.0](https://github.com/tpt-solutions/tpt-nova-viz/releases/tag/tpt-nova-viz-v0.1.0) - 2026-12-09

### Other

- Use compat projections in export, render, ui and example code
- Add assembly diff, measurement history, PDF images and sample data
- Update READMEs and changelogs to the current GPU, streaming and viewer state
- Add GPU render crate, LAZ and E57 loaders, and volume isosurfaces
- Add tpt-nova-viz workspace crates, schemas, and project config

### Added
- Root facade crate for the workspace. Each subsystem is re-exported as a module (`core`,
  `pointcloud`, `cad`, `measure`, `annotate`, `volume`, `camera`, `export`) behind its feature.
- Feature flags per subsystem, all enabled by default: `pointcloud`, `cad`, `measure`,
  `annotate`, `volume`, `camera` and `export`.
- `install_resources`, which inserts the default resources the enabled subsystems expect.
- `install_systems`, which adds the CPU-side systems of each enabled subsystem to a schedule.
- `install_drivers`, which registers and activates `measurement_calc`, `pointcloud_lod` and
  `viz_camera_control` at version 1.0.0 with `tpt-nova-ecs` and `tpt-nova-drivers`.
- Pipeline example (`examples/pipeline.rs`).
- Integration tests for driver hot-swap through the real `DriverRegistry` (`tests/hot_swap.rs`),
  and for accuracy and export end to end (`tests/accuracy_and_export.rs`).

### Not yet included
- GPU render systems. They live in the subsystem crates behind their `render` features, and the
  facade does not enable them.
- Registration of `pointcloud_loader` (`PointCloudLoaderDriver`) by `install_drivers`.
- Registration of the trait-based strategies (parsers, encoders, tessellators, renderers) as
  drivers.
