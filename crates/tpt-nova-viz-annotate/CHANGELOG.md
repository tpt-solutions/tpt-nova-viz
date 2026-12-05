# Changelog

All notable changes to `tpt-nova-viz-annotate` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

### Added
- `Annotation`, `AnnotationId`, `AnnotationKind`, `AnnotationStyle`, `AnnotationLayer` and
  `LineStyle` components.
- Create, edit and delete with lock enforcement (`create_annotation`, `edit_annotation`,
  `set_annotation_locked`, `delete_annotation`). Errors are reported as `AnnotationError`.
- Layers with visibility and locking (`add_layer`, `layer_entity`, `annotation_layer_system`).
- Billboard orientation towards the eye (`billboard_orientation`).
- Markup geometry: arrows, callouts, polylines and cloud outlines (`arrow_segments`,
  `callout_segments`, `polyline_segments`, `cloud_segments`).
- Text wrapping through the `AnnotationLayoutDriver` trait and `WordWrapLayout`.
- JSON and XML export of annotations (`export_json`, `export_xml`, `AnnotationRecord`).
- `annotation_input_system` for create, edit and delete input.

### Not yet included
- Drawing of annotations: 3D text atlas, depth-tested rendering (`annotation_render_system`)
  and the `annotation_render_driver`.
