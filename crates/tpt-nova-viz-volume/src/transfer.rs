// SPDX-License-Identifier: MIT OR Apache-2.0
//! Piecewise-linear curves and transfer-function evaluation.
use crate::{TransferControlPoint, TransferFunction};
use tpt_nova_viz_core::Color;

impl TransferFunction {
    /// A named starting point for the transfer function, or `None` for an unknown name. `grey` is
    /// the default; `bone` shows the dense values; `heat` runs from dark red to white.
    pub fn preset(name: &str) -> Option<Self> {
        let point = |value: f32, r: f32, g: f32, b: f32| TransferControlPoint {
            value,
            color: Color::rgb(r, g, b),
        };
        match name {
            "grey" => Some(Self::default()),
            "bone" => Some(Self {
                control_points: vec![
                    point(0.0, 0.0, 0.0, 0.0),
                    point(0.5, 0.8, 0.6, 0.45),
                    point(1.0, 1.0, 0.98, 0.92),
                ],
                opacity_curve: Curve::new(vec![(0.0, 0.0), (0.4, 0.0), (0.7, 0.6), (1.0, 1.0)]),
            }),
            "heat" => Some(Self {
                control_points: vec![
                    point(0.0, 0.0, 0.0, 0.0),
                    point(0.35, 0.7, 0.05, 0.0),
                    point(0.7, 1.0, 0.8, 0.1),
                    point(1.0, 1.0, 1.0, 1.0),
                ],
                opacity_curve: Curve::linear(0.0, 1.0, 0.0, 1.0),
            }),
            _ => None,
        }
    }
}

/// Piecewise-linear curve over x. Points are kept sorted by x; evaluation clamps at the ends.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    points: Vec<(f32, f32)>,
}

impl Curve {
    pub fn new(mut points: Vec<(f32, f32)>) -> Self {
        points.retain(|(x, y)| x.is_finite() && y.is_finite());
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self { points }
    }

    /// Straight line from `(x0, y0)` to `(x1, y1)`.
    pub fn linear(x0: f32, x1: f32, y0: f32, y1: f32) -> Self {
        Self::new(vec![(x0, y0), (x1, y1)])
    }

    pub fn points(&self) -> &[(f32, f32)] {
        &self.points
    }

    pub fn insert(&mut self, x: f32, y: f32) {
        self.points.push((x, y));
        self.points.sort_by(|a, b| a.0.total_cmp(&b.0));
    }

    /// Removes the point at `index`, if it exists.
    pub fn remove(&mut self, index: usize) -> Option<(f32, f32)> {
        (index < self.points.len()).then(|| self.points.remove(index))
    }

    pub fn eval(&self, x: f32) -> f32 {
        match self.points.as_slice() {
            [] => 0.0,
            [only] => only.1,
            pts => {
                if x <= pts[0].0 {
                    return pts[0].1;
                }
                if x >= pts[pts.len() - 1].0 {
                    return pts[pts.len() - 1].1;
                }
                let i = pts.partition_point(|p| p.0 <= x).max(1);
                let (x0, y0) = pts[i - 1];
                let (x1, y1) = pts[i];
                if x1 == x0 {
                    y1
                } else {
                    y0 + (y1 - y0) * (x - x0) / (x1 - x0)
                }
            }
        }
    }
}

impl TransferFunction {
    /// Adds a colour control point at `value`, keeping the list sorted by value. Non-finite
    /// values are ignored. Returns the index the point was inserted at.
    pub fn add_control_point(&mut self, value: f32, color: Color) -> Option<usize> {
        if !value.is_finite() {
            return None;
        }
        let index = self.control_points.partition_point(|c| c.value <= value);
        self.control_points
            .insert(index, TransferControlPoint { value, color });
        Some(index)
    }

    /// Removes the colour control point at `index`, if it exists.
    pub fn remove_control_point(&mut self, index: usize) -> Option<TransferControlPoint> {
        (index < self.control_points.len()).then(|| self.control_points.remove(index))
    }

    /// Colour and opacity (alpha) for a scalar value.
    pub fn evaluate(&self, value: f32) -> Color {
        let cps = &self.control_points;
        let rgb = match cps.as_slice() {
            [] => Color::BLACK,
            [only] => only.color,
            cps => {
                if value <= cps[0].value {
                    cps[0].color
                } else if value >= cps[cps.len() - 1].value {
                    cps[cps.len() - 1].color
                } else {
                    let i = cps.partition_point(|c| c.value <= value).max(1);
                    let (a, b) = (&cps[i - 1], &cps[i]);
                    let span = b.value - a.value;
                    let t = if span > 0.0 {
                        (value - a.value) / span
                    } else {
                        0.0
                    };
                    a.color.lerp(b.color, t)
                }
            }
        };
        Color::rgba(
            rgb.r,
            rgb.g,
            rgb.b,
            self.opacity_curve.eval(value).clamp(0.0, 1.0),
        )
    }
}

/// Maps `value` into `0..=1` for display with the given window width and centre (level).
pub fn window_level(value: f32, window: f32, level: f32) -> f32 {
    if window <= 0.0 {
        return if value >= level { 1.0 } else { 0.0 };
    }
    ((value - (level - window * 0.5)) / window).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn presets_are_sorted_and_unknown_names_are_refused() {
        for name in ["grey", "bone", "heat"] {
            let tf = TransferFunction::preset(name).unwrap();
            let values: Vec<f32> = tf.control_points.iter().map(|p| p.value).collect();
            assert!(
                values.windows(2).all(|w| w[0] <= w[1]),
                "{name} is not sorted"
            );
            assert!(values.len() >= 2);
        }
        assert!(TransferFunction::preset("rainbow").is_none());
    }

    #[test]
    fn heat_runs_from_dark_to_white() {
        let tf = TransferFunction::preset("heat").unwrap();
        let low = tf.evaluate(0.0);
        let high = tf.evaluate(1.0);
        assert!(low.r < 0.01 && low.g < 0.01 && low.b < 0.01);
        assert!(high.r > 0.99 && high.g > 0.99 && high.b > 0.99);
    }

    use super::*;

    #[test]
    fn curve_interpolates_and_clamps() {
        let c = Curve::new(vec![(1.0, 1.0), (0.0, 0.0), (2.0, 0.0)]);
        assert!((c.eval(0.5) - 0.5).abs() < 1e-6);
        assert_eq!(c.eval(-5.0), 0.0);
        assert_eq!(c.eval(9.0), 0.0);
        let mut c2 = c.clone();
        assert_eq!(c2.remove(1), Some((1.0, 1.0)));
        assert!(c2.remove(10).is_none());
    }

    #[test]
    fn transfer_blends_colour_and_opacity() {
        let tf = TransferFunction {
            control_points: vec![
                TransferControlPoint {
                    value: 0.0,
                    color: Color::BLACK,
                },
                TransferControlPoint {
                    value: 100.0,
                    color: Color::WHITE,
                },
            ],
            opacity_curve: Curve::linear(0.0, 100.0, 0.0, 0.5),
        };
        let c = tf.evaluate(50.0);
        assert!((c.r - 0.5).abs() < 1e-6);
        assert!((c.a - 0.25).abs() < 1e-6);
    }

    #[test]
    fn window_level_maps_into_unit_range() {
        assert_eq!(window_level(-300.0, 400.0, 40.0), 0.0);
        assert!((window_level(-100.0, 400.0, 40.0) - 0.15).abs() < 1e-6);
        assert!((window_level(40.0, 400.0, 40.0) - 0.5).abs() < 1e-6);
        assert_eq!(window_level(1000.0, 400.0, 40.0), 1.0);
    }
}

#[cfg(test)]
mod edit_tests {
    use super::*;

    #[test]
    fn control_points_stay_sorted_and_removable() {
        let mut tf = TransferFunction {
            control_points: vec![TransferControlPoint {
                value: 0.0,
                color: Color::BLACK,
            }],
            opacity_curve: Curve::new(vec![(0.0, 0.0), (1.0, 1.0)]),
        };
        assert_eq!(
            tf.add_control_point(1.0, Color::rgba(1.0, 1.0, 1.0, 1.0)),
            Some(1)
        );
        assert_eq!(
            tf.add_control_point(0.5, Color::rgba(1.0, 0.0, 0.0, 1.0)),
            Some(1)
        );
        assert_eq!(tf.add_control_point(f32::NAN, Color::BLACK), None);
        let values: Vec<f32> = tf.control_points.iter().map(|c| c.value).collect();
        assert_eq!(values, vec![0.0, 0.5, 1.0]);
        assert_eq!(tf.remove_control_point(1).map(|c| c.value), Some(0.5));
        assert!(tf.remove_control_point(9).is_none());
        assert_eq!(tf.control_points.len(), 2);
    }
}
