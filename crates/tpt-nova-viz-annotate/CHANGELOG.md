# Changelog

All notable changes to `tpt-nova-viz-annotate` are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

## [0.1.0](https://github.com/tpt-solutions/tpt-nova-viz/releases/tag/tpt-nova-viz-annotate-v0.1.0) - 2026-12-09

### Other

- Use compat projections in annotate crate
- Add assembly diff, measurement history, PDF images and sample data
- Commit in-progress GPU, CAD and annotation work; add review follow-up tasks
- Update READMEs and changelogs to the current GPU, streaming and viewer state
- Wire annotate, CAD, pointcloud, and measure to GPU render systems
- Draw annotation text on the GPU from a glyph atlas
- Draw annotations on the GPU so the depth buffer hides them
- Cache rasterised label text for measurement values
- Hide annotation line overlays behind solid geometry
- Hide labels whose anchor is behind solid geometry
- Draw text labels with a bundled Roboto font
- Add GPU render crate, LAZ and E57 loaders, and volume isosurfaces
- Add tpt-nova-viz workspace crates, schemas, and project config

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
- CPU labels with the bundled Roboto font: `rasterize`, `draw_label`, `draw_label_at` and
  `draw_label_at_depth`, which hides a label whose anchor is behind solid geometry.
- CPU line overlay (`render_annotation`) and an occlusion-aware variant
  (`render_annotation_occluded`).
- JSON and XML export of annotations (`export_json`, `export_xml`, `AnnotationRecord`).
- `annotation_input_system` for create, edit and delete input.
- GPU text (feature `render`): `TextAtlas`, a shelf-packed atlas of glyphs that are never
  moved or evicted, with `GlyphMode` for coverage or distance fields.
- Signed distance fields (`distance_field`, `SPREAD`), so glyphs keep smooth edges when scaled.
- `AnnotationRenderDriver` with `CoverageGlyphDriver` and `DistanceFieldGlyphDriver`, which
  choose how glyphs are stored.
- GPU overlay (feature `render`): `annotation_scene_lines`, `annotation_text_glyphs`,
  `text_glyphs`, `render_glyph_atlas` and `annotation_render_system`. Annotation lines and text
  are drawn in the scene's own pass, so the depth buffer hides them behind solid geometry.

### Changed
- Annotation lines on the GPU are depth-tested with the scene's triangles. This replaces the
  conservative occlusion map for the GPU path.

### Not yet included
- Text in the CPU overlay (`render_annotation`): `Text` annotations still produce no segments.
- Depth-tested CPU lines. The GPU path is exact; the CPU path is conservative.
- Callout elbow routing.
- The annotation render driver as a registered `tpt_nova_drivers::Driver`.
