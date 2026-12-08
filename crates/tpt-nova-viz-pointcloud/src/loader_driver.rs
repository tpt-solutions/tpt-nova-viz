// SPDX-License-Identifier: MIT OR Apache-2.0
//! `pointcloud_loader`: loads file-backed point clouds into the streamer, as a registrable driver.
//!
//! Two versions of the loader exist. The **bulk** version reads a file into memory and builds its
//! octree in RAM. The **streaming** version builds the octree out of core with
//! [`build_octree_from_file`]. Pick a version by size with [`loader_mode_for_size`], and activate
//! it on the registry. Swapping the active version changes how sources not yet loaded are read.
//! Clouds already loaded are not touched.
//!
//! The driver binds to [`PointCloudSource`]. Each source with a file and no `StreamState` yet is
//! loaded on the next update, and its state is inserted into the [`ChunkStreamer`] resource. The
//! loader needs that resource to exist, and it also needs the cloud's `PointCloud` component for
//! rendering. Each cloud's chunks are written under `work_root`, which the loader clears for a
//! cloud before it loads it.
use crate::{
    build_octree_from_file, load_file, select_strategy, ChunkStore, ChunkStreamer, LoadStrategy,
    LodSettings, Octree, PointCloudSource, StreamState,
};
use std::path::{Path, PathBuf};
use tpt_nova_drivers::{
    CapabilitySet, Driver, DriverContext, DriverError, DriverId, DriverVersion,
};
use tpt_nova_ecs::{ComponentTypeId, Entity, World};
use tpt_nova_viz_core::VizResult;

/// How a loader version reads its input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoaderMode {
    /// Read the whole file into memory, then build the octree in RAM.
    Bulk,
    /// Build the octree out of core, reading the file as a stream.
    Streaming,
}

/// The loader mode for a file of `file_bytes` under a RAM budget of `ram_budget_bytes`, as chosen
/// by [`select_strategy`].
pub fn loader_mode_for_size(file_bytes: u64, ram_budget_bytes: u64) -> LoaderMode {
    match select_strategy(file_bytes, ram_budget_bytes) {
        LoadStrategy::Bulk => LoaderMode::Bulk,
        LoadStrategy::Streaming { .. } => LoaderMode::Streaming,
    }
}

/// A point-cloud loader in one of the two modes. Stateless apart from its identity and settings.
pub struct PointCloudLoaderDriver {
    id: DriverId,
    version: DriverVersion,
    mode: LoaderMode,
    work_root: PathBuf,
    settings: LodSettings,
    max_points_per_chunk: usize,
    max_depth: u8,
}

impl PointCloudLoaderDriver {
    /// A loader in `mode` that writes each cloud's chunks under `work_root`.
    pub fn new(
        id: &str,
        version: DriverVersion,
        mode: LoaderMode,
        work_root: impl Into<PathBuf>,
        settings: LodSettings,
        max_points_per_chunk: usize,
        max_depth: u8,
    ) -> Result<Self, DriverError> {
        Ok(Self {
            id: DriverId::new(id)?,
            version,
            mode,
            work_root: work_root.into(),
            settings,
            max_points_per_chunk,
            max_depth,
        })
    }

    /// The mode this version loads with.
    pub fn mode(&self) -> LoaderMode {
        self.mode
    }

    /// Loads one file into a streamable state, writing its chunks under `work_root`.
    fn load(&self, entity: Entity, path: &Path) -> VizResult<StreamState> {
        let dir = self
            .work_root
            .join(format!("cloud-{}-{}", entity.index, entity.generation));
        // The loader owns this directory, so a leftover from an earlier run is cleared first.
        let _ = std::fs::remove_dir_all(&dir);
        let store = ChunkStore::open(&dir)?;
        match self.mode {
            LoaderMode::Bulk => {
                let points = load_file(path)?;
                let octree = Octree::build(points, self.max_points_per_chunk, self.max_depth)?;
                StreamState::new(octree, self.settings, store)
            }
            LoaderMode::Streaming => {
                let index = build_octree_from_file(
                    path,
                    &store,
                    self.max_points_per_chunk,
                    self.max_depth,
                    &dir.join("spill"),
                )?;
                Ok(StreamState::from_index(index, self.settings, store))
            }
        }
    }
}

impl Driver for PointCloudLoaderDriver {
    fn id(&self) -> DriverId {
        self.id.clone()
    }

    fn version(&self) -> DriverVersion {
        self.version
    }

    fn component(&self) -> ComponentTypeId {
        ComponentTypeId::of::<PointCloudSource>()
    }

    fn requested_capabilities(&self) -> CapabilitySet {
        CapabilitySet::empty()
    }

    fn update(&self, _ctx: &DriverContext, world: &mut World) -> Result<(), DriverError> {
        let Some(streamer) = world.resource::<ChunkStreamer>() else {
            return Ok(());
        };
        let pending: Vec<(Entity, PathBuf)> = world
            .query_1::<PointCloudSource>()
            .into_iter()
            .filter_map(|(entity, source)| match source {
                PointCloudSource::File { path, .. } if !streamer.clouds.contains_key(&entity) => {
                    Some((entity, path.clone()))
                }
                _ => None,
            })
            .collect();

        // Load with the world borrowed read-only, then insert the results.
        let mut loaded = Vec::with_capacity(pending.len());
        for (entity, path) in pending {
            let state = self
                .load(entity, &path)
                .map_err(|e| DriverError::Failed(format!("{}: {e}", path.display())))?;
            loaded.push((entity, state));
        }
        if let Some(streamer) = world.resource_mut::<ChunkStreamer>() {
            for (entity, state) in loaded {
                streamer.insert(entity, state);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_files_load_in_bulk_and_large_ones_stream() {
        assert_eq!(loader_mode_for_size(1_000, 10_000), LoaderMode::Bulk);
        assert_eq!(loader_mode_for_size(10_000, 10_000), LoaderMode::Streaming);
    }
}
