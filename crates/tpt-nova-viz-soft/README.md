# tpt-nova-viz-soft

CPU software renderer for [tpt-nova-viz](../../README.md). It draws points, lines, depth-tested triangles, screen-space triangles, text glyphs and volumes into an RGBA image, with no GPU, no shader compiler and no `unsafe` code.

This is the only renderer in the workspace. It is the default path for headless exports, CI, the desktop viewer (`tpt-nova-viz-ui`), and the point cloud, CAD and annotation `render` features. The optional Vulkan volume path in `tpt-nova-viz-gpu` is the one exception, and it is off by default.

This crate is `publish = false`. It is an internal dependency of `tpt-nova-viz-export`, `tpt-nova-viz-gui`, `tpt-nova-viz-ui` and the feature-gated render systems in the subsystem crates.

## Usage

```rust
use tpt_nova_viz_core::{DVec3, ViewParams};
use tpt_nova_viz_soft::{Scene, ScenePoint, SceneTriangle, Shading, SoftRenderer};

fn draw(view: &ViewParams) -> tpt_nova_viz_core::VizResult<tpt_nova_viz_core::RgbaImage> {
    let scene = Scene {
        background: [18, 18, 24, 255],
        points: vec![ScenePoint {
            position: DVec3::new(0.0, 0.0, 0.0),
            color: [255, 200, 40, 255],
            size: 4.0,
        }],
        triangles: vec![SceneTriangle {
            corners: [DVec3::X, DVec3::Y, DVec3::Z],
            color: [120, 160, 255, 255],
            metallic: 0.0,
            roughness: 0.5,
        }],
        shading: Shading::Pbr,
        ..Default::default()
    };
    SoftRenderer::new().render(&scene, view, 800, 600)
}
```

`render` allocates a new image. `render_into` draws into an existing `RgbaImage` and takes its size, which avoids reallocating for each frame.

## What it draws

Everything is drawn in one pass, in this order: triangles and points and lines, then screen-space triangles, then glyphs.

- **Points** (`ScenePoint`). A size of 1 or less is one pixel. Larger points are discs of that diameter. Points are never lit.
- **Lines** (`SceneLine`). One-pixel segments. No anti-aliasing and no dashes; the CPU overlays in the measure and annotate crates handle dashes.
- **Triangles** (`SceneTriangle`). Two-sided, depth-tested and shaded per triangle. `Shading::Lambert` uses a fixed light with an ambient term. `Shading::Pbr` is Cook-Torrance GGX with a fixed directional light and no ambient term, using each triangle's `metallic` and `roughness`. It is the same model as `PbrModel` in `tpt-nova-viz-cad`.
- **Screen triangles** (`ScreenTriangle`). Corners given in pixel offsets from a projected anchor, so vector text keeps its size on screen. Depth-tested, but they do not write depth.
- **Glyphs** (`ScreenGlyph` with a `GlyphAtlas`). Each glyph is a bitmap of coverage bytes, or a signed distance field when `distance_field` is set, drawn screen-aligned over a world point. Glyphs are depth-tested but do not write depth, so solid geometry hides them and they never hide each other.
- **Volumes** (`SoftRenderer::render_volume`). Front-to-back direct volume rendering with `RaycastParams` and a `RayView`. It uses the same sampling, window/level, lookup table, opacity correction and clip plane as the GPU shader in `tpt-nova-viz-render`. Rows are shared across threads, and the output does not depend on the thread count.

## Conventions

- Positions are world-space `DVec3`. Projection runs in `f64`, so large scenes keep their precision.
- The projection in `ViewParams` uses GL depth (-1..1). It is remapped to 0..1, with 0 on the near plane. The nearer surface wins the depth test.
- Pixel values are straight alpha. Glyphs and screen triangles blend over what is already drawn.
- A frame with no width or height is an error (`VizError`), not an empty image.

## Public types

| Item | Role |
|---|---|
| `SoftRenderer` | Stateless renderer: `new`, `render`, `render_into`, `render_volume`. |
| `Scene` | Everything one frame draws: `background`, `points`, `lines`, `triangles`, `shading`, `glyphs`, `glyph_atlas`, `screen_triangles`. |
| `ScenePoint`, `SceneLine`, `SceneTriangle` | World-space primitives. |
| `ScreenTriangle`, `ScreenGlyph`, `GlyphAtlas` | Screen-space primitives and their text atlas. |
| `Shading` | `Lambert` (default) or `Pbr`. |
| `RaycastParams`, `RayView` | Inputs to `render_volume`. |
| `new_image` | Creates an empty `RgbaImage`, rejecting zero sizes. |

## Testing

```sh
cargo test -p tpt-nova-viz-soft
```

The tests are in `tests/soft.rs` (points, lines, depth, PBR against a Cook-Torrance reference, glyphs, distance fields and screen triangles) and `tests/volume.rs` (opacity, clip planes, bad inputs and determinism). They need no GPU, so they run on any CI machine.

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) or the [facade crate](../tpt-nova-viz/README.md) for the full crate list.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
