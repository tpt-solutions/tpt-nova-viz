// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::calc::{
    angle_between_lines, angle_three_point, circle_radius, polygon_area, triangle_mesh_volume,
    MeasureError,
};
use crate::{DistanceStrategy, EuclideanDistance};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;
use tpt_nova_ecs::Component;
use tpt_nova_viz_core::DVec3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MeasurementKind {
    Distance,
    Angle,
    Area,
    Volume,
    Radius,
    Diameter,
}

impl MeasurementKind {
    /// Points needed to finish the measurement, or `None` for open-ended kinds (area, volume).
    pub fn required_points(self) -> Option<usize> {
        match self {
            MeasurementKind::Distance => Some(2),
            MeasurementKind::Angle => Some(3),
            MeasurementKind::Radius | MeasurementKind::Diameter => Some(3),
            MeasurementKind::Area | MeasurementKind::Volume => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MeasurementUnit {
    Millimeters,
    Centimeters,
    Meters,
    Kilometers,
    Inches,
    Feet,
    Degrees,
    Radians,
    SquareMeters,
    CubicMeters,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dimension {
    Length,
    Angle,
    Area,
    Volume,
}

impl MeasurementUnit {
    pub(crate) fn dimension(self) -> Dimension {
        match self {
            MeasurementUnit::Millimeters
            | MeasurementUnit::Centimeters
            | MeasurementUnit::Meters
            | MeasurementUnit::Kilometers
            | MeasurementUnit::Inches
            | MeasurementUnit::Feet => Dimension::Length,
            MeasurementUnit::Degrees | MeasurementUnit::Radians => Dimension::Angle,
            MeasurementUnit::SquareMeters => Dimension::Area,
            MeasurementUnit::CubicMeters => Dimension::Volume,
        }
    }

    /// Size of one unit in SI base units (metres, radians, m², m³).
    pub fn si_per_unit(self) -> f64 {
        match self {
            MeasurementUnit::Millimeters => 0.001,
            MeasurementUnit::Centimeters => 0.01,
            MeasurementUnit::Meters => 1.0,
            MeasurementUnit::Kilometers => 1000.0,
            MeasurementUnit::Inches => 0.0254,
            MeasurementUnit::Feet => 0.3048,
            MeasurementUnit::Degrees => PI / 180.0,
            MeasurementUnit::Radians => 1.0,
            MeasurementUnit::SquareMeters => 1.0,
            MeasurementUnit::CubicMeters => 1.0,
        }
    }

    /// Converts an SI value (metres, radians, m², m³) into this unit.
    pub(crate) fn convert_from_si(self, si: f64) -> Result<f64, MeasureError> {
        let base = match self.dimension() {
            Dimension::Length => MeasurementUnit::Meters,
            Dimension::Angle => MeasurementUnit::Radians,
            Dimension::Area => MeasurementUnit::SquareMeters,
            Dimension::Volume => MeasurementUnit::CubicMeters,
        };
        base.convert(si, self)
    }

    /// Converts a value from `self` to `to`. Fails when the dimensions differ.
    pub fn convert(self, value: f64, to: MeasurementUnit) -> Result<f64, MeasureError> {
        if self.dimension() != to.dimension() {
            return Err(MeasureError::UnitMismatch);
        }
        Ok(value * self.si_per_unit() / to.si_per_unit())
    }
}

/// A measurement attached to an entity. `points` are world positions in metres.
#[derive(Debug, Clone, PartialEq)]
pub struct Measurement {
    pub kind: MeasurementKind,
    pub points: Vec<DVec3>,
    /// Last computed value in `unit`; `NaN` when the points are invalid.
    pub value: f64,
    pub unit: MeasurementUnit,
    pub visible: bool,
    pub label: String,
}

impl Component for Measurement {}

impl Measurement {
    pub fn new(kind: MeasurementKind, unit: MeasurementUnit, points: Vec<DVec3>) -> Self {
        let mut m = Self {
            kind,
            points,
            value: f64::NAN,
            unit,
            visible: true,
            label: String::new(),
        };
        let _ = m.recalculate();
        m
    }

    /// Recomputes `value` with the Euclidean distance rule. Returns the error, if any.
    pub fn recalculate(&mut self) -> Result<f64, MeasureError> {
        self.recalculate_with(&EuclideanDistance, &[])
    }

    /// Recomputes `value`, using `strategy` for distances and `surface` for geodesic work.
    pub fn recalculate_with(
        &mut self,
        strategy: &dyn DistanceStrategy,
        surface: &[[DVec3; 3]],
    ) -> Result<f64, MeasureError> {
        let result = (|| {
            let expected = kind_dimension(self.kind);
            if self.unit.dimension() != expected {
                return Err(MeasureError::UnitMismatch);
            }
            let si = compute_si(self.kind, &self.points, strategy, surface)?;
            self.unit.convert_from_si(si)
        })();
        match result {
            Ok(value) => {
                self.value = value;
                Ok(value)
            }
            Err(e) => {
                self.value = f64::NAN;
                Err(e)
            }
        }
    }

    /// `value` formatted to `precision` decimal places with the unit symbol.
    pub fn formatted(&self, precision: u32) -> String {
        format_value(self.value, self.unit, precision)
    }
}

fn kind_dimension(kind: MeasurementKind) -> Dimension {
    match kind {
        MeasurementKind::Distance | MeasurementKind::Radius | MeasurementKind::Diameter => {
            Dimension::Length
        }
        MeasurementKind::Angle => Dimension::Angle,
        MeasurementKind::Area => Dimension::Area,
        MeasurementKind::Volume => Dimension::Volume,
    }
}

fn compute_si(
    kind: MeasurementKind,
    pts: &[DVec3],
    strategy: &dyn DistanceStrategy,
    surface: &[[DVec3; 3]],
) -> Result<f64, MeasureError> {
    let count_err = |expected: &'static str| MeasureError::PointCount {
        expected,
        got: pts.len(),
    };
    match kind {
        MeasurementKind::Distance => {
            if pts.len() != 2 {
                return Err(count_err("2"));
            }
            strategy.distance(pts[0], pts[1], surface)
        }
        MeasurementKind::Angle => match pts.len() {
            3 => angle_three_point(pts[0], pts[1], pts[2]),
            4 => angle_between_lines(pts[0], pts[1], pts[2], pts[3]),
            _ => Err(count_err("3 (angle) or 4 (two lines)")),
        },
        MeasurementKind::Area => polygon_area(pts),
        MeasurementKind::Volume => {
            if pts.len() < 12 || !pts.len().is_multiple_of(3) {
                return Err(count_err("a multiple of 3 (at least 12) for triangles"));
            }
            let tris: Vec<[DVec3; 3]> = pts
                .as_chunks::<3>()
                .0
                .iter()
                .map(|t| [t[0], t[1], t[2]])
                .collect();
            Ok(triangle_mesh_volume(&tris))
        }
        MeasurementKind::Radius => {
            if pts.len() != 3 {
                return Err(count_err("3"));
            }
            circle_radius(pts[0], pts[1], pts[2])
        }
        MeasurementKind::Diameter => {
            if pts.len() != 3 {
                return Err(count_err("3"));
            }
            circle_radius(pts[0], pts[1], pts[2]).map(|r| 2.0 * r)
        }
    }
}

/// Formats `value` with `precision` decimals and the unit's symbol. `NaN` shows as `—`.
pub fn format_value(value: f64, unit: MeasurementUnit, precision: u32) -> String {
    if !value.is_finite() {
        return "—".to_string();
    }
    let symbol = match unit {
        MeasurementUnit::Millimeters => "mm",
        MeasurementUnit::Centimeters => "cm",
        MeasurementUnit::Meters => "m",
        MeasurementUnit::Kilometers => "km",
        MeasurementUnit::Inches => "in",
        MeasurementUnit::Feet => "ft",
        MeasurementUnit::Degrees => "°",
        MeasurementUnit::Radians => "rad",
        MeasurementUnit::SquareMeters => "m²",
        MeasurementUnit::CubicMeters => "m³",
    };
    format!("{value:.*} {symbol}", precision as usize)
}

/// Interactive tool settings.
#[derive(Debug, Clone, PartialEq)]
pub struct MeasurementTool {
    pub active: bool,
    pub mode: MeasurementKind,
    pub snap_to_surface: bool,
    /// Decimal places shown in labels.
    pub precision: u32,
    /// Points placed so far for the measurement in progress.
    pub pending: Vec<DVec3>,
}

impl Default for MeasurementTool {
    fn default() -> Self {
        Self {
            active: false,
            mode: MeasurementKind::Distance,
            snap_to_surface: false,
            precision: 3,
            pending: Vec::new(),
        }
    }
}

impl MeasurementTool {
    /// Adds a placed point. Returns the completed point list when the measurement has all
    /// the points it needs; open-ended kinds only complete through [`MeasurementTool::finish`].
    pub fn place(&mut self, point: DVec3) -> Option<Vec<DVec3>> {
        if !self.active {
            return None;
        }
        self.pending.push(point);
        match self.mode.required_points() {
            Some(n) if self.pending.len() >= n => Some(std::mem::take(&mut self.pending)),
            _ => None,
        }
    }

    /// Completes an open-ended measurement (area, volume). Returns `None` if no points were placed.
    pub fn finish(&mut self) -> Option<Vec<DVec3>> {
        if self.pending.is_empty() {
            None
        } else {
            Some(std::mem::take(&mut self.pending))
        }
    }

    pub fn cancel(&mut self) {
        self.pending.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_in_units() {
        let m = Measurement::new(
            MeasurementKind::Distance,
            MeasurementUnit::Millimeters,
            vec![DVec3::ZERO, DVec3::new(0.0, 0.0, 0.0125)],
        );
        assert!((m.value - 12.5).abs() < 1e-9);
        assert_eq!(m.formatted(2), "12.50 mm");
        assert_eq!(
            MeasurementUnit::Inches
                .convert(1.0, MeasurementUnit::Millimeters)
                .unwrap(),
            25.4
        );
        assert!(MeasurementUnit::Meters
            .convert(1.0, MeasurementUnit::Degrees)
            .is_err());
    }

    #[test]
    fn angle_in_degrees_and_point_count_errors() {
        let mut m = Measurement::new(
            MeasurementKind::Angle,
            MeasurementUnit::Degrees,
            vec![DVec3::X, DVec3::ZERO, DVec3::Y],
        );
        assert!((m.value - 90.0).abs() < 1e-9);
        m.points.pop();
        assert!(matches!(
            m.recalculate(),
            Err(MeasureError::PointCount { .. })
        ));
        assert!(m.value.is_nan());
        assert_eq!(m.formatted(1), "—");
    }

    #[test]
    fn tool_completes_fixed_and_open_measurements() {
        let mut t = MeasurementTool {
            active: true,
            ..Default::default()
        };
        assert!(t.place(DVec3::ZERO).is_none());
        assert_eq!(t.place(DVec3::X).unwrap().len(), 2);
        assert!(t.pending.is_empty());
        t.mode = MeasurementKind::Area;
        t.place(DVec3::ZERO);
        assert!(t.place(DVec3::X).is_none());
        assert_eq!(t.finish().unwrap().len(), 2);
        assert!(t.finish().is_none());
        t.active = false;
        assert!(t.place(DVec3::ZERO).is_none());
    }
}
