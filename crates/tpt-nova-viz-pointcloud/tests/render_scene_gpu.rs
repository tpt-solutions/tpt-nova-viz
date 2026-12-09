//! Streams a cloud, builds its render scene and draws it on the GPU. Needs the `render`
//! feature and a GPU adapter; prints a note and passes without one.
#![cfg(feature = "render")]

use tpt_nova_ecs::World;
use tpt_nova_viz_core::{Aabb, Color, DMat4, DVec3, ViewParams};
use tpt_nova_viz_pointcloud::{
    occluders_from_scene, pointcloud_chunks, pointcloud_cleanup_system, pointcloud_lod_system,
    pointcloud_render_system, pointcloud_scene, pointcloud_scene_occluded,
    pointcloud_stream_system, ChunkStore, ChunkStreamer, ColorMode, LodSettings, Octree, Point,
    PointCloud, PointCloudSource, StreamState,
};
use tpt_nova_viz_render::{Scene, ScenePoint, SceneTriangle};

const RED: [u8; 4] = [255, 0, 0, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

#[test]
fn streamed_cloud_draws_its_colour_on_the_gpu() {
    let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("streamed cloud GPU test") else {
        return;
    };

    let pts: Vec<Point> = (0..400)
        .map(|i| Point::at(DVec3::new((i % 20) as f64, (i / 20) as f64, 0.0)))
        .collect();
    let octree = Octree::build(pts, 16, 8).unwrap();
    let dir = unique_dir("tpt-scene-gpu");
    let _ = std::fs::remove_dir_all(&dir);
    let store = ChunkStore::open(dir).unwrap();

    let mut world = World::new();
    let entity = world.spawn();
    world.add_component(
        entity,
        PointCloud {
            source: PointCloudSource::Stream {
                uri: "test://grid".into(),
            },
            total_points: 400,
            bounds: Aabb::new(DVec3::ZERO, DVec3::new(19.0, 19.0, 0.0)),
            color_mode: ColorMode::Uniform(Color::rgb(1.0, 0.0, 0.0)),
            point_size: 2.0,
            loaded_chunks: Default::default(),
        },
    );
    let mut streamer = ChunkStreamer::new(10_000, 1_000);
    streamer.insert(
        entity,
        StreamState::new(octree, LodSettings::default(), store).unwrap(),
    );
    world.add_resource(streamer);

    let eye = DVec3::new(10.0, 10.0, 60.0);
    let view_proj = tpt_nova_viz_core::compat::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e4)
        * tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::new(10.0, 10.0, 0.0), DVec3::Y);
    let view = ViewParams {
        eye,
        view_proj,
        fov_y: 60f64.to_radians(),
        viewport_height_px: 128.0,
    };
    world.add_resource(view);

    pointcloud_lod_system(&mut world);
    pointcloud_stream_system(&mut world);
    pointcloud_cleanup_system(&mut world);
    let scene = pointcloud_scene(&world, BLACK);
    assert!(!scene.points.is_empty());

    let img = renderer.render(&scene, &view, 128, 128).unwrap();
    let red = img
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| **px == RED)
        .count();
    assert!(
        red > 100,
        "expected the cloud to cover many pixels, got {red}"
    );
}

fn cached_world() -> World {
    let pts: Vec<Point> = (0..400)
        .map(|i| Point::at(DVec3::new((i % 20) as f64, (i / 20) as f64, 0.0)))
        .collect();
    let octree = Octree::build(pts, 16, 8).unwrap();
    let dir = unique_dir("tpt-scene-cache");
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = World::new();
    let entity = world.spawn();
    world.add_component(
        entity,
        PointCloud {
            source: PointCloudSource::Stream {
                uri: "test://grid".into(),
            },
            total_points: 400,
            bounds: Aabb::new(DVec3::ZERO, DVec3::new(19.0, 19.0, 0.0)),
            color_mode: ColorMode::Uniform(Color::rgb(1.0, 0.0, 0.0)),
            point_size: 2.0,
            loaded_chunks: Default::default(),
        },
    );
    let mut streamer = ChunkStreamer::new(10_000, 1_000);
    streamer.insert(
        entity,
        StreamState::new(
            octree,
            LodSettings::default(),
            ChunkStore::open(dir).unwrap(),
        )
        .unwrap(),
    );
    world.add_resource(streamer);
    world
}

/// A scratch directory no other call, in this or another test, shares. Tests in one binary run in
/// parallel, so a directory keyed by process ID alone would be removed under a running test.
fn unique_dir(prefix: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{prefix}-{}-{n}", std::process::id()))
}

fn view_from(eye: DVec3) -> ViewParams {
    let view_proj = tpt_nova_viz_core::compat::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e4)
        * tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::new(10.0, 10.0, 0.0), DVec3::Y);
    ViewParams {
        eye,
        view_proj,
        fov_y: 60f64.to_radians(),
        viewport_height_px: 128.0,
    }
}

#[test]
fn cached_chunks_draw_the_same_frame_as_the_scene_and_are_reused() {
    let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("cached chunk GPU test") else {
        return;
    };
    let mut world = cached_world();
    let view = view_from(DVec3::new(10.0, 10.0, 60.0));
    world.add_resource(view);
    pointcloud_lod_system(&mut world);
    pointcloud_stream_system(&mut world);

    let immediate = renderer
        .render(&pointcloud_scene(&world, BLACK), &view, 128, 128)
        .unwrap();

    let chunks = pointcloud_chunks(&world);
    assert!(!chunks.is_empty());
    let refs: Vec<(u64, &[ScenePoint])> = chunks.iter().map(|(k, v)| (*k, v.as_slice())).collect();
    let bare = Scene {
        background: BLACK,
        ..Default::default()
    };
    let cached = renderer
        .render_with_chunks(&bare, &refs, &view, 128, 128)
        .unwrap();
    assert_eq!(
        immediate.pixels, cached.pixels,
        "cached frame differs from the scene"
    );
    let stats = renderer.cache_stats();
    assert_eq!(stats.chunks, chunks.len());

    // The next frame reuses the buffers: no new chunks are cached.
    let again = renderer
        .render_with_chunks(&bare, &refs, &view, 128, 128)
        .unwrap();
    assert_eq!(again.pixels, cached.pixels);
    assert_eq!(renderer.cache_stats().chunks, stats.chunks);
}

#[test]
fn culled_nodes_leave_the_gpu_frame_unchanged() {
    let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("culled frame GPU test") else {
        return;
    };
    let mut world = cached_world();
    let view = view_from(DVec3::new(10.0, 10.0, 60.0));
    world.add_resource(view);
    pointcloud_lod_system(&mut world);
    pointcloud_stream_system(&mut world);

    // A wall between the eye (z = 60) and the cloud (z = 0). Its diagonal runs through the
    // cloud, so some nodes are not culled, which is fine: the test checks that culling never
    // changes the image.
    let (a, b, c, d) = (
        DVec3::new(-500.0, -500.0, 30.0),
        DVec3::new(500.0, -500.0, 30.0),
        DVec3::new(500.0, 500.0, 30.0),
        DVec3::new(-500.0, 500.0, 30.0),
    );
    let color = [90, 90, 90, 255];
    let wall = vec![
        SceneTriangle {
            corners: [a, b, c],
            color,
            metallic: 0.0,
            roughness: 0.5,
        },
        SceneTriangle {
            corners: [a, c, d],
            color,
            metallic: 0.0,
            roughness: 0.5,
        },
    ];
    let occluders = occluders_from_scene(
        &Scene {
            triangles: wall.clone(),
            ..Default::default()
        },
        &view,
        64,
    );

    let full = pointcloud_scene(&world, BLACK);
    let mut with_wall = full.clone();
    with_wall.triangles = wall.clone();
    let culled = pointcloud_scene_occluded(&world, BLACK, usize::MAX, &occluders);
    assert!(
        culled.points.len() < full.points.len(),
        "nothing was culled"
    );
    let mut culled_wall = culled;
    culled_wall.triangles = wall;

    let a_img = renderer.render(&with_wall, &view, 128, 128).unwrap();
    let b_img = renderer.render(&culled_wall, &view, 128, 128).unwrap();
    assert_eq!(a_img.pixels, b_img.pixels, "culling changed the frame");
}

#[test]
fn render_system_draws_the_same_frame_as_the_scene() {
    let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("point cloud render system test")
    else {
        return;
    };
    let mut world = cached_world();
    let view = view_from(DVec3::new(10.0, 10.0, 60.0));
    world.add_resource(view);
    pointcloud_lod_system(&mut world);
    pointcloud_stream_system(&mut world);

    let immediate = renderer
        .render(&pointcloud_scene(&world, BLACK), &view, 128, 128)
        .unwrap();
    let system = pointcloud_render_system(&world, &mut renderer, &view, 128, 128, BLACK).unwrap();
    assert_eq!(immediate.pixels, system.pixels);
}
