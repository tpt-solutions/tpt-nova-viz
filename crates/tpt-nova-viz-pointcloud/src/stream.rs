// SPDX-License-Identifier: MIT OR Apache-2.0
//! Residency management and the `pointcloud_*` systems.
//!
//! [`ChunkStreamer`] is a world resource holding one [`StreamState`] per point cloud
//! entity. Each tick the systems run in this order:
//! 1. `pointcloud_lod_system` selects visible nodes at the right detail.
//! 2. `pointcloud_stream_system` makes selected nodes resident (budget-limited per tick).
//! 3. `pointcloud_cleanup_system` evicts least-recently-used nodes above the point budget.
//!
//! Residency models what a renderer would keep on the GPU. The octree arena still holds
//! every point in memory, so reading chunks from disk on demand is not implemented.
use crate::{ChunkId, LodSelection, LodSettings, Octree, PointCloud};
use std::collections::{HashMap, HashSet};
use tpt_nova_ecs::{Entity, World};
use tpt_nova_viz_core::ViewParams;

/// Per-cloud streaming state.
pub struct StreamState {
    pub octree: Octree,
    pub settings: LodSettings,
    /// Nodes chosen by the most recent LOD pass.
    pub selected: Vec<LodSelection>,
    /// Resident nodes mapped to the tick they were last needed.
    resident: HashMap<usize, u64>,
}

impl StreamState {
    pub fn new(octree: Octree, settings: LodSettings) -> Self {
        Self {
            octree,
            settings,
            selected: Vec::new(),
            resident: HashMap::new(),
        }
    }

    pub fn resident_nodes(&self) -> impl Iterator<Item = usize> + '_ {
        self.resident.keys().copied()
    }

    fn resident_points(&self) -> usize {
        self.resident
            .keys()
            .map(|&n| self.octree.representative_len(n))
            .sum()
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
            state.selected = state.octree.select(&view, state.settings);
        }
    }
}

/// Makes selected nodes resident, up to `loads_per_tick` new nodes per call.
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
                    state.resident.insert(node, tick);
                }
            }
        }
        residency_snapshot(streamer)
    };
    write_loaded_chunks(world, snapshot);
}

/// Evicts least-recently-used nodes that are not selected this frame until the resident
/// point count is within `point_budget`.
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
                total -= state.octree.representative_len(node);
                state.resident.remove(&node);
            }
        }
        residency_snapshot(streamer)
    };
    write_loaded_chunks(world, snapshot);
}
