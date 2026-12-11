// SPDX-License-Identifier: MIT OR Apache-2.0
//! Desktop viewer for tpt-nova-viz: a CPU frame, drawn with the immediate-mode widgets of
//! `tpt-nova-viz-gui` and shown in a `tpt-window` window. The scene and the volume are drawn by
//! `tpt-nova-viz-soft`. [`run`] opens the window and runs until it is closed.
//!
//! Set `TPT_VIEWER_FRAMES` to a number of frames to exit after that many, for smoke tests.
//!
//! A file can be given on the command line or dropped on the window: a volume, a point cloud, a
//! CAD model, or a session file (`*.nviz.json`) that restores a saved view.
mod app;
mod cad;
mod cloud;
mod export;
mod gpu;
mod load;
mod open;
mod recent;
mod report;
mod scene;
mod session;
mod ui;

pub use app::run;
pub use open::{classify, SourceKind};
pub use scene::{camera, demo_scene, ViewerState, POINT_SIZE_RANGE};
pub use session::{read_session, session_path, write_session, Session, SESSION_VERSION};
