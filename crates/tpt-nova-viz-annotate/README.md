# tpt-nova-viz-annotate

3D annotations for [tpt-nova-viz](../../README.md): text, arrows, callouts, clouds and polylines, organised in layers.

## Features

- **Kinds**: `Text` (with billboard orientation), `Arrow`, `Callout`, `Cloud`, `Polyline`.
- **Editing**: create, edit and delete through a command API (`AnnotationCommand`, `annotation_input_system`). Locked annotations cannot be edited or deleted until `set_annotation_locked` unlocks them.
- **Layers**: visibility and locking per layer through `annotation_layer_system`.
- **Markup geometry**: arrow heads, callout leaders, polylines and cloud outlines as line segments (`annotation_segments`).
- **CPU overlay**: `render_annotation` draws those segments into an RGBA image with a world-to-screen projection. `render_annotation_occluded` also hides segments behind solid geometry, conservatively, using an occlusion map. Hidden annotations draw nothing.
- **Text layout**: word wrap through `AnnotationLayoutDriver` (`WordWrapLayout`).
- **CPU labels**: `rasterize` renders text with the bundled Roboto font (OFL 1.1, see `assets/`). `draw_label_at` draws it screen-aligned above a 3D anchor, so it always faces the camera. `draw_label_at_depth` hides a label whose anchor is certainly behind solid geometry. CPU labels are rasterised on each call.
- **GPU text** (feature `render`): `TextAtlas` packs glyphs once and keeps them for later frames. Each glyph is stored as coverage (`CoverageGlyphDriver`) or as a signed distance field (`DistanceFieldGlyphDriver`, via `distance_field`), so it keeps smooth edges when scaled. `text_glyphs` and `annotation_text_glyphs` produce `ScreenGlyph`s, and `render_glyph_atlas` exports the atlas to the renderer.
- **GPU overlay** (feature `render`): `annotation_scene_lines` gives the annotation lines as scene lines, and `annotation_render_system` draws lines and text in the same pass as the scene's triangles. The depth buffer therefore hides any part that is behind solid geometry.
- **Export**: JSON (`export_json`) and XML (`export_xml`).

## Not yet implemented

- Text in the CPU overlay from `render_annotation`: `Text` annotations still produce no segments. Use `draw_label_at` or the GPU text path.
- CPU labels are rasterised on each call. Only the GPU path uses the glyph atlas.
- Depth-tested CPU lines: `render_annotation` ignores depth, and `render_annotation_occluded` is only conservative. The GPU path is exact.
- Callout elbow routing.
- The `annotation_render_driver` as a registered `Driver`. The glyph-storage choice is a trait, `AnnotationRenderDriver`, that is picked when an atlas is created.

Tracked in [TODO.md](../../TODO.md) under Phase 4.

## Usage

Annotations are components in a `tpt-nova-ecs` world, and every change goes through a layer that can be locked:

```rust
use tpt_nova_ecs::World;
use tpt_nova_viz_annotate::{
    add_layer, create_annotation, export_json, AnnotationKind, AnnotationStyle, LineStyle,
};
use tpt_nova_viz_core::{Color, DVec3};

let mut world = World::new();
let layer = add_layer(&mut world, "review");

create_annotation(
    &mut world,
    layer,
    AnnotationKind::Callout {
        target: DVec3::new(0.25, 0.0, 0.0), // metres
        line_style: LineStyle::Dashed,
    },
    DVec3::new(0.0, 0.0, 0.0),
    "span",
    AnnotationStyle { color: Color::rgb(1.0, 0.2, 0.2), ..Default::default() },
)
.expect("layer is unlocked");

let json = export_json(&world).expect("serialisable");
```

Create, edit and delete return an error when the layer is locked, so review layers can be frozen. `export_xml` writes the same records as XML.

## Testing

```sh
cargo test -p tpt-nova-viz-annotate
```

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
