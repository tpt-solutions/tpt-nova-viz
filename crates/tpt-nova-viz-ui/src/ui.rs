// SPDX-License-Identifier: MIT OR Apache-2.0
//! The egui layout: a controls panel on the left and the viewport filling the rest.
use crate::scene::{
    ViewMode, ViewerState, EXPORT_SCALE_MAX, LEVEL_RANGE, POINT_SIZE_RANGE, WINDOW_RANGE,
};
use egui::{
    CentralPanel, Image, Key, Panel, ScrollArea, Sense, Slider, TextureId, Ui, Vec2, Window,
};
use tpt_nova_viz_core::Color;
use tpt_nova_viz_volume::{Axis, Curve, TransferFunction};

/// Value a newly added control point or opacity point starts at, over normalised `0..=1`.
const NEW_POINT_VALUE: f32 = 0.5;

/// Keyboard shortcuts, shown in the overlay. Keep this list in step with [`handle_shortcuts`].
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("V", "Show the volume"),
    ("P", "Show the points"),
    ("S", "Show a slice of the volume, and measure on it"),
    ("Ctrl+Z", "Undo the last measurement"),
    ("Ctrl+Y or Ctrl+Shift+Z", "Redo a measurement"),
    ("? or F1", "Show or hide this list"),
    ("Esc", "Close this list"),
];

/// Applies the keyboard shortcuts unless a text field has keyboard focus.
fn handle_shortcuts(ui: &Ui, state: &mut ViewerState) {
    if ui.ctx().egui_wants_keyboard_input() {
        return;
    }
    ui.input(|i| {
        if i.key_pressed(Key::V) {
            state.mode = ViewMode::Volume;
        }
        if i.key_pressed(Key::P) {
            state.mode = ViewMode::Points;
        }
        if i.key_pressed(Key::S) {
            state.mode = ViewMode::Slice;
        }
        if i.modifiers.command && i.key_pressed(Key::Z) && !i.modifiers.shift {
            state.undo_requested = true;
        }
        if i.modifiers.command
            && (i.key_pressed(Key::Y) || (i.modifiers.shift && i.key_pressed(Key::Z)))
        {
            state.redo_requested = true;
        }
        // `?` arrives as text, since it is a shifted key on most layouts.
        let question = i
            .events
            .iter()
            .any(|e| matches!(e, egui::Event::Text(t) if t == "?"));
        if i.key_pressed(Key::F1) || question {
            state.show_shortcuts = !state.show_shortcuts;
        }
        if i.key_pressed(Key::Escape) {
            state.show_shortcuts = false;
        }
    });
}

/// The shortcut overlay, drawn as a floating window while it is open.
fn shortcut_overlay(ui: &Ui, state: &mut ViewerState) {
    if !state.show_shortcuts {
        return;
    }
    let mut open = state.show_shortcuts;
    Window::new("Keyboard shortcuts")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ui.ctx(), |ui| {
            egui::Grid::new("shortcuts").striped(true).show(ui, |ui| {
                for (keys, action) in SHORTCUTS {
                    ui.monospace(*keys);
                    ui.label(*action);
                    ui.end_row();
                }
            });
        });
    state.show_shortcuts = open;
}

/// The status line under the viewport. It shows what is on screen and the numbers behind it.
fn status_bar(ui: &mut Ui, state: &ViewerState) {
    ui.horizontal(|ui| {
        match state.mode {
            ViewMode::Volume => {
                ui.label("Volume");
                match (state.volume_dims, state.volume_spacing_m) {
                    (Some([x, y, z]), Some([sx, sy, sz])) => ui.label(format!(
                        "| {x} x {y} x {z} voxels | spacing {:.3} x {:.3} x {:.3} mm",
                        sx * 1000.0,
                        sy * 1000.0,
                        sz * 1000.0
                    )),
                    _ => ui.label("| no volume"),
                };
            }
            ViewMode::Slice => {
                let axis = match state.slice_axis {
                    Axis::Axial => "axial",
                    Axis::Coronal => "coronal",
                    Axis::Sagittal => "sagittal",
                };
                ui.label(format!(
                    "Slice {axis} {} of {} | measurements {} | points placed {}/2",
                    state.slice_index.min(state.slice_count.saturating_sub(1)) + 1,
                    state.slice_count,
                    state.measure_lines.len(),
                    state.pending_points
                ));
            }
            ViewMode::Points => {
                match state.cloud_stats {
                    Some(stats) => ui.label(format!(
                        "Points | {} of {} points drawn | {} LOD nodes",
                        stats.drawn, stats.total, stats.nodes
                    )),
                    None => ui.label("Points | demo grid | LOD: load a point cloud to see it"),
                };
            }
        };
        if !state.status.is_empty() {
            ui.separator();
            ui.label(state.status.as_str());
        }
    });
}

/// Lays out the controls and the viewport in `ui`. The viewport is shown from `texture` when
/// one is given, or from `slice` in the slice view. Returns the size of the viewport area in
/// points, so the caller can size the render target to match.
pub fn viewer_ui(
    ui: &mut Ui,
    state: &mut ViewerState,
    texture: Option<TextureId>,
    slice: Option<TextureId>,
) -> Vec2 {
    handle_shortcuts(ui, state);
    shortcut_overlay(ui, state);
    Panel::bottom("status").show(ui, |ui| status_bar(ui, state));
    Panel::left("controls")
        .resizable(false)
        .default_size(220.0)
        .show(ui, |ui| {
            // The controls are taller than a small window.
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.heading("Viewer");
                    ui.separator();
                    ui.label("Show");
                    ui.radio_value(&mut state.mode, ViewMode::Volume, "Volume");
                    ui.radio_value(&mut state.mode, ViewMode::Points, "Points");
                    ui.radio_value(&mut state.mode, ViewMode::Slice, "Slice");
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
                            ui.horizontal(|ui| {
                                if ui.button("Browse...").clicked() {
                                    state.browse_requested = true;
                                }
                                if ui.button("Load").clicked() {
                                    state.load_requested = true;
                                }
                            });
                            ui.label(state.status.as_str());
                            ui.separator();
                            transfer_editor(ui, &mut state.transfer);
                        }
                        ViewMode::Points => {
                            ui.label("Point size");
                            ui.add(
                                Slider::new(&mut state.point_size, POINT_SIZE_RANGE).suffix(" px"),
                            );
                            ui.separator();
                            ui.label("Point cloud file (LAS, LAZ, PTS, XYZ, E57)");
                            ui.text_edit_singleline(&mut state.cloud_path);
                            ui.horizontal(|ui| {
                                if ui.button("Browse...").clicked() {
                                    state.cloud_browse_requested = true;
                                }
                                if ui.button("Load").clicked() {
                                    state.cloud_requested = true;
                                }
                            });
                        }
                        ViewMode::Slice => {
                            ui.label("Axis");
                            ui.horizontal(|ui| {
                                ui.radio_value(&mut state.slice_axis, Axis::Axial, "Axial");
                                ui.radio_value(&mut state.slice_axis, Axis::Coronal, "Coronal");
                                ui.radio_value(&mut state.slice_axis, Axis::Sagittal, "Sagittal");
                            });
                            let last = state.slice_count.saturating_sub(1);
                            ui.label("Slice");
                            ui.add(Slider::new(&mut state.slice_index, 0..=last));
                            ui.label("Window");
                            ui.add(Slider::new(&mut state.window, WINDOW_RANGE));
                            ui.label("Level");
                            ui.add(Slider::new(&mut state.level, LEVEL_RANGE));
                            ui.separator();
                            ui.label("Measure: click two points on the slice. Right-click drops the first.");
                            ui.label(format!("Points placed: {}/2", state.pending_points));
                            for line in &state.measure_lines {
                                ui.label(line.as_str());
                            }
                            ui.horizontal(|ui| {
                                if ui.button("Undo").clicked() {
                                    state.undo_requested = true;
                                }
                                if ui.button("Redo").clicked() {
                                    state.redo_requested = true;
                                }
                            });
                            ui.label("Report file (.pdf)");
                            ui.text_edit_singleline(&mut state.report_path);
                            if ui.button("Save report (PDF)").clicked() {
                                state.report_requested = true;
                            }
                        }
                    }
                    ui.separator();
                    if ui.button("Keyboard shortcuts (?)").clicked() {
                        state.show_shortcuts = true;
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
        if state.mode == ViewMode::Slice {
            match (slice, state.slice_px) {
                (Some(id), Some([w, h])) => {
                    let avail = ui.available_size();
                    let scale = (avail.x / w.max(1) as f32)
                        .min(avail.y / h.max(1) as f32)
                        .max(0.0);
                    let size = Vec2::new(w as f32 * scale, h as f32 * scale);
                    let response = ui.add(
                        Image::new(egui::load::SizedTexture::new(id, size)).sense(Sense::click()),
                    );
                    if response.clicked() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let r = response.rect;
                            state.slice_click = Some([
                                ((pos.x - r.min.x) / r.width().max(1.0)).clamp(0.0, 1.0),
                                ((pos.y - r.min.y) / r.height().max(1.0)).clamp(0.0, 1.0),
                            ]);
                        }
                    }
                    if response.secondary_clicked() {
                        state.measure_cancel = true;
                    }
                }
                _ => {
                    ui.label("No slice yet");
                }
            }
            return;
        }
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
            viewport = viewer_ui(ui, &mut state, None, None);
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
            viewer_ui(ui, &mut state, None, None);
        });
        output.textures_delta.clear();
        assert_eq!(state.mode, ViewMode::Volume);
        assert!(!state.transfer.control_points.is_empty());
    }
}
