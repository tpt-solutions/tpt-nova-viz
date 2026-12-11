// SPDX-License-Identifier: MIT OR Apache-2.0
//! Precision camera controls: orbit, pan, zoom, fly and walk, orthographic and fisheye
//! projections, zoom-to-fit, constraints and damping. All state is `f64`; render-space
//! positions are produced relative to the eye (see `tpt_nova_viz_core::rebase`).
//!
//! Angles are radians. The world is Y-up. The camera orbits `target` at `distance`.
//! The mouse, keyboard and touch events themselves are mapped to [`CameraInput`] by the caller.

mod camera;
mod constraints;
mod driver;
mod framed;
mod projection;
mod systems;

pub use camera::{CameraConstraints, VizCamera, VizCameraMode};
pub use constraints::{damp, fit_distance};
pub use driver::CameraControlDriver;
pub use framed::framed_view;
pub use projection::{
    FisheyeProjection, OrthographicProjection, PerspectiveProjection, ProjectionDriver,
};
pub use systems::{
    viz_camera_fit_system, viz_camera_input_system, viz_camera_update_system, ActiveVizCamera,
    CameraFitRequest, CameraInput, Viewport,
};
