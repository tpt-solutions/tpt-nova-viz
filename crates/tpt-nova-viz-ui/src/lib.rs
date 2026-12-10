// SPDX-License-Identifier: MIT OR Apache-2.0
//! Desktop viewer for tpt-nova-viz: a CPU frame, drawn with the immediate-mode widgets of
//! `tpt-nova-viz-gui` and shown in a `tpt-window` window. The scene and the volume are drawn by
//! `tpt-nova-viz-soft`. [`run`] opens the window and runs until it is closed.
//!
//! Set `TPT_VIEWER_FRAMES` to a number of frames to exit after that many, for smoke tests.
mod app;
mod cloud;
mod export;
mod gpu;
mod load;
mod report;
mod scene;
mod ui;

pub use app::run;
pub use scene::{camera, demo_scene, ViewerState, POINT_SIZE_RANGE};
