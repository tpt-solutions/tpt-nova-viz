// SPDX-License-Identifier: MIT OR Apache-2.0
//! `pointcloud_lod_driver`: the screen-error LOD pass as a registrable driver.
//!
//! Registered through `tpt-nova-drivers`, so the LOD pass can be swapped or versioned like the
//! measurement driver. The driver recomputes each cloud's selection from the current
//! `ViewParams` resource. It does not stream or evict nodes; that stays with
//! `pointcloud_stream_system` and `pointcloud_cleanup_system`.
use crate::{pointcloud_lod_system, PointCloud};
use tpt_nova_drivers::{
    CapabilitySet, Driver, DriverContext, DriverError, DriverId, DriverVersion,
};
use tpt_nova_ecs::{ComponentTypeId, World};

/// LOD selection driver. Stateless apart from its identity.
pub struct PointCloudLodDriver {
    id: DriverId,
    version: DriverVersion,
}

impl PointCloudLodDriver {
    pub fn new(id: &str, version: DriverVersion) -> Result<Self, DriverError> {
        Ok(Self {
            id: DriverId::new(id)?,
            version,
        })
    }
}

impl Driver for PointCloudLodDriver {
    fn id(&self) -> DriverId {
        self.id.clone()
    }

    fn version(&self) -> DriverVersion {
        self.version
    }

    fn component(&self) -> ComponentTypeId {
        ComponentTypeId::of::<PointCloud>()
    }

    fn requested_capabilities(&self) -> CapabilitySet {
        CapabilitySet::empty()
    }

    fn update(&self, _ctx: &DriverContext, world: &mut World) -> Result<(), DriverError> {
        pointcloud_lod_system(world);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChunkStreamer, LodSettings, Octree, Point, StreamState};
    use tpt_nova_viz_core::{DVec3, ViewParams};

    #[test]
    fn driver_selects_nodes_for_the_current_view() {
        let pts: Vec<Point> = (0..400)
            .map(|i| Point::at(DVec3::new((i % 20) as f64, (i / 20) as f64, 0.0)))
            .collect();
        let octree = Octree::build(pts, 16, 8).unwrap();

        let mut world = World::new();
        let entity = world.spawn();
        let mut streamer = ChunkStreamer::new(10_000, 16);
        let dir = std::env::temp_dir().join(format!("tpt-driver-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = crate::ChunkStore::open(dir).unwrap();
        streamer.insert(
            entity,
            StreamState::new(octree, LodSettings::default(), store).unwrap(),
        );
        world.add_resource(streamer);

        let eye = DVec3::new(10.0, 10.0, 80.0);
        let view_proj =
            tpt_nova_viz_core::compat::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e4)
                * tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::new(10.0, 10.0, 0.0), DVec3::Y);
        world.add_resource(ViewParams {
            eye,
            view_proj,
            fov_y: 60f64.to_radians(),
            viewport_height_px: 800.0,
        });

        let driver =
            PointCloudLodDriver::new("pointcloud_lod", DriverVersion::new(1, 0, 0)).unwrap();
        assert_eq!(driver.component(), ComponentTypeId::of::<PointCloud>());
        driver
            .update(
                &DriverContext::new(0, 0.016, CapabilitySet::empty()),
                &mut world,
            )
            .unwrap();

        let streamer = world.resource::<ChunkStreamer>().unwrap();
        let state = streamer.clouds.get(&entity).expect("cloud is tracked");
        assert!(!state.selected.is_empty(), "LOD pass selected nothing");
    }
}
