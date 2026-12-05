# tpt-nova-viz-annotate

3D annotations for [tpt-nova-viz](../../README.md): text, arrows, callouts, clouds and polylines, organised in layers.

## Features

- **Kinds**: `Text` (with billboard orientation), `Arrow`, `Callout`, `Cloud`, `Polyline`.
- **Editing**: create, edit and delete through a command API (`AnnotationCommand`, `annotation_input_system`). Locked annotations cannot be edited or deleted until `set_annotation_locked` unlocks them.
- **Layers**: visibility and locking per layer through `annotation_layer_system`.
- **Markup geometry**: arrow heads, callout leaders, polylines and cloud outlines as line segments (`annotation_segments`).
- **Overlay**: `render_annotation` draws those segments into an RGBA image with a world-to-screen projection. Hidden annotations draw nothing.
- **Text layout**: word wrap through `AnnotationLayoutDriver` (`WordWrapLayout`).
- **Export**: JSON (`export_json`) and XML (`export_xml`).

## Not yet implemented

- Text drawing (needs a font and glyph atlas), so `Text` annotations produce no overlay.
- Depth-tested rendering: the overlay ignores depth.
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
