//! Streams a cloud, builds its render scene and draws it on the GPU. Needs the `render`
//! feature and a GPU adapter; prints a note and passes without one.
#![cfg(feature = "render")]

use tpt_nova_ecs::World;
use tpt_nova_viz_core::{Aabb, Color, DMat4, DVec3, ViewParams};
use tpt_nova_viz_pointcloud::{
    pointcloud_chunks, pointcloud_cleanup_system, pointcloud_lod_system, pointcloud_scene,
    pointcloud_stream_system, ChunkStore, ChunkStreamer, ColorMode, LodSettings, Octree, Point,
    PointCloud, PointCloudSource, StreamState,
};
use tpt_nova_viz_render::{GpuRenderer, Scene, ScenePoint};

const RED: [u8; 4] = [255, 0, 0, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

#[test]
fn streamed_cloud_draws_its_colour_on_the_gpu() {
    let Ok(mut renderer) = GpuRenderer::new() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };

    let pts: Vec<Point> = (0..400)
        .map(|i| Point::at(DVec3::new((i % 20) as f64, (i / 20) as f64, 0.0)))
        .collect();
    let octree = Octree::build(pts, 16, 8).unwrap();
    let dir = std::env::temp_dir().join(format!("tpt-scene-gpu-{}", std::process::id()));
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
    let view_proj = DMat4::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e4)
        * DMat4::look_at_rh(eye, DVec3::new(10.0, 10.0, 0.0), DVec3::Y);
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
    let dir = std::env::temp_dir().join(format!("tpt-scene-cache-{}", std::process::id()));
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

fn view_from(eye: DVec3) -> ViewParams {
    let view_proj = DMat4::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e4)
        * DMat4::look_at_rh(eye, DVec3::new(10.0, 10.0, 0.0), DVec3::Y);
    ViewParams {
        eye,
        view_proj,
        fov_y: 60f64.to_radians(),
        viewport_height_px: 128.0,
    }
}

#[test]
fn cached_chunks_draw_the_same_frame_as_the_scene_and_are_reused() {
    let Ok(mut renderer) = GpuRenderer::new() else {
        eprintln!("no GPU adapter; skipping");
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
