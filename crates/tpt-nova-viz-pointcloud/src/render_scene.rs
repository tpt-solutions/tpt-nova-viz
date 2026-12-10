// SPDX-License-Identifier: MIT OR Apache-2.0
//! Turns streamed point clouds into a GPU [`Scene`]. Compiled with the `render` feature.
//!
//! [`pointcloud_scene`] is the render half of the streaming pipeline. Run `pointcloud_lod_system`,
//! `pointcloud_stream_system` and `pointcloud_cleanup_system` first. The scene then holds the
//! points of each cloud's selected nodes that are resident now, coloured by the cloud's
//! [`ColorMode`](crate::ColorMode) and sized by its `point_size`.
use crate::{map_colors, ChunkStreamer, LodSelection, OcclusionMap, PointCloud};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use tpt_nova_ecs::{Entity, World};
use tpt_nova_viz_core::{DVec3, RgbaImage, ViewParams, VizResult};
use tpt_nova_viz_soft::{Scene, ScenePoint, SoftRenderer};

/// Identifies one node's points in a chunk, as in the render crate. Same type as its `ChunkKey`.
pub type ChunkKey = u64;

/// Detail weights are quantised to this many steps. A node's drawn points change only when its
/// quantised weight does, so a chunk can be cached under that weight.
const WEIGHT_STEPS: f32 = 16.0;

/// Rounds a detail weight to the nearest step.
fn quantise(w: f32) -> f32 {
    (w.clamp(0.0, 1.0) * WEIGHT_STEPS).round() / WEIGHT_STEPS
}

/// Screen pixels per drawn point. A node covering `A` pixels draws about `A` of its points, so
/// distant nodes thin out to roughly one point per pixel.
const POINTS_PER_PIXEL: f64 = 1.0;

/// Effective detail weight of a selected node with `len` resident points: its LOD weight times
/// the fraction of its points that its projected size needs.
fn node_weight(sel: &LodSelection, len: usize) -> f32 {
    let needed = sel.screen_error_px * sel.screen_error_px * POINTS_PER_PIXEL;
    let fraction = if needed.is_finite() {
        (needed / len.max(1) as f64).min(1.0)
    } else {
        1.0
    };
    sel.detail_weight * fraction as f32
}

/// How many of a node's `len` points are drawn at weight `w`. The points are stored in hash
/// order (see `sort_by_hash`), so lower weights draw a prefix of higher ones: nested, and
/// stable from frame to frame.
fn drawn_count(len: usize, w: f32) -> usize {
    if w >= 1.0 {
        len
    } else if w <= 0.0 {
        0
    } else {
        (len as f64 * f64::from(w)).ceil() as usize
    }
}

/// Stable cache key for one node's drawn points. It covers everything that changes those points:
/// the entity, the node, the quantised weight, and the cloud's style.
fn chunk_key(entity: Entity, node: usize, weight: f32, pc: &PointCloud) -> ChunkKey {
    let mut h = DefaultHasher::new();
    (entity.index, entity.generation, node as u64).hash(&mut h);
    ((weight * WEIGHT_STEPS).round() as u32).hash(&mut h);
    pc.point_size.to_bits().hash(&mut h);
    format!("{:?}", pc.color_mode).hash(&mut h);
    for v in [pc.bounds.min, pc.bounds.max] {
        [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()].hash(&mut h);
    }
    h.finish()
}

/// The drawn points of each selected, resident node, keyed by node and weight. The CPU renderer
/// draws the whole scene each frame ([`pointcloud_scene`]), so this is for callers that want the
/// points grouped by node. There is no point cache (TODO.md, M2).
pub fn pointcloud_chunks(world: &World) -> Vec<(ChunkKey, Vec<ScenePoint>)> {
    let mut out = Vec::new();
    let Some(streamer) = world.resource::<ChunkStreamer>() else {
        return out;
    };
    for (&entity, state) in &streamer.clouds {
        let Some(pc) = world.get_component::<PointCloud>(entity) else {
            continue;
        };
        for sel in &state.selected {
            let Some(points) = state.node_points(sel.node) else {
                continue;
            };
            let w = quantise(node_weight(sel, points.len()));
            if w <= 0.0 {
                continue;
            }
            let kept = &points[..drawn_count(points.len(), w)];
            let colors = map_colors(kept, pc.color_mode, &pc.bounds);
            let drawn = kept
                .iter()
                .zip(colors)
                .map(|(p, c)| ScenePoint {
                    position: p.position,
                    color: c.to_rgba8(),
                    size: pc.point_size,
                })
                .collect();
            out.push((chunk_key(entity, sel.node, w, pc), drawn));
        }
    }
    out
}

/// Builds the scene for this frame. Returns an empty scene (with `background`) when no
/// [`ChunkStreamer`] resource exists.
pub fn pointcloud_scene(world: &World, background: [u8; 4]) -> Scene {
    pointcloud_scene_with_budget(world, background, usize::MAX)
}

/// Like [`pointcloud_scene`], but draws at most `max_points` points. Nodes with the highest
/// detail weight are filled first, so when the budget runs out the detail lost is the most
/// faded. This bounds how much is uploaded to the GPU each frame.
pub fn pointcloud_scene_with_budget(
    world: &World,
    background: [u8; 4],
    max_points: usize,
) -> Scene {
    build_scene(world, background, max_points, None)
}

/// Points drawn per frame by [`pointcloud_render_system`]. The CPU renderer's cost grows with
/// the points it is given, so the cap keeps large clouds bounded. The reference machine and
/// measurements are in `docs/benchmarks.md` (TODO M2.2).
pub const FRAME_POINT_BUDGET: usize = 4_000_000;

/// ECS system that draws the streamed point clouds in `world` on the CPU and returns the frame.
///
/// Run `pointcloud_lod_system`, `pointcloud_stream_system` and `pointcloud_cleanup_system` first.
/// The frame is `width` x `height` and is cleared to `background`. With no [`ChunkStreamer`] the
/// frame is empty. At most [`FRAME_POINT_BUDGET`] points are drawn; the most detailed nodes are
/// filled first.
pub fn pointcloud_render_system(
    world: &World,
    renderer: &SoftRenderer,
    view: &ViewParams,
    width: u32,
    height: u32,
    background: [u8; 4],
) -> VizResult<RgbaImage> {
    let scene = pointcloud_scene_with_budget(world, background, FRAME_POINT_BUDGET);
    renderer.render(&scene, view, width, height)
}

/// Like [`pointcloud_scene_with_budget`], and also skips nodes hidden by `occluders`. Build the
/// occluders from the frame's solid geometry with [`occluders_from_scene`].
pub fn pointcloud_scene_occluded(
    world: &World,
    background: [u8; 4],
    max_points: usize,
    occluders: &OcclusionMap,
) -> Scene {
    build_scene(world, background, max_points, Some(occluders))
}

/// An occlusion map from the solid triangles of `scene`, as seen through `view`. Points and
/// lines do not occlude.
pub fn occluders_from_scene(scene: &Scene, view: &ViewParams, grid: usize) -> OcclusionMap {
    let tris: Vec<[DVec3; 3]> = scene.triangles.iter().map(|t| t.corners).collect();
    OcclusionMap::build(&tris, view, grid)
}

fn build_scene(
    world: &World,
    background: [u8; 4],
    max_points: usize,
    occluders: Option<&OcclusionMap>,
) -> Scene {
    let mut scene = Scene {
        background,
        ..Default::default()
    };
    let Some(streamer) = world.resource::<ChunkStreamer>() else {
        return scene;
    };
    // Every selected, resident node with its cloud's style, highest weight first.
    let mut work = Vec::new();
    for (&entity, state) in &streamer.clouds {
        let Some(pc) = world.get_component::<PointCloud>(entity) else {
            continue;
        };
        for sel in &state.selected {
            if let Some(occ) = occluders {
                if occ.occludes(&state.index.nodes()[sel.node].bounds) {
                    continue;
                }
            }
            if let Some(points) = state.node_points(sel.node) {
                work.push((node_weight(sel, points.len()), points, pc));
            }
        }
    }
    work.sort_by(|a, b| b.0.total_cmp(&a.0));

    let mut remaining = max_points;
    for (weight, points, pc) in work {
        if remaining == 0 {
            break;
        }
        let count = drawn_count(points.len(), quantise(weight)).min(remaining);
        let kept = &points[..count];
        remaining -= kept.len();
        let colors = map_colors(kept, pc.color_mode, &pc.bounds);
        scene
            .points
            .extend(kept.iter().zip(colors).map(|(p, c)| ScenePoint {
                position: p.position,
                color: c.to_rgba8(),
                size: pc.point_size,
            }));
    }
    scene
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{pointcloud_lod_system, pointcloud_stream_system, ChunkStore, ChunkStreamer};
    use crate::{LodSettings, Octree, Point, PointCloudSource, StreamState};
    use tpt_nova_viz_core::{Aabb, Color, DVec3, ViewParams};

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
        let view_proj =
            tpt_nova_viz_core::compat::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e4)
                * tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::new(10.0, 10.0, 0.0), DVec3::Y);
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
    fn drawn_fraction_follows_the_weight_and_prefixes_are_nested() {
        let mut pts: Vec<Point> = (0..20_000)
            .map(|i| {
                Point::at(DVec3::new(
                    i as f64 * 0.37,
                    (i % 97) as f64 * 1.3,
                    (i / 97) as f64 * 0.11,
                ))
            })
            .collect();
        crate::point::sort_by_hash(&mut pts);
        let n = pts.len();
        for w in [0.25f32, 0.5, 0.75] {
            let kept = drawn_count(n, w) as f64 / n as f64;
            assert!((kept - f64::from(w)).abs() < 1e-3, "w={w} kept={kept}");
        }
        assert_eq!(drawn_count(n, 1.0), n);
        assert_eq!(drawn_count(n, 0.0), 0);
        // A lower weight draws a prefix of a higher one, so its points are a subset.
        assert!(drawn_count(n, 0.3) <= drawn_count(n, 0.6));
    }

    #[test]
    fn small_nodes_on_screen_draw_fewer_points() {
        let sel = |px: f64, detail: f32| LodSelection {
            node: 0,
            screen_error_px: px,
            detail_weight: detail,
        };
        // A node 10 px across needs about 100 points, so 1000 resident points give a tenth.
        assert!((node_weight(&sel(10.0, 1.0), 1000) - 0.1).abs() < 1e-6);
        // A node 100 px across needs more points than it has, so it draws all of them.
        assert_eq!(node_weight(&sel(100.0, 1.0), 1000), 1.0);
        // The LOD weight still applies on top.
        assert!((node_weight(&sel(100.0, 0.5), 1000) - 0.5).abs() < 1e-6);
        // An eye inside the node is always full detail.
        assert_eq!(node_weight(&sel(f64::INFINITY, 1.0), 1000), 1.0);
    }

    #[test]
    fn budget_caps_the_drawn_points() {
        let (mut world, _) = world_with_cloud("budget", 1.0);
        pointcloud_lod_system(&mut world);
        pointcloud_stream_system(&mut world);
        let full = pointcloud_scene(&world, [0, 0, 0, 255]).points.len();
        assert!(full > 50);
        let capped = pointcloud_scene_with_budget(&world, [0, 0, 0, 255], 50);
        assert_eq!(capped.points.len(), 50);
        let none = pointcloud_scene_with_budget(&world, [0, 0, 0, 255], 0);
        assert!(none.points.is_empty());
    }

    #[test]
    fn chunks_match_the_scene_points_and_keys_follow_the_weight() {
        let (mut world, _) = world_with_cloud("chunks", 1.0);
        pointcloud_lod_system(&mut world);
        pointcloud_stream_system(&mut world);
        let scene = pointcloud_scene(&world, [0, 0, 0, 255]);
        let chunks = pointcloud_chunks(&world);
        let total: usize = chunks.iter().map(|(_, pts)| pts.len()).sum();
        assert_eq!(total, scene.points.len());
        let mut keys: Vec<ChunkKey> = chunks.iter().map(|(k, _)| *k).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(
            keys.len(),
            chunks.len(),
            "keys must be unique per node and weight"
        );
        // Quantisation: nearby weights share a step, distant ones do not.
        assert_eq!(quantise(0.501), quantise(0.499));
        assert_ne!(quantise(0.2), quantise(0.8));
    }

    #[test]
    fn a_wall_in_front_hides_nodes_and_a_wall_behind_hides_none() {
        use tpt_nova_viz_soft::SceneTriangle;
        let (mut world, _) = world_with_cloud("occlusion", 1.0);
        let view = *world.resource::<ViewParams>().expect("view");
        pointcloud_lod_system(&mut world);
        pointcloud_stream_system(&mut world);
        let full = pointcloud_scene(&world, [0, 0, 0, 255]).points.len();
        assert!(full > 0);

        let wall_at = |z: f64| {
            let (a, b, c, d) = (
                DVec3::new(-500.0, -500.0, z),
                DVec3::new(500.0, -500.0, z),
                DVec3::new(500.0, 500.0, z),
                DVec3::new(-500.0, 500.0, z),
            );
            let color = [0, 0, 0, 255];
            Scene {
                background: [0, 0, 0, 255],
                triangles: vec![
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
                ],
                ..Default::default()
            }
        };
        // The eye is at z = 60, the cloud at z = 0. A wall at z = 30 is between them.
        let front = occluders_from_scene(&wall_at(30.0), &view, 64);
        let hidden = pointcloud_scene_occluded(&world, [0, 0, 0, 255], usize::MAX, &front);
        assert!(
            hidden.points.len() < full,
            "a wall in front should remove nodes: {} of {full} left",
            hidden.points.len()
        );
        // A wall behind the cloud (z = -30) cannot hide anything.
        let behind = occluders_from_scene(&wall_at(-30.0), &view, 64);
        let kept = pointcloud_scene_occluded(&world, [0, 0, 0, 255], usize::MAX, &behind);
        assert_eq!(kept.points.len(), full);
    }

    #[test]
    fn no_streamer_gives_an_empty_scene() {
        let world = World::new();
        assert!(pointcloud_scene(&world, [9, 9, 9, 255]).points.is_empty());
    }
}
