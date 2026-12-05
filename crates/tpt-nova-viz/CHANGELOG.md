# Changelog

All notable changes to `tpt-nova-viz` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

### Added
- Root facade crate for the workspace, depending on every `tpt-nova-viz-*` subsystem.

### Not yet included
- Re-exports of the subsystem crates and per-subsystem feature flags (TODO Phase 8).
- Registration of components, systems and drivers with tpt-nova.
