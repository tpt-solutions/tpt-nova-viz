// SPDX-License-Identifier: MIT OR Apache-2.0
//! Turns streamed point clouds into a GPU [`Scene`]. Compiled with the `render` feature.
//!
//! [`pointcloud_scene`] is the render half of the streaming pipeline. Run `pointcloud_lod_system`,
//! `pointcloud_stream_system` and `pointcloud_cleanup_system` first. The scene then holds the
//! points of each cloud's selected nodes that are resident now, coloured by the cloud's
//! [`ColorMode`](crate::ColorMode) and sized by its `point_size`.
use crate::{map_colors, ChunkStreamer, PointCloud};
use tpt_nova_ecs::World;
use tpt_nova_viz_render::{Scene, ScenePoint};

/// Builds the scene for this frame. Returns an empty scene (with `background`) when no
/// [`ChunkStreamer`] resource exists.
pub fn pointcloud_scene(world: &World, background: [u8; 4]) -> Scene {
    let mut scene = Scene {
        background,
        ..Default::default()
    };
    let Some(streamer) = world.resource::<ChunkStreamer>() else {
        return scene;
    };
    for (&entity, state) in &streamer.clouds {
        let Some(pc) = world.get_component::<PointCloud>(entity) else {
            continue;
        };
        for sel in &state.selected {
            let Some(points) = state.node_points(sel.node) else {
                continue;
            };
            let colors = map_colors(points, pc.color_mode, &pc.bounds);
            scene
                .points
                .extend(points.iter().zip(colors).map(|(p, c)| ScenePoint {
                    position: p.position,
                    color: c.to_rgba8(),
                    size: pc.point_size,
                }));
        }
    }
    scene
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{pointcloud_lod_system, pointcloud_stream_system, ChunkStore, ChunkStreamer};
    use crate::{LodSettings, Octree, Point, PointCloudSource, StreamState};
    use tpt_nova_viz_core::{Aabb, Color, DMat4, DVec3, ViewParams};

    fn temp_store(name: &str) -> ChunkStore {
        let dir = std::env::temp_dir().join(format!("tpt-scene-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        ChunkStore::open(dir).unwrap()
    }

    /// A world with one 20 x 20 grid cloud resident in full, viewed from above.
    fn world_with_cloud(name: &str, point_size: f32) -> (World, Vec<Point>) {
        let pts: Vec<Point> = (0..400)
            .map(|i| Point::at(DVec3::new((i % 20) as f64, (i / 20) as f64, 0.0)))
            .collect();
        let octree = Octree::build(pts.clone(), 16, 8).unwrap();
        let bounds = Aabb::new(DVec3::ZERO, DVec3::new(19.0, 19.0, 0.0));
        let mut world = World::new();
        let entity = world.spawn();
        world.add_component(
            entity,
            PointCloud {
                source: PointCloudSource::Stream {
                    uri: "test://grid".into(),
                },
                total_points: 400,
                bounds,
                color_mode: crate::ColorMode::Uniform(Color::rgb(1.0, 0.0, 0.0)),
                point_size,
                loaded_chunks: Default::default(),
            },
        );
        let mut streamer = ChunkStreamer::new(10_000, 1_000);
        streamer.insert(
            entity,
            StreamState::new(octree, LodSettings::default(), temp_store(name)).unwrap(),
        );
        world.add_resource(streamer);
        let eye = DVec3::new(10.0, 10.0, 60.0);
        let view_proj = DMat4::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e4)
            * DMat4::look_at_rh(eye, DVec3::new(10.0, 10.0, 0.0), DVec3::Y);
        world.add_resource(ViewParams {
            eye,
            view_proj,
            fov_y: 60f64.to_radians(),
            viewport_height_px: 600.0,
        });
        (world, pts)
    }

    #[test]
    fn scene_holds_the_resident_selected_points_with_cloud_style() {
        let (mut world, pts) = world_with_cloud("style", 3.0);
        pointcloud_lod_system(&mut world);
        pointcloud_stream_system(&mut world);
        let scene = pointcloud_scene(&world, [1, 2, 3, 255]);
        assert_eq!(scene.background, [1, 2, 3, 255]);
        assert!(!scene.points.is_empty());
        assert!(scene.points.len() <= pts.len());
        for p in &scene.points {
            assert_eq!(p.size, 3.0);
            assert_eq!(p.color, [255, 0, 0, 255]);
            assert!(pts.iter().any(|q| q.position == p.position));
        }
    }

    #[test]
    fn nothing_is_drawn_before_nodes_are_resident() {
        let (world, _) = world_with_cloud("cold", 1.0);
        let scene = pointcloud_scene(&world, [0, 0, 0, 255]);
        assert!(scene.points.is_empty());
    }

    #[test]
    fn no_streamer_gives_an_empty_scene() {
        let world = World::new();
        assert!(pointcloud_scene(&world, [9, 9, 9, 255]).points.is_empty());
    }
}
