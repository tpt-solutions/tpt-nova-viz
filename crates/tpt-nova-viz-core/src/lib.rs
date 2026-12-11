// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shared building blocks for the tpt-nova-viz crates.
//!
//! Positions are stored in `f64` (see [`Aabb`], [`DVec3`]) so that large scenes keep
//! sub-millimetre precision; GPU-facing data is produced as `f32` relative to a
//! camera origin via [`rebase`].

mod aabb;
mod color;
mod error;
mod frustum;
mod image;
mod occlusion;
mod raster;
mod view;

pub mod compat;
pub use aabb::Aabb;
pub use color::Color;
pub use error::{VizError, VizResult};
pub use frustum::Frustum;
pub use glam::{
    DMat3, DMat4, DQuat, DVec2, DVec3, DVec4, Mat3, Mat4, Quat, UVec3, Vec2, Vec3, Vec4,
};
pub use image::RgbaImage;
pub use occlusion::{OcclusionMap, DEFAULT_GRID};
pub use raster::{draw_line, draw_world_polyline, project_to_pixels, Dash};
pub use view::{rebase, widen, FrameTime, ViewParams};

/// Caps that bound what the file loaders allocate for a hostile or corrupt file.
pub mod limits;
