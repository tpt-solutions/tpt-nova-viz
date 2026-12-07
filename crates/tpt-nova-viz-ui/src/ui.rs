// SPDX-License-Identifier: MIT OR Apache-2.0
//! The egui layout: a controls panel on the left and the viewport filling the rest.
use crate::scene::{
    ViewMode, ViewerState, EXPORT_SCALE_MAX, LEVEL_RANGE, POINT_SIZE_RANGE, WINDOW_RANGE,
};
use egui::{CentralPanel, Image, Panel, ScrollArea, Slider, TextureId, Ui, Vec2};
use tpt_nova_viz_core::Color;
use tpt_nova_viz_volume::{Curve, TransferFunction};

/// Value a newly added control point or opacity point starts at, over normalised `0..=1`.
const NEW_POINT_VALUE: f32 = 0.5;

/// Lays out the controls and the viewport in `ui`. The viewport is shown from `texture` when
/// one is given. Returns the size of the viewport area in points, so the caller can size the
/// render target to match.
pub fn viewer_ui(ui: &mut Ui, state: &mut ViewerState, texture: Option<TextureId>) -> Vec2 {
    Panel::left("controls")
        .resizable(false)
        .default_size(200.0)
        .show(ui, |ui| {
            // The volume controls and the transfer editor are taller than a small window.
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.heading("Viewer");
                    ui.separator();
                    ui.label("Show");
                    ui.radio_value(&mut state.mode, ViewMode::Volume, "Volume");
                    ui.radio_value(&mut state.mode, ViewMode::Points, "Points");
                    ui.separator();
                    match state.mode {
                        ViewMode::Volume => {
                            ui.label("Window");
                            ui.add(Slider::new(&mut state.window, WINDOW_RANGE));
                            ui.label("Level");
                            ui.add(Slider::new(&mut state.level, LEVEL_RANGE));
                            ui.separator();
                            ui.label("DICOM folder");
                            ui.text_edit_singleline(&mut state.dicom_path);
                            if ui.button("Load").clicked() {
                                state.load_requested = true;
                            }
                            ui.label(state.status.as_str());
                            ui.separator();
                            transfer_editor(ui, &mut state.transfer);
                        }
                        ViewMode::Points => {
                            ui.label("Point size");
                            ui.add(
                                Slider::new(&mut state.point_size, POINT_SIZE_RANGE).suffix(" px"),
                            );
                        }
                    }
                    ui.separator();
                    ui.label("Save image as");
                    ui.text_edit_singleline(&mut state.export_path);
                    ui.label("Size (x viewport)");
                    ui.add(Slider::new(&mut state.export_scale, 1..=EXPORT_SCALE_MAX).suffix("x"));
                    if ui.button("Export image").clicked() {
                        state.export_requested = true;
                    }
                });
        });

    let mut viewport = Vec2::ZERO;
    CentralPanel::default().show(ui, |ui| {
        viewport = ui.available_size();
        match texture {
            Some(id) => {
                ui.add(Image::new(egui::load::SizedTexture::new(id, viewport)));
            }
            None => {
                ui.label("Viewport unavailable");
            }
        }
    });
    viewport
}

/// Edits the colour control points and the opacity curve of `tf`, over normalised values.
fn transfer_editor(ui: &mut Ui, tf: &mut TransferFunction) {
    ui.label("Colour");
    let mut changed = false;
    let mut remove_colour = None;
    for (i, point) in tf.control_points.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            changed |= ui.add(Slider::new(&mut point.value, 0.0..=1.0)).changed();
            let mut rgb = [point.color.r, point.color.g, point.color.b];
            if ui.color_edit_button_rgb(&mut rgb).changed() {
                point.color = Color {
                    r: rgb[0],
                    g: rgb[1],
                    b: rgb[2],
                    a: point.color.a,
                };
                changed = true;
            }
            if ui.small_button("x").clicked() {
                remove_colour = Some(i);
            }
        });
    }
    if let Some(i) = remove_colour {
        tf.remove_control_point(i);
        changed = true;
    }
    if ui.button("Add colour point").clicked() {
        tf.add_control_point(NEW_POINT_VALUE, Color::WHITE);
        changed = true;
    }
    if changed {
        sort_control_points(tf);
    }

    ui.label("Opacity");
    let mut opacity = tf.opacity_curve.points().to_vec();
    let mut opacity_changed = false;
    let mut remove_opacity = None;
    for (i, (x, y)) in opacity.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            opacity_changed |= ui.add(Slider::new(x, 0.0..=1.0)).changed();
            opacity_changed |= ui.add(Slider::new(y, 0.0..=1.0)).changed();
            if ui.small_button("x").clicked() {
                remove_opacity = Some(i);
            }
        });
    }
    if let Some(i) = remove_opacity {
        opacity.remove(i);
        opacity_changed = true;
    }
    if ui.button("Add opacity point").clicked() {
        opacity.push((NEW_POINT_VALUE, 1.0));
        opacity_changed = true;
    }
    if opacity_changed {
        // `Curve::new` sorts by position, so a dragged point may swap places with its neighbour.
        tf.opacity_curve = Curve::new(opacity);
    }

    if ui.button("Reset transfer").clicked() {
        *tf = TransferFunction::default();
    }
}

/// Keeps the colour control points ordered by value, which the renderer's search relies on.
fn sort_control_points(tf: &mut TransferFunction) {
    tf.control_points
        .sort_by(|a, b| a.value.total_cmp(&b.value));
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, RawInput, Rect};
    use tpt_nova_viz_volume::TransferControlPoint;

    #[test]
    fn viewport_fills_the_window_beside_the_controls() {
        let ctx = egui::Context::default();
        let mut state = ViewerState::default();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
            ..Default::default()
        };
        let mut viewport = Vec2::ZERO;
        let mut output = ctx.run_ui(input, |ui| {
            viewport = viewer_ui(ui, &mut state, None);
        });
        // No renderer applies the texture uploads here, so clear them before the drop.
        output.textures_delta.clear();
        assert!(
            viewport.x > 0.0 && viewport.x < 800.0,
            "width {}",
            viewport.x
        );
        assert!(
            viewport.y > 0.0 && viewport.y <= 600.0,
            "height {}",
            viewport.y
        );
    }

    #[test]
    fn colour_points_are_sorted_after_editing() {
        let point = |value| TransferControlPoint {
            value,
            color: Color::WHITE,
        };
        let mut tf = TransferFunction {
            control_points: vec![point(0.9), point(0.1), point(0.5)],
            opacity_curve: Curve::linear(0.0, 1.0, 0.0, 1.0),
        };
        sort_control_points(&mut tf);
        let values: Vec<f32> = tf.control_points.iter().map(|p| p.value).collect();
        assert_eq!(values, vec![0.1, 0.5, 0.9]);
    }

    #[test]
    fn editor_frame_runs_without_a_renderer() {
        // Drives the Volume controls once, including the transfer editor, to catch layout panics.
        let ctx = egui::Context::default();
        let mut state = ViewerState::default();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            viewer_ui(ui, &mut state, None);
        });
        output.textures_delta.clear();
        assert_eq!(state.mode, ViewMode::Volume);
        assert!(!state.transfer.control_points.is_empty());
    }
}
