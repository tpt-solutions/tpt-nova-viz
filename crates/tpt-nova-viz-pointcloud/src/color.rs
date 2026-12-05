// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::{ColorMode, Point};
use tpt_nova_viz_core::{Aabb, Color};

/// Colours for `points` under `mode`. `bounds` is the cloud's bounds (used for height ramps).
pub fn map_colors(points: &[Point], mode: ColorMode, bounds: &Aabb) -> Vec<Color> {
    match mode {
        ColorMode::Uniform(c) => vec![c; points.len()],
        ColorMode::ByHeight { min, max } => {
            let z0 = bounds.min.z;
            let span = (bounds.max.z - z0).max(f64::EPSILON);
            points
                .iter()
                .map(|p| min.lerp(max, ((p.position.z - z0) / span) as f32))
                .collect()
        }
        ColorMode::ByIntensity => {
            let max = points.iter().map(|p| p.intensity).max().unwrap_or(1).max(1) as f32;
            points
                .iter()
                .map(|p| {
                    let v = p.intensity as f32 / max;
                    Color::rgb(v, v, v)
                })
                .collect()
        }
        ColorMode::ByClassification => points
            .iter()
            .map(|p| classification_color(p.classification))
            .collect(),
        ColorMode::ByRgb => points
            .iter()
            .map(|p| Color::from_rgb8(p.rgb[0], p.rgb[1], p.rgb[2]))
            .collect(),
    }
}

/// ASPRS standard classes get fixed colours; everything else is neutral grey.
fn classification_color(class: u8) -> Color {
    match class {
        2 => Color::rgb(0.55, 0.40, 0.22),     // ground
        3..=5 => Color::rgb(0.20, 0.65, 0.25), // vegetation
        6 => Color::rgb(0.80, 0.25, 0.20),     // building
        7 => Color::rgb(1.0, 0.0, 1.0),        // low noise
        9 => Color::rgb(0.15, 0.40, 0.85),     // water
        _ => Color::rgb(0.6, 0.6, 0.6),
    }
}

/// Screen-space point size that shrinks with distance: `base` at `reference_distance`,
/// scaled by `sqrt(reference / distance)` and clamped to `min..=max`.
pub fn attenuate_point_size(
    base: f32,
    distance: f64,
    reference_distance: f64,
    min: f32,
    max: f32,
) -> f32 {
    let d = distance.max(f64::EPSILON);
    let scale = (reference_distance.max(f64::EPSILON) / d).sqrt() as f32;
    (base * scale).clamp(min, max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tpt_nova_viz_core::DVec3;

    #[test]
    fn height_ramp_endpoints() {
        let pts = [
            Point::at(DVec3::new(0.0, 0.0, 0.0)),
            Point::at(DVec3::new(0.0, 0.0, 10.0)),
        ];
        let b = Aabb::from_points(pts.iter().map(|p| p.position));
        let c = map_colors(
            &pts,
            ColorMode::ByHeight {
                min: Color::BLACK,
                max: Color::WHITE,
            },
            &b,
        );
        assert_eq!(c[0], Color::BLACK);
        assert_eq!(c[1], Color::WHITE);
    }

    #[test]
    fn attenuation_is_clamped_and_monotonic() {
        let near = attenuate_point_size(4.0, 1.0, 10.0, 1.0, 8.0);
        let far = attenuate_point_size(4.0, 40.0, 10.0, 1.0, 8.0);
        assert!(near > far);
        assert_eq!(attenuate_point_size(4.0, 0.0, 10.0, 1.0, 8.0), 8.0);
        assert_eq!(attenuate_point_size(4.0, 1e9, 10.0, 1.0, 8.0), 1.0);
    }
}
