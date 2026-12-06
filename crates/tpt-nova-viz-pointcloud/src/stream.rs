// SPDX-License-Identifier: MIT OR Apache-2.0
//! Residency management and the `pointcloud_*` systems.
//!
//! [`ChunkStreamer`] is a world resource holding one [`StreamState`] per point cloud
//! entity. Each tick the systems run in this order:
//! 1. `pointcloud_lod_system` selects visible nodes at the right detail.
//! 2. `pointcloud_stream_system` makes selected nodes resident by reading their points from the
//!    chunk store (budget-limited per tick).
//! 3. `pointcloud_cleanup_system` evicts least-recently-used nodes above the point budget,
//!    releasing their points from memory.
//!
//! A [`StreamState`] keeps only the node hierarchy in memory. Point data lives in the chunk
//! store and is read back for resident nodes. Building the octree still needs the whole input
//! in memory once; streaming the input itself is not done.
use crate::{
    point::sort_by_hash, ChunkId, ChunkStore, LodSelection, LodSettings, Octree, OctreeIndex,
    Point, PointCloud,
};
use std::collections::{HashMap, HashSet};
use tpt_nova_ecs::{Entity, World};
use tpt_nova_viz_core::{ViewParams, VizResult};

/// Per-cloud streaming state.
pub struct StreamState {
    pub index: OctreeIndex,
    pub settings: LodSettings,
    /// Nodes chosen by the most recent LOD pass.
    pub selected: Vec<LodSelection>,
    /// Resident nodes mapped to the tick they were last needed.
    resident: HashMap<usize, u64>,
    /// Points of resident nodes, already reduced to the representative subset.
    cache: HashMap<usize, Vec<Point>>,
    store: ChunkStore,
    /// Chunks that were selected but could not be read back from the store.
    pub load_errors: usize,
}

impl StreamState {
    /// Writes every node of `octree` to `store`, then keeps only the node hierarchy.
    pub fn new(octree: Octree, settings: LodSettings, store: ChunkStore) -> VizResult<Self> {
        let (index, points) = octree.into_parts();
        store.write_nodes(index.nodes(), &points)?;
        Ok(Self {
            index,
            settings,
            selected: Vec::new(),
            resident: HashMap::new(),
            cache: HashMap::new(),
            store,
            load_errors: 0,
        })
    }

    /// Points drawn for a resident node, or `None` when the node is not resident.
    pub fn node_points(&self, node: usize) -> Option<&[Point]> {
        self.cache.get(&node).map(Vec::as_slice)
    }

    pub fn resident_nodes(&self) -> impl Iterator<Item = usize> + '_ {
        self.resident.keys().copied()
    }

    /// Points held in memory for resident nodes.
    pub fn resident_points(&self) -> usize {
        self.cache.values().map(Vec::len).sum()
    }
}

/// World resource driving point cloud streaming.
pub struct ChunkStreamer {
    pub clouds: HashMap<Entity, StreamState>,
    /// Maximum points kept resident across all clouds.
    pub point_budget: usize,
    /// Maximum nodes made resident per tick.
    pub loads_per_tick: usize,
    pub tick: u64,
}

impl ChunkStreamer {
    pub fn new(point_budget: usize, loads_per_tick: usize) -> Self {
        Self {
            clouds: HashMap::new(),
            point_budget,
            loads_per_tick: loads_per_tick.max(1),
            tick: 0,
        }
    }

    pub fn insert(&mut self, entity: Entity, state: StreamState) {
        self.clouds.insert(entity, state);
    }

    pub fn resident_points(&self) -> usize {
        self.clouds.values().map(StreamState::resident_points).sum()
    }
}

/// Copies each cloud's resident chunk ids out of the streamer so the caller can release
/// the resource borrow before touching `PointCloud` components.
fn residency_snapshot(streamer: &ChunkStreamer) -> Vec<(Entity, HashSet<ChunkId>)> {
    streamer
        .clouds
        .iter()
        .map(|(&e, st)| (e, st.resident.keys().map(|&n| ChunkId(n as u64)).collect()))
        .collect()
}

fn write_loaded_chunks(world: &mut World, snapshot: Vec<(Entity, HashSet<ChunkId>)>) {
    for (entity, chunks) in snapshot {
        if let Some(pc) = world.get_component_mut::<PointCloud>(entity) {
            pc.loaded_chunks = chunks;
        }
    }
}

fn current_view(world: &World) -> Option<ViewParams> {
    world.resource::<ViewParams>().copied()
}

/// Recomputes which octree nodes each cloud needs for the current view.
pub fn pointcloud_lod_system(world: &mut World) {
    let Some(view) = current_view(world) else {
        return;
    };
    if let Some(streamer) = world.resource_mut::<ChunkStreamer>() {
        for state in streamer.clouds.values_mut() {
            state.selected = state.index.select(&view, state.settings);
        }
    }
}

/// Makes selected nodes resident, reading their points from the chunk store. At most
/// `loads_per_tick` nodes are read per call.
pub fn pointcloud_stream_system(world: &mut World) {
    let snapshot = {
        let Some(streamer) = world.resource_mut::<ChunkStreamer>() else {
            return;
        };
        streamer.tick += 1;
        let tick = streamer.tick;
        let mut budget = streamer.loads_per_tick;
        for state in streamer.clouds.values_mut() {
            for sel in &state.selected {
                let node = sel.node;
                if let Some(last) = state.resident.get_mut(&node) {
                    *last = tick;
                } else if budget > 0 {
                    budget -= 1;
                    match state.store.read(ChunkId(node as u64)) {
                        Ok(points) => {
                            let mut points = state.index.representative_of(node, points);
                            sort_by_hash(&mut points);
                            state.cache.insert(node, points);
                            state.resident.insert(node, tick);
                        }
                        Err(_) => state.load_errors += 1,
                    }
                }
            }
        }
        residency_snapshot(streamer)
    };
    write_loaded_chunks(world, snapshot);
}

/// Evicts least-recently-used nodes that are not selected this frame until the resident
/// point count is within `point_budget`. Evicted points are released from memory.
pub fn pointcloud_cleanup_system(world: &mut World) {
    let snapshot = {
        let Some(streamer) = world.resource_mut::<ChunkStreamer>() else {
            return;
        };
        let budget = streamer.point_budget;
        let mut total = streamer.resident_points();
        for state in streamer.clouds.values_mut() {
            if total <= budget {
                break;
            }
            let needed: HashSet<usize> = state.selected.iter().map(|s| s.node).collect();
            let mut candidates: Vec<(u64, usize)> = state
                .resident
                .iter()
                .filter(|(n, _)| !needed.contains(n))
                .map(|(&n, &t)| (t, n))
                .collect();
            candidates.sort_unstable();
            for (_, node) in candidates {
                if total <= budget {
                    break;
                }
                if let Some(points) = state.cache.remove(&node) {
                    total -= points.len();
                }
                state.resident.remove(&node);
            }
        }
        residency_snapshot(streamer)
    };
    write_loaded_chunks(world, snapshot);
}
