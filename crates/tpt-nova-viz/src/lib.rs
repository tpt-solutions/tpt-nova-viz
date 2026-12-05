// SPDX-License-Identifier: MIT OR Apache-2.0
//! # tpt-nova-viz
//!
//! Visualization domain extension for [tpt-nova](https://github.com/tpt-solutions/tpt-nova):
//! point clouds, CAD meshes, measurement, annotation, volumetric data, precision camera
//! controls and export. Each subsystem is a feature-gated crate re-exported here.
//!
//! [`install_resources`] and [`install_systems`] register the CPU-side systems with a
//! `tpt-nova-ecs` world and schedule. Drivers are registered with `tpt-nova-drivers`
//! (see the `measurement_calc` hot-swap in the tests).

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

#[cfg(test)]
mod tests {
    use super::*;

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
