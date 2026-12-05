# tpt-nova-viz-annotate

3D annotations for [tpt-nova-viz](../../README.md): text labels, arrows, callouts, cloud outlines and polylines, organised in layers with visibility and locking, and exported as JSON or XML.

Typical uses are review markup on engineering models, site notes on survey data, and labelled callouts for inspection reports.

## Status

Annotation data, editing rules, markup geometry, text layout and export are implemented and tested. Drawing annotations is not: there is no text atlas and no depth-tested rendering yet, so the crate produces the geometry a renderer needs but does not draw it. Its unit suite currently has one failing test, `ops::tests::create_edit_lock_delete_cycle`.

## Features

**Annotation kinds and style**

- `AnnotationKind` covers text, arrows, callouts, clouds and polylines.
- `AnnotationStyle` and `LineStyle` control appearance. `AnnotationStyle` serialises colours through `Color`.

**Editing**

- `create_annotation` places an annotation in a layer at a position.
- `edit_annotation` changes an existing annotation. `delete_annotation` removes one.
- `set_annotation_locked` locks an annotation against edits. The lock is enforced by create, edit and delete, and returns an `AnnotationError` when violated.
- `annotation_input_system` routes create, edit and delete commands (`AnnotationCommand`) from input.

**Layers**

- `add_layer` creates a named layer, and `layer_entity` finds one by name.
- `annotation_layer_system` applies layer visibility and locking to the annotations in each layer.

**Markup geometry**

- `arrow_segments`: an arrow from a start point to a target, as line segments.
- `callout_segments`: a leader line through an elbow point to a target.
- `polyline_segments`: an open or closed polyline.
- `cloud_segments`: a revision-cloud outline with configurable segment count and bulge.
- `billboard_orientation`: a quaternion that turns text to face the eye.

**Text layout**

- `AnnotationLayoutDriver` is the layout trait, and `WordWrapLayout` is the built-in implementation that wraps text to a width.

**Export**

- `export_json` and `export_xml` serialise all annotations in a `World`. Each annotation is written as an `AnnotationRecord`.

## Not yet implemented

- Text atlas or SDF text rendering (`annotation_render_driver`).
- Depth-tested drawing of annotations (`annotation_render_system`).

Tracked in [TODO.md](../../TODO.md) under Phase 4.

## Installation

Not yet published to crates.io:

```toml
[dependencies]
tpt-nova-viz-annotate = { git = "https://github.com/tpt-solutions/tpt-nova-viz" }
```

## Usage

Geometry helpers are pure functions and need no world:

```rust
use tpt_nova_viz_annotate::{arrow_segments, polyline_segments};
use tpt_nova_viz_core::DVec3;

fn main() {
    let square = [
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(1.0, 0.0, 0.0),
        DVec3::new(1.0, 1.0, 0.0),
        DVec3::new(0.0, 1.0, 0.0),
    ];
    let outline = polyline_segments(&square, true); // closed: 4 segments
    println!("{} outline segments", outline.len());
}
```

Editing and export operate on an ECS `World` from `tpt-nova-ecs`, through `add_layer`, `create_annotation`, and `export_json`.

## Key types

| Type | Role |
|---|---|
| `Annotation`, `AnnotationId` | An annotation and its stable identifier |
| `AnnotationKind`, `AnnotationStyle`, `LineStyle` | What it is and how it looks |
| `AnnotationLayer` | Named layer with visibility and lock state |
| `AnnotationCommand`, `AnnotationState`, `AnnotationIds` | Input commands and ID bookkeeping |
| `AnnotationRecord` | Serialised form used by the exporters |
| `AnnotationLayoutDriver`, `WordWrapLayout` | Text layout |
| `AnnotationError` | Errors from editing and locking |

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
