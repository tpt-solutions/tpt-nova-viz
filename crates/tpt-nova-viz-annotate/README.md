# tpt-nova-viz-annotate

3D annotations for [tpt-nova-viz](../../README.md): text, arrows, callouts, clouds and polylines, organised in layers.

## Features

- **Kinds**: `Text` (with billboard orientation), `Arrow`, `Callout`, `Cloud`, `Polyline`.
- **Editing**: create, edit and delete through a command API (`AnnotationCommand`, `annotation_input_system`). Locked annotations cannot be edited or deleted until `set_annotation_locked` unlocks them.
- **Layers**: visibility and locking per layer through `annotation_layer_system`.
- **Markup geometry**: arrow heads, callout leaders, polylines and cloud outlines as line segments (`annotation_segments`).
- **Overlay**: `render_annotation` draws those segments into an RGBA image with a world-to-screen projection. Hidden annotations draw nothing.
- **Text layout**: word wrap through `AnnotationLayoutDriver` (`WordWrapLayout`).
- **Labels**: `rasterize` renders text with the bundled Roboto font (OFL 1.1, see `assets/`). `draw_label_at` draws it screen-aligned above a 3D anchor, so it always faces the camera. Labels are drawn on the CPU per call, with no glyph atlas, and ignore depth.
- **Export**: JSON (`export_json`) and XML (`export_xml`).

## Not yet implemented

- Text in the overlay from `render_annotation`: `Text` annotations still produce no markup. Labels are drawn with `draw_label_at`.
- A glyph atlas or cache. Labels are rasterised on each call.
- Depth-tested rendering: lines from `render_annotation` ignore depth. Labels can be depth-tested with `draw_label_at_depth`, which hides a label whose anchor is certainly behind solid geometry (conservative, anchor only).
- Callout elbow routing.
- The `annotation_render_driver`.

Tracked in [TODO.md](../../TODO.md) under Phase 4.

## Testing

```sh
cargo test -p tpt-nova-viz-annotate
```

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
