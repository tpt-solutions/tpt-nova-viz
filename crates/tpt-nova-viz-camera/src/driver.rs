// SPDX-License-Identifier: MIT OR Apache-2.0
//! `viz_camera_control_driver`: the camera pipeline as a registrable driver.
//!
//! One update runs, in order: apply queued [`CameraInput`](crate::systems::CameraInput), start
//! or continue any fit, then damp the camera and publish `ViewParams`. Swapping this driver
//! changes how input is interpreted without touching the rest of the world.
use crate::{viz_camera_fit_system, viz_camera_input_system, viz_camera_update_system, VizCamera};
use tpt_nova_drivers::{
    CapabilitySet, Driver, DriverContext, DriverError, DriverId, DriverVersion,
};
use tpt_nova_ecs::{ComponentTypeId, World};

/// Camera control driver. Stateless apart from its identity.
pub struct CameraControlDriver {
    id: DriverId,
    version: DriverVersion,
}

impl CameraControlDriver {
    pub fn new(id: &str, version: DriverVersion) -> Result<Self, DriverError> {
        Ok(Self {
            id: DriverId::new(id)?,
            version,
        })
    }
}

impl Driver for CameraControlDriver {
    fn id(&self) -> DriverId {
        self.id.clone()
    }

    fn version(&self) -> DriverVersion {
        self.version
    }

    fn component(&self) -> ComponentTypeId {
        ComponentTypeId::of::<VizCamera>()
    }

    fn requested_capabilities(&self) -> CapabilitySet {
        CapabilitySet::empty()
    }

    fn update(&self, _ctx: &DriverContext, world: &mut World) -> Result<(), DriverError> {
        viz_camera_input_system(world);
        viz_camera_fit_system(world);
        viz_camera_update_system(world);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ActiveVizCamera, CameraInput};
    use tpt_nova_viz_core::DVec2;

    #[test]
    fn driver_applies_orbit_input_once_to_the_active_camera() {
        let mut world = World::new();
        let cam = world.spawn();
        world.add_component(cam, VizCamera::default());
        world.add_resource(ActiveVizCamera(cam));
        world.add_resource(CameraInput {
            orbit: DVec2::new(0.5, 0.0),
            ..Default::default()
        });
        let yaw = |w: &World| w.get_component::<VizCamera>(cam).unwrap().yaw;
        let before = yaw(&world);

        let driver =
            CameraControlDriver::new("viz_camera_control", DriverVersion::new(1, 0, 0)).unwrap();
        assert_eq!(driver.component(), ComponentTypeId::of::<VizCamera>());
        let ctx = DriverContext::new(0, 0.016, CapabilitySet::empty());
        driver.update(&ctx, &mut world).unwrap();
        let after_first = yaw(&world);
        assert!((after_first - before).abs() > 1e-6, "orbit had no effect");

        // Input is consumed by the update, so a second update without new input is a no-op.
        driver.update(&ctx, &mut world).unwrap();
        assert_eq!(yaw(&world), after_first);
    }
}
