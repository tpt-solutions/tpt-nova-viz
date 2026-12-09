// SPDX-License-Identifier: MIT OR Apache-2.0
//! GPU tests. Each one skips (and says so on stderr) when no adapter is available.
use tpt_nova_viz_core::{DVec3, ViewParams};
use tpt_nova_viz_render::{GpuRenderer, Scene, SceneLine, ScenePoint, SceneTriangle};

const BG: [u8; 4] = [10, 20, 30, 255];

/// Serialises the GPU tests in this binary. Running many devices at once in one process stalled
/// the driver intermittently, so each test holds this lock while it owns its renderer.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A renderer that holds the serial lock for as long as it lives.
struct Serial {
    _guard: std::sync::MutexGuard<'static, ()>,
    gpu: GpuRenderer,
}

impl std::ops::Deref for Serial {
    type Target = GpuRenderer;
    fn deref(&self) -> &GpuRenderer {
        &self.gpu
    }
}

impl std::ops::DerefMut for Serial {
    fn deref_mut(&mut self) -> &mut GpuRenderer {
        &mut self.gpu
    }
}

fn renderer() -> Option<Serial> {
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    tpt_nova_viz_render::gpu_for_test("render gpu test").map(|gpu| Serial { _guard: guard, gpu })
}

/// A perspective camera at `eye` looking at `target`, with GL-style projection like the
/// camera crate uses.
fn camera(eye: DVec3, target: DVec3) -> ViewParams {
    let view = tpt_nova_viz_core::compat::look_at_rh(eye, target, DVec3::Y);
    let proj = tpt_nova_viz_core::compat::perspective_rh_gl(1.0, 1.0, 0.1, 100.0);
    ViewParams {
        eye,
        view_proj: proj * view,
        fov_y: 1.0,
        viewport_height_px: 64.0,
    }
}

fn scene(background: [u8; 4]) -> Scene {
    Scene {
        background,
        ..Default::default()
    }
}

fn count_not(img: &tpt_nova_viz_core::RgbaImage, colour: [u8; 4]) -> Vec<[u8; 4]> {
    img.pixels
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .filter(|p| *p != colour)
        .collect()
}

#[test]
fn empty_scene_is_the_background() {
    let Some(mut r) = renderer() else { return };
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let img = r.render(&scene(BG), &cam, 32, 32).unwrap();
    assert_eq!((img.width, img.height), (32, 32));
    assert_eq!(img.pixels.len(), 32 * 32 * 4);
    assert!(count_not(&img, BG).is_empty());
}

#[test]
fn point_is_drawn_in_its_exact_colour() {
    let Some(mut r) = renderer() else { return };
    let mut s = scene(BG);
    s.points.push(ScenePoint {
        position: DVec3::ZERO,
        color: [255, 0, 0, 255],
        size: 1.0,
    });
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let img = r.render(&s, &cam, 64, 64).unwrap();
    let drawn = count_not(&img, BG);
    assert!(!drawn.is_empty(), "the point is visible");
    assert!(
        drawn.iter().all(|p| *p == [255, 0, 0, 255]),
        "unlit points keep their colour"
    );
}

#[test]
fn line_covers_its_row_with_no_stray_pixels() {
    let Some(mut r) = renderer() else { return };
    let mut s = scene(BG);
    s.lines.push(SceneLine {
        a: DVec3::new(-1.0, 0.0, 0.0),
        b: DVec3::new(1.0, 0.0, 0.0),
        color: [0, 255, 0, 255],
    });
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let img = r.render(&s, &cam, 64, 64).unwrap();
    let drawn = count_not(&img, BG);
    assert!(
        drawn.len() >= 20,
        "a line across the frame covers many pixels: {}",
        drawn.len()
    );
    assert!(drawn.iter().all(|p| *p == [0, 255, 0, 255]));
}

#[test]
fn flat_triangle_is_lit_by_the_fixed_light() {
    let Some(mut r) = renderer() else { return };
    let colour = [200u8, 100, 50, 255];
    let mut s = scene(BG);
    s.triangles.push(SceneTriangle {
        corners: [
            DVec3::new(-2.0, -2.0, 0.0),
            DVec3::new(2.0, -2.0, 0.0),
            DVec3::new(0.0, 2.0, 0.0),
        ],
        color: colour,
        metallic: 0.0,
        roughness: 0.5,
    });
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let img = r.render(&s, &cam, 64, 64).unwrap();
    let centre = img.get(32, 40);
    assert_ne!(centre, BG, "the triangle covers the centre");
    // Normal is +Z (counter-clockwise seen from the camera). The shader's light is
    // normalize(0.3, 0.5, 1.0), so the shade is 0.25 + 0.75 * |n . l|.
    let l = DVec3::new(0.3, 0.5, 1.0).normalize();
    let shade = 0.25 + 0.75 * l.z;
    for c in 0..3 {
        let expected = (f64::from(colour[c]) * shade).round();
        assert!(
            (f64::from(centre[c]) - expected).abs() <= 2.0,
            "channel {c}: got {}, expected about {expected}",
            centre[c]
        );
    }
    assert_eq!(centre[3], 255);
}

#[test]
fn nearer_triangle_wins_the_depth_test() {
    let Some(mut r) = renderer() else { return };
    let quad = |z: f64, colour: [u8; 4]| SceneTriangle {
        corners: [
            DVec3::new(-2.0, -2.0, z),
            DVec3::new(2.0, -2.0, z),
            DVec3::new(0.0, 2.0, z),
        ],
        color: colour,
        metallic: 0.0,
        roughness: 0.5,
    };
    let mut s = scene(BG);
    // Blue is behind (z = -1); red is in front (z = 1). Both cover the centre.
    s.triangles.push(quad(-1.0, [0, 0, 255, 255]));
    s.triangles.push(quad(1.0, [255, 0, 0, 255]));
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let img = r.render(&s, &cam, 64, 64).unwrap();
    let centre = img.get(32, 40);
    assert!(
        centre[0] > centre[2] + 100,
        "red (near) hides blue (far): {centre:?}"
    );
}

#[test]
fn large_offsets_keep_relative_positions() {
    let Some(mut r) = renderer() else { return };
    // The eye and a point 1,000 km from the origin, half a metre apart.
    let far = 1.0e6;
    let eye = DVec3::new(far, 0.0, 5.0);
    let target = DVec3::new(far, 0.0, 0.0);
    let mut s = scene(BG);
    s.points.push(ScenePoint {
        position: DVec3::new(far + 0.5, 0.0, 0.0),
        color: [255, 0, 0, 255],
        size: 1.0,
    });
    let img = r.render(&s, &camera(eye, target), 64, 64).unwrap();
    assert!(
        !count_not(&img, BG).is_empty(),
        "a point half a metre from the eye is visible at 1,000 km"
    );
}

#[test]
fn size_changes_rebuild_the_target() {
    let Some(mut r) = renderer() else { return };
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let a = r.render(&scene(BG), &cam, 16, 8).unwrap();
    assert_eq!((a.width, a.height, a.pixels.len()), (16, 8, 16 * 8 * 4));
    let b = r.render(&scene(BG), &cam, 40, 24).unwrap();
    assert_eq!((b.width, b.height, b.pixels.len()), (40, 24, 40 * 24 * 4));
}

#[test]
fn zero_size_is_rejected() {
    let Some(mut r) = renderer() else { return };
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    assert!(r.render(&scene(BG), &cam, 0, 8).is_err());
}

#[test]
fn large_point_is_a_square_of_pixels() {
    let Some(mut r) = renderer() else { return };
    let mut s = scene(BG);
    s.points.push(ScenePoint {
        position: DVec3::ZERO,
        color: [0, 0, 255, 255],
        size: 8.0,
    });
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let img = r.render(&s, &cam, 64, 64).unwrap();
    let drawn = count_not(&img, BG);
    assert!(
        drawn.len() >= 30,
        "an 8 px sprite covers a disc: {}",
        drawn.len()
    );
    assert!(
        drawn.len() < 64,
        "the disc leaves the square corners empty: {}",
        drawn.len()
    );
    assert!(drawn.iter().all(|p| *p == [0, 0, 255, 255]));
}

fn grid_points(origin: DVec3, size: f32) -> Vec<ScenePoint> {
    (0..16)
        .map(|i| ScenePoint {
            position: origin + DVec3::new((i % 4) as f64 * 0.5, (i / 4) as f64 * 0.5, 0.0),
            color: [255, 0, 0, 255],
            size,
        })
        .collect()
}

#[test]
fn cached_chunk_draws_the_same_image_as_immediate_points() {
    let Some(mut r) = renderer() else { return };
    for size in [1.0f32, 3.0] {
        let origin = DVec3::new(1000.0, -2000.0, 3000.0);
        let pts = grid_points(origin, size);
        let cam = camera(
            origin + DVec3::new(0.5, 0.5, 6.0),
            origin + DVec3::new(0.5, 0.5, 0.0),
        );
        let mut immediate = scene(BG);
        immediate.points = pts.clone();
        let a = r.render(&immediate, &cam, 64, 64).unwrap();
        let b = r
            .render_with_chunks(&scene(BG), &[(100 + size as u64, &pts)], &cam, 64, 64)
            .unwrap();
        assert!(!count_not(&a, BG).is_empty(), "size {size}: nothing drawn");
        assert_eq!(
            a.pixels, b.pixels,
            "size {size}: cached and immediate differ"
        );
    }
}

#[test]
fn cached_chunk_is_reused_and_moves_with_the_eye() {
    let Some(mut r) = renderer() else { return };
    let origin = DVec3::new(-500.0, 40.0, 0.0);
    let pts = grid_points(origin, 1.0);
    let before = r.cache_stats();
    let cam_a = camera(
        origin + DVec3::new(0.5, 0.5, 6.0),
        origin + DVec3::new(0.5, 0.5, 0.0),
    );
    let a = r
        .render_with_chunks(&scene(BG), &[(42, &pts)], &cam_a, 48, 48)
        .unwrap();
    assert_eq!(r.cache_stats().chunks, before.chunks + 1);
    // Same key, no points passed: the buffers are reused.
    let cam_b = camera(
        origin + DVec3::new(0.5, 0.5, 6.0),
        origin + DVec3::new(0.5, 0.5, 0.0),
    );
    let b = r
        .render_with_chunks(&scene(BG), &[(42, &[])], &cam_b, 48, 48)
        .unwrap();
    assert_eq!(a.pixels, b.pixels, "reused chunk draws the same frame");
    assert_eq!(r.cache_stats().chunks, before.chunks + 1);
    // Moving the eye sideways still shows the points at the right place.
    let cam_c = camera(
        origin + DVec3::new(3.0, 0.5, 6.0),
        origin + DVec3::new(0.5, 0.5, 0.0),
    );
    let c = r
        .render_with_chunks(&scene(BG), &[(42, &[])], &cam_c, 48, 48)
        .unwrap();
    assert_ne!(
        a.pixels, c.pixels,
        "the view changed, so the frame must too"
    );
    assert!(!count_not(&c, BG).is_empty());
}

#[test]
fn budget_evicts_chunks_not_used_this_frame() {
    let Some(mut r) = renderer() else { return };
    let cam = camera(DVec3::new(0.0, 0.0, 6.0), DVec3::ZERO);
    let a = grid_points(DVec3::ZERO, 1.0);
    let b = grid_points(DVec3::new(10.0, 0.0, 0.0), 1.0);
    // Each chunk is 16 small points at 60 bytes each (a vertex is 15 f32). A budget of one
    // chunk keeps only the chunk used in the latest frame.
    let one_chunk = 16 * 60;
    r.set_point_budget(one_chunk);
    r.render_with_chunks(&scene(BG), &[(1, &a)], &cam, 32, 32)
        .unwrap();
    r.render_with_chunks(&scene(BG), &[(2, &b)], &cam, 32, 32)
        .unwrap();
    let stats = r.cache_stats();
    assert_eq!(stats.chunks, 1, "{stats:?}");
    assert!(stats.bytes <= one_chunk, "{stats:?}");
    // A frame that needs both keeps both, even though that exceeds the budget.
    r.render_with_chunks(&scene(BG), &[(1, &a), (2, &b)], &cam, 32, 32)
        .unwrap();
    assert_eq!(r.cache_stats().chunks, 2);
}

/// The Cook-Torrance GGX model in f64, written to match the CPU `PbrModel` and the shader.
fn pbr_reference(
    base: [f64; 3],
    metallic: f64,
    roughness: f64,
    n: [f64; 3],
    l: [f64; 3],
    v: [f64; 3],
) -> [f64; 3] {
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let norm = |a: [f64; 3]| {
        let len = dot(a, a).sqrt();
        [a[0] / len, a[1] / len, a[2] / len]
    };
    let ndl = dot(n, l).max(0.0);
    if ndl == 0.0 {
        return [0.0; 3];
    }
    let ndv = dot(n, v).max(1e-4);
    let h = norm([l[0] + v[0], l[1] + v[1], l[2] + v[2]]);
    let ndh = dot(n, h).max(0.0);
    let vdh = dot(v, h).max(0.0);
    let r = roughness.clamp(0.02, 1.0);
    let a = r * r;
    let a2 = a * a;
    let denom = ndh * ndh * (a2 - 1.0) + 1.0;
    let d = a2 / (std::f64::consts::PI * denom * denom);
    let k = (r + 1.0).powi(2) / 8.0;
    let g = (ndl / (ndl * (1.0 - k) + k)) * (ndv / (ndv * (1.0 - k) + k));
    let m = metallic.clamp(0.0, 1.0);
    let mut out = [0.0; 3];
    for c in 0..3 {
        let f0 = 0.04 * (1.0 - m) + base[c] * m;
        let fresnel = f0 + (1.0 - f0) * (1.0 - vdh).powi(5);
        let spec = fresnel * (d * g / (4.0 * ndl * ndv));
        let diff = (1.0 - fresnel) * (1.0 - m) * base[c] / std::f64::consts::PI;
        out[c] = ((diff + spec) * ndl * std::f64::consts::PI).clamp(0.0, 1.0);
    }
    out
}

fn pbr_scene(shading: tpt_nova_viz_render::Shading, metallic: f32, roughness: f32) -> Scene {
    let colour = [204, 51, 51, 255];
    let mut s = scene(BG);
    s.shading = shading;
    s.triangles.push(SceneTriangle {
        corners: [
            DVec3::new(-5.0, -5.0, 0.0),
            DVec3::new(5.0, -5.0, 0.0),
            DVec3::new(0.0, 5.0, 0.0),
        ],
        color: colour,
        metallic,
        roughness,
    });
    s
}

#[test]
fn pbr_pixel_matches_the_cook_torrance_reference() {
    let Some(mut r) = renderer() else { return };
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let base = [204.0 / 255.0, 51.0 / 255.0, 51.0 / 255.0];
    let light = {
        let v = [0.3f64, 0.5, 1.0];
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / len, v[1] / len, v[2] / len]
    };
    for (metallic, roughness) in [(0.0f32, 0.5f32), (1.0, 0.3)] {
        let img = r
            .render(
                &pbr_scene(tpt_nova_viz_render::Shading::Pbr, metallic, roughness),
                &cam,
                64,
                64,
            )
            .unwrap();
        let i = (32 * 64 + 32) * 4;
        let got = [img.pixels[i], img.pixels[i + 1], img.pixels[i + 2]];
        let want = pbr_reference(
            base,
            f64::from(metallic),
            f64::from(roughness),
            [0.0, 0.0, 1.0],
            light,
            [0.0, 0.0, 1.0],
        )
        .map(|c| (c * 255.0).round() as u8);
        for c in 0..3 {
            let diff = (i32::from(got[c]) - i32::from(want[c])).abs();
            assert!(
                diff <= 6,
                "metallic {metallic} roughness {roughness}: got {got:?}, want {want:?}"
            );
        }
    }
}

#[test]
fn pbr_is_not_the_same_as_lambert() {
    let Some(mut r) = renderer() else { return };
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let lambert = r
        .render(&pbr_scene(Default::default(), 0.0, 0.5), &cam, 64, 64)
        .unwrap();
    let pbr = r
        .render(
            &pbr_scene(tpt_nova_viz_render::Shading::Pbr, 0.0, 0.5),
            &cam,
            64,
            64,
        )
        .unwrap();
    assert_ne!(lambert.pixels, pbr.pixels);
}

#[test]
fn render_into_a_target_draws_the_same_frame_as_render() {
    let Some(mut r) = renderer() else { return };
    let mut s = scene(BG);
    s.points.push(ScenePoint {
        position: DVec3::ZERO,
        color: [255, 0, 0, 255],
        size: 3.0,
    });
    s.lines.push(SceneLine {
        a: DVec3::new(-1.0, 1.0, 0.0),
        b: DVec3::new(1.0, 1.0, 0.0),
        color: [0, 255, 0, 255],
    });
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let expected = r.render(&s, &cam, 48, 40).unwrap();

    let target = r.create_render_target(48, 40).unwrap();
    assert_eq!((target.width(), target.height()), (48, 40));
    r.render_into(&target, &s, &[], &cam);
    let actual = r.read_target(&target).unwrap();
    assert_eq!(actual.pixels, expected.pixels);
    assert!(!count_not(&actual, BG).is_empty());
}

#[test]
fn zero_sized_render_target_is_rejected() {
    let Some(r) = renderer() else { return };
    assert!(r.create_render_target(0, 8).is_err());
}

/// A 4 by 4 atlas whose top-left 2 by 2 texels are fully covered.
fn solid_atlas() -> tpt_nova_viz_render::GlyphAtlas {
    let mut coverage = vec![0u8; 16];
    for y in 0..2 {
        for x in 0..2 {
            coverage[y * 4 + x] = 255;
        }
    }
    tpt_nova_viz_render::GlyphAtlas {
        width: 4,
        height: 4,
        coverage,
        distance_field: false,
    }
}

fn glyph_at(anchor: DVec3, color: [u8; 4]) -> tpt_nova_viz_render::ScreenGlyph {
    tpt_nova_viz_render::ScreenGlyph {
        anchor,
        offset: [0.0, 0.0],
        size: [2.0, 2.0],
        atlas_origin: [0.0, 0.0],
        color,
    }
}

#[test]
fn glyph_is_drawn_from_the_atlas_at_its_anchor() {
    let Some(mut r) = renderer() else { return };
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let red = [255, 0, 0, 255];
    let mut s = scene(BG);
    s.glyphs.push(glyph_at(DVec3::ZERO, red));
    s.glyph_atlas = Some(solid_atlas());
    let img = r.render(&s, &cam, 32, 32).unwrap();
    // The anchor projects to the centre, so the 2 by 2 glyph covers pixels 16..18 square.
    let red_pixels = img
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| **p == red)
        .count();
    assert_eq!(red_pixels, 4);
}

#[test]
fn glyph_is_hidden_by_a_wall_in_front_of_its_anchor() {
    let Some(mut r) = renderer() else { return };
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let red = [255, 0, 0, 255];
    let grey = [90, 90, 90, 255];
    let mut s = scene(BG);
    let corner = |x: f64, y: f64| DVec3::new(x, y, 1.0);
    for corners in [
        [
            corner(-10.0, -10.0),
            corner(10.0, -10.0),
            corner(10.0, 10.0),
        ],
        [
            corner(-10.0, -10.0),
            corner(10.0, 10.0),
            corner(-10.0, 10.0),
        ],
    ] {
        s.triangles.push(SceneTriangle {
            corners,
            color: grey,
            metallic: 0.0,
            roughness: 1.0,
        });
    }
    s.glyphs.push(glyph_at(DVec3::ZERO, red));
    s.glyph_atlas = Some(solid_atlas());
    let img = r.render(&s, &cam, 32, 32).unwrap();
    assert_eq!(
        img.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| **p == red)
            .count(),
        0
    );
}

#[test]
fn glyph_behind_the_eye_and_glyph_without_an_atlas_are_not_drawn() {
    let Some(mut r) = renderer() else { return };
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let red = [255, 0, 0, 255];
    let count = |img: &tpt_nova_viz_core::RgbaImage| {
        img.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| **p == red)
            .count()
    };

    // Anchor behind the eye: skipped on the CPU.
    let mut behind = scene(BG);
    behind
        .glyphs
        .push(glyph_at(DVec3::new(0.0, 0.0, 10.0), red));
    behind.glyph_atlas = Some(solid_atlas());
    assert_eq!(count(&r.render(&behind, &cam, 32, 32).unwrap()), 0);

    // No atlas: nothing to read, so nothing is drawn.
    let mut bare = scene(BG);
    bare.glyphs.push(glyph_at(DVec3::ZERO, red));
    assert_eq!(count(&r.render(&bare, &cam, 32, 32).unwrap()), 0);
}

/// A 4 by 4 atlas filled with one texel value, read as coverage or as a distance field.
fn filled_atlas(value: u8, distance_field: bool) -> tpt_nova_viz_render::GlyphAtlas {
    tpt_nova_viz_render::GlyphAtlas {
        width: 4,
        height: 4,
        coverage: vec![value; 16],
        distance_field,
    }
}

/// The red channel of the centre pixel of a glyph drawn in red over black.
fn centre_red(r: &mut GpuRenderer, atlas: tpt_nova_viz_render::GlyphAtlas) -> u8 {
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let mut s = scene([0, 0, 0, 255]);
    s.glyphs.push(glyph_at(DVec3::ZERO, [255, 0, 0, 255]));
    s.glyph_atlas = Some(atlas);
    let img = r.render(&s, &cam, 32, 32).unwrap();
    img.get(16, 16)[0]
}

#[test]
fn distance_field_glyph_edge_is_opaque_where_coverage_is_partial() {
    let Some(mut r) = renderer() else { return };
    // Texel value 230 is 90% coverage. A coverage glyph draws it 90% opaque; a distance-field
    // glyph reads 230 as inside the edge and draws it opaque.
    let coverage = centre_red(&mut r, filled_atlas(230, false));
    assert!(coverage > 200 && coverage < 240, "coverage drew {coverage}");
    assert_eq!(centre_red(&mut r, filled_atlas(230, true)), 255);
}

#[test]
fn distance_field_glyph_outside_the_edge_is_not_drawn() {
    let Some(mut r) = renderer() else { return };
    // Texel value 26 is 0.1 of the way to the edge from outside: nothing is drawn.
    assert_eq!(centre_red(&mut r, filled_atlas(26, true)), 0);
}

#[test]
fn screen_triangle_is_drawn_at_its_anchor_offset() {
    let Some(mut r) = renderer() else { return };
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let red = [255, 0, 0, 255];
    let mut s = scene(BG);
    // A right triangle with its right angle at the anchor's top-left, in pixels from the anchor.
    s.screen_triangles
        .push(tpt_nova_viz_render::ScreenTriangle {
            anchor: DVec3::ZERO,
            corners: [[-6.0, -6.0], [6.0, -6.0], [-6.0, 6.0]],
            color: red,
        });
    let img = r.render(&s, &cam, 32, 32).unwrap();
    // Offset (-3, -3) from the anchor at pixel (16, 16) is inside the triangle, and offset (4, 4)
    // is past its hypotenuse.
    assert_eq!(img.get(13, 13), red);
    assert_eq!(img.get(20, 20), BG);
    let red_pixels = img
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| **p == red)
        .count();
    // The triangle covers half of a 12 by 12 square.
    assert!((60..=84).contains(&red_pixels), "{red_pixels}");
}

#[test]
fn screen_triangle_behind_the_eye_is_not_drawn() {
    let Some(mut r) = renderer() else { return };
    let cam = camera(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let mut s = scene(BG);
    s.screen_triangles
        .push(tpt_nova_viz_render::ScreenTriangle {
            anchor: DVec3::new(0.0, 0.0, 10.0),
            corners: [[-6.0, -6.0], [6.0, -6.0], [-6.0, 6.0]],
            color: [255, 0, 0, 255],
        });
    let img = r.render(&s, &cam, 32, 32).unwrap();
    assert!(count_not(&img, BG).is_empty());
}
