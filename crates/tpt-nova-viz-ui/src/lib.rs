// SPDX-License-Identifier: MIT OR Apache-2.0
//! Desktop viewer for tpt-nova-viz: a wgpu viewport drawn inside an egui window.
//!
//! `tpt-nova-viz-render` draws the scene into a texture on the same wgpu device that egui draws
//! with. The texture is registered with egui as a native texture and shown in the central
//! panel. egui-winit handles input. [`run`] opens the window and runs until it is closed.
//!
//! Set `TPT_VIEWER_FRAMES` to a number of frames to exit after that many, for smoke tests.
mod app;
mod cloud;
mod export;
mod load;
mod report;
mod scene;
mod ui;

pub use app::run;
pub use scene::{camera, demo_scene, ViewerState, POINT_SIZE_RANGE};
pub use ui::viewer_ui;
