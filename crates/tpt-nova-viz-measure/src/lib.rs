// SPDX-License-Identifier: MIT OR Apache-2.0
//! Precision measurement tools for tpt-nova-viz.
//!
//! All calculations run in `f64`. Input points must already be in metres (convert model
//! units with `CadUnits::convert` first). Implemented: distance (Euclidean and approximate
//! geodesic), 3-point and 2-line angles, polygon area, closed-mesh volume, radius and
//! diameter from three points, unit conversion, snap-to-surface, point placement, history
//! with JSON export, the `measurement_calc_driver` hot-swap, and a CPU line overlay
//! (`render_measurement`). Arcs and text labels are not drawn yet.

mod calc;
mod components;
mod driver;
mod history;
mod render;
mod snap;
mod systems;

pub use render::{
    label_anchor, measurement_render_system, render_measurement, render_measurement_label,
};

pub use calc::{
    angle_between_lines, angle_three_point, circle_radius, closest_point_on_triangle, polygon_area,
    triangle_mesh_volume, MeasureError,
};
pub use components::{Measurement, MeasurementKind, MeasurementTool, MeasurementUnit};
pub use driver::{DistanceStrategy, EuclideanDistance, GeodesicDistance, MeasurementCalcDriver};
pub use history::{HistoryEntry, MeasurementHistory};
pub use snap::snap_to_surface;
pub use systems::{
    measurement_input_system, measurement_update_system, ActiveDistanceStrategy, MeasurementSurface,
};
