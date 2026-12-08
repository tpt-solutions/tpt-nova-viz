// SPDX-License-Identifier: MIT OR Apache-2.0
//! # tpt-nova-viz
//!
//! Visualization domain extension for [tpt-nova](https://github.com/tpt-solutions/tpt-nova):
//! point clouds, CAD meshes, measurement, annotation, volumetric data, precision camera
//! controls and export. Each subsystem is a feature-gated crate re-exported here.
//!
//! # Getting started
//!
//! Load a CAD part, measure it, and read the result back. Each subsystem is a module
//! re-exported from this crate (`cad`, `measure`, `pointcloud`, `volume`, ...).
//!
//! ```
//! use tpt_nova_viz::cad::{parse_obj, CadModel, CadSource, CadUnits};
//! use tpt_nova_viz::core::VizResult;
//! use tpt_nova_viz::measure::{Measurement, MeasurementKind, MeasurementUnit};
//!
//! # fn main() -> VizResult<()> {
//! // One triangle, authored in millimetres.
//! let parts = parse_obj("v 0 0 0\nv 250 0 0\nv 0 40 0\nf 1 2 3\n", None)?;
//! let model = CadModel::from_parts(CadSource::Obj { path: "part.obj".into() }, parts);
//! let to_m = CadUnits::Millimeters.meters_per_unit();
//! let v = &model.meshes[0].vertices;
//! let span = Measurement::new(
//!     MeasurementKind::Distance,
//!     MeasurementUnit::Millimeters,
//!     vec![v[0].as_dvec3() * to_m, v[1].as_dvec3() * to_m],
//! );
//! assert_eq!(span.formatted(1), "250.0 mm");
//! # Ok(())
//! # }
//! ```
//!
//! Runnable programs are in `crates/tpt-nova-viz/examples/`: `pipeline`, `measure_part`,
//! `pts_lod`, `dicom_window_level` and `annotated_report`. Sample data for them is written by
//! `make_samples`.
//!
//! [`install_resources`] and [`install_systems`] register the CPU-side systems with a
//! `tpt-nova-ecs` world and schedule. [`install_drivers`] registers and activates the default
//! `tpt-nova-drivers` drivers for the enabled subsystems; the hot-swap tests swap versions
//! through the same registry.

#[cfg(feature = "annotate")]
pub use tpt_nova_viz_annotate as annotate;
#[cfg(feature = "cad")]
pub use tpt_nova_viz_cad as cad;
#[cfg(feature = "camera")]
pub use tpt_nova_viz_camera as camera;
pub use tpt_nova_viz_core as core;
#[cfg(feature = "export")]
pub use tpt_nova_viz_export as export;
#[cfg(feature = "measure")]
pub use tpt_nova_viz_measure as measure;
#[cfg(feature = "pointcloud")]
pub use tpt_nova_viz_pointcloud as pointcloud;
#[cfg(feature = "volume")]
pub use tpt_nova_viz_volume as volume;

use std::sync::Arc;
use tpt_nova_drivers::{DriverError, DriverRegistry, DriverVersion, RegistryError};
use tpt_nova_ecs::{Schedule, World};

/// Stage names, in execution order.
pub mod stages {
    pub const INPUT: &str = "viz.input";
    pub const CAMERA: &str = "viz.camera";
    pub const MEASURE: &str = "viz.measure";
    pub const POINTCLOUD: &str = "viz.pointcloud";
    pub const CAD: &str = "viz.cad";
    pub const ANNOTATE: &str = "viz.annotate";
    pub const EXPORT: &str = "viz.export";
}

/// Inserts the default resources the enabled subsystems expect.
pub fn install_resources(world: &mut World) {
    use tpt_nova_viz_core::FrameTime;
    world.add_resource(FrameTime::default());
    #[cfg(feature = "camera")]
    {
        use tpt_nova_viz_camera::{CameraInput, Viewport};
        world.add_resource(CameraInput::default());
        world.add_resource(Viewport {
            width: 1280,
            height: 720,
        });
    }
    #[cfg(feature = "measure")]
    {
        use tpt_nova_viz_measure::{MeasurementHistory, MeasurementSurface, MeasurementTool};
        world.add_resource(MeasurementTool::default());
        world.add_resource(MeasurementHistory::default());
        world.add_resource(MeasurementSurface::default());
    }
    #[cfg(feature = "pointcloud")]
    world.add_resource(tpt_nova_viz_pointcloud::ChunkStreamer::new(50_000_000, 64));
    #[cfg(feature = "cad")]
    {
        use tpt_nova_viz_cad::{CadExplode, CadParseQueue, CadSelection};
        world.add_resource(CadParseQueue::default());
        world.add_resource(CadSelection::default());
        world.add_resource(CadExplode::default());
    }
    #[cfg(feature = "export")]
    world.add_resource(tpt_nova_viz_export::ExportJobs::default());
}

/// Adds the enabled systems to `schedule`, one stage per subsystem, in [`stages`] order.
pub fn install_systems(schedule: &mut Schedule) {
    #[cfg(feature = "camera")]
    {
        use tpt_nova_viz_camera::{
            viz_camera_fit_system, viz_camera_input_system, viz_camera_update_system,
        };
        schedule.add_system_to(stages::INPUT, viz_camera_input_system);
        schedule.add_system_to(stages::CAMERA, viz_camera_fit_system);
        schedule.add_system_to(stages::CAMERA, viz_camera_update_system);
    }
    #[cfg(feature = "measure")]
    schedule.add_system_to(
        stages::MEASURE,
        tpt_nova_viz_measure::measurement_update_system,
    );
    #[cfg(feature = "pointcloud")]
    {
        use tpt_nova_viz_pointcloud::{
            pointcloud_cleanup_system, pointcloud_lod_system, pointcloud_stream_system,
        };
        schedule.add_system_to(stages::POINTCLOUD, pointcloud_lod_system);
        schedule.add_system_to(stages::POINTCLOUD, pointcloud_stream_system);
        schedule.add_system_to(stages::POINTCLOUD, pointcloud_cleanup_system);
    }
    #[cfg(feature = "cad")]
    {
        use tpt_nova_viz_cad::{cad_explode_system, cad_parse_system, cad_select_system};
        schedule.add_system_to(stages::CAD, cad_parse_system);
        schedule.add_system_to(stages::CAD, cad_select_system);
        schedule.add_system_to(stages::CAD, cad_explode_system);
    }
    #[cfg(feature = "annotate")]
    schedule.add_system_to(
        stages::ANNOTATE,
        tpt_nova_viz_annotate::annotation_layer_system,
    );
    #[cfg(feature = "export")]
    schedule.add_system_to(stages::EXPORT, tpt_nova_viz_export::export_progress_system);
}

/// Failure while installing the default drivers.
#[derive(Debug)]
pub enum InstallError {
    /// A driver could not be constructed (for example, an invalid id).
    Driver(DriverError),
    /// The registry refused the driver (duplicate registration or unknown version).
    Registry(RegistryError),
}

impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InstallError::Driver(e) => write!(f, "driver construction failed: {e}"),
            InstallError::Registry(e) => write!(f, "driver registry refused: {e}"),
        }
    }
}

impl std::error::Error for InstallError {}

impl From<DriverError> for InstallError {
    fn from(e: DriverError) -> Self {
        InstallError::Driver(e)
    }
}

impl From<RegistryError> for InstallError {
    fn from(e: RegistryError) -> Self {
        InstallError::Registry(e)
    }
}

/// Registers and activates the default driver for each enabled subsystem, at version 1.0.0:
///
/// - `measurement_calc` (Euclidean distance) for `Measurement`
/// - `pointcloud_lod` for `PointCloud`
/// - `viz_camera_control` for `VizCamera`
///
/// Each driver is activated as soon as it is registered, so the registry is usable at once.
pub fn install_drivers(registry: &DriverRegistry) -> Result<(), InstallError> {
    #[cfg(feature = "measure")]
    {
        use tpt_nova_viz_measure::{EuclideanDistance, Measurement, MeasurementCalcDriver};
        let v = DriverVersion::new(1, 0, 0);
        let driver =
            MeasurementCalcDriver::new("measurement_calc", v, Box::new(EuclideanDistance))?;
        registry.register(Arc::new(driver))?;
        registry.activate(tpt_nova_ecs::ComponentTypeId::of::<Measurement>(), v)?;
    }
    #[cfg(feature = "pointcloud")]
    {
        use tpt_nova_viz_pointcloud::{PointCloud, PointCloudLodDriver};
        let v = DriverVersion::new(1, 0, 0);
        let driver = PointCloudLodDriver::new("pointcloud_lod", v)?;
        registry.register(Arc::new(driver))?;
        registry.activate(tpt_nova_ecs::ComponentTypeId::of::<PointCloud>(), v)?;
    }
    #[cfg(feature = "camera")]
    {
        use tpt_nova_viz_camera::{CameraControlDriver, VizCamera};
        let v = DriverVersion::new(1, 0, 0);
        let driver = CameraControlDriver::new("viz_camera_control", v)?;
        registry.register(Arc::new(driver))?;
        registry.activate(tpt_nova_ecs::ComponentTypeId::of::<VizCamera>(), v)?;
    }
    let _ = registry;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_drivers_register_and_activate() {
        let registry = DriverRegistry::new();
        install_drivers(&registry).unwrap();
        #[cfg(feature = "measure")]
        assert!(registry
            .active(tpt_nova_ecs::ComponentTypeId::of::<
                tpt_nova_viz_measure::Measurement,
            >())
            .is_some());
        #[cfg(feature = "pointcloud")]
        assert!(registry
            .active(tpt_nova_ecs::ComponentTypeId::of::<
                tpt_nova_viz_pointcloud::PointCloud,
            >())
            .is_some());
        #[cfg(feature = "camera")]
        assert!(registry
            .active(tpt_nova_ecs::ComponentTypeId::of::<
                tpt_nova_viz_camera::VizCamera,
            >())
            .is_some());
        // Installing twice is rejected rather than silently replacing a driver.
        assert!(install_drivers(&registry).is_err());
    }

    #[test]
    fn schedule_runs_with_all_resources_installed() {
        let mut world = World::new();
        install_resources(&mut world);
        let mut schedule = Schedule::new();
        install_systems(&mut schedule);
        // Empty world: every system must tolerate missing entities.
        schedule.run(&mut world);
        schedule.run(&mut world);
        assert!(world.resource::<tpt_nova_viz_core::FrameTime>().is_some());
    }
}
