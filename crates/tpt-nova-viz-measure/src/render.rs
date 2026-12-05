// SPDX-License-Identifier: MIT OR Apache-2.0
//! CPU overlay for measurements: the defining points joined by lines.
//!
//! Angles draw their two legs, areas draw the closed outline, and distance, radius and
//! diameter draw the points as an open polyline. Arcs for angles and radii, and text labels,
//! are not drawn yet; those need the renderer's text and arc support.
use crate::components::{Measurement, MeasurementKind};
use tpt_nova_viz_core::{draw_world_polyline, DMat4, Dash, RgbaImage};

/// Draws one measurement into `img`. Hidden measurements and volumes (no overlay) are skipped.
pub fn render_measurement(
    img: &mut RgbaImage,
    view_proj: DMat4,
    m: &Measurement,
    rgba: [u8; 4],
    dash: Option<Dash>,
) {
    if !m.visible {
        return;
    }
    match m.kind {
        MeasurementKind::Volume => {}
        MeasurementKind::Area => {
            draw_world_polyline(img, view_proj, &m.points, true, rgba, dash);
        }
        MeasurementKind::Distance
        | MeasurementKind::Angle
        | MeasurementKind::Radius
        | MeasurementKind::Diameter => {
            draw_world_polyline(img, view_proj, &m.points, false, rgba, dash);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::MeasurementUnit;
    use tpt_nova_viz_core::DVec3;

    fn ortho() -> DMat4 {
        DMat4::orthographic_rh(0.0, 10.0, 0.0, 10.0, -1.0, 1.0)
    }

    fn count_set(img: &RgbaImage) -> usize {
        img.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] != 0)
            .count()
    }

    #[test]
    fn distance_draws_a_line_between_its_points() {
        let m = Measurement::new(
            MeasurementKind::Distance,
            MeasurementUnit::Meters,
            vec![DVec3::new(1.0, 5.0, 0.0), DVec3::new(9.0, 5.0, 0.0)],
        );
        let mut img = RgbaImage::new(10, 10);
        render_measurement(&mut img, ortho(), &m, [255, 255, 0, 255], None);
        // Row for world y = 5 is pixel row 5 (y flipped: 10 - 5 = 5).
        assert_eq!(img.get(3, 5), [255, 255, 0, 255]);
        assert!(count_set(&img) >= 8);
    }

    #[test]
    fn hidden_and_volume_measurements_draw_nothing() {
        let mut hidden = Measurement::new(
            MeasurementKind::Distance,
            MeasurementUnit::Meters,
            vec![DVec3::new(1.0, 5.0, 0.0), DVec3::new(9.0, 5.0, 0.0)],
        );
        hidden.visible = false;
        let mut img = RgbaImage::new(10, 10);
        render_measurement(&mut img, ortho(), &hidden, [255; 4], None);
        assert_eq!(count_set(&img), 0);

        let volume = Measurement::new(
            MeasurementKind::Volume,
            MeasurementUnit::Meters,
            vec![DVec3::ZERO, DVec3::X, DVec3::Y],
        );
        render_measurement(&mut img, ortho(), &volume, [255; 4], None);
        assert_eq!(count_set(&img), 0);
    }
}
