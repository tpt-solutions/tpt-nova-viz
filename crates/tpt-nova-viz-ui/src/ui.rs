// SPDX-License-Identifier: MIT OR Apache-2.0
//! The viewer's layout, drawn with the immediate-mode widgets of `tpt-nova-viz-gui`: a controls
//! sidebar on the left, a status line under the viewport, and the keyboard shortcut list.
use crate::scene::{
    ViewMode, ViewerState, EXPORT_SCALE_MAX, LEVEL_RANGE, POINT_SIZE_RANGE, WINDOW_RANGE,
};
use tpt_nova_viz_core::{Color, RgbaImage};
use tpt_nova_viz_gui::{Ui, GAP, ROW};
use tpt_nova_viz_volume::{Axis, Curve, TransferFunction};

/// Width of the controls sidebar, in pixels.
pub const SIDEBAR_W: u32 = 220;
/// Height of the status line under the viewport, in pixels.
pub const STATUS_H: u32 = ROW + 2 * GAP;
/// Height of the menu bar across the top of the window.
pub const MENU_H: u32 = ROW + 2 * GAP;
/// The viewer modes the menu bar offers, in order.
pub const MENU_MODES: [(&str, ViewMode); 4] = [
    ("Volume", ViewMode::Volume),
    ("Points", ViewMode::Points),
    ("Slice", ViewMode::Slice),
    ("CAD model", ViewMode::Cad),
];
/// Background of the whole window behind the viewport.
pub const CANVAS_BG: [u8; 4] = [24, 24, 30, 255];
/// Background of the sidebar and the status line.
pub const PANEL_BG: [u8; 4] = [30, 30, 38, 255];

/// Value a newly added control point or opacity point starts at, over normalised `0..=1`.
const NEW_POINT_VALUE: f32 = 0.5;

/// Keyboard shortcuts, shown in the overlay. Keep this list in step with the key handling in
/// `app.rs`.
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("V", "Show the volume"),
    ("P", "Show the points"),
    ("S", "Show a slice of the volume, and measure on it"),
    ("C", "Show the CAD model; drag to orbit, wheel to zoom"),
    ("R", "Reset the CAD view"),
    ("Ctrl+S", "Save a session file beside the source"),
    (
        "Drop a file",
        "Open a volume, point cloud, CAD model or session",
    ),
    ("F12", "Save the window as a PNG beside the source"),
    ("Ctrl+Z", "Undo the last measurement"),
    ("Ctrl+Y or Ctrl+Shift+Z", "Redo a measurement"),
    ("? or F1", "Show or hide this list"),
    ("Esc", "Close this list"),
];

/// Fills a rectangle of `img` with `c`, clipped to the image.
pub fn fill_rect(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, c: [u8; 4]) {
    for py in y..(y + h).min(img.height) {
        for px in x..(x + w).min(img.width) {
            img.set(px, py, c);
        }
    }
}

/// The controls: what is shown, the settings for it, and the buttons that set the frame's
/// requests. Returns nothing; the viewer reads the flags on the next frame.
pub fn sidebar(ui: &mut Ui, state: &mut ViewerState) {
    // The modes are on the menu bar; the sidebar holds the controls of the mode shown.
    ui.label("");
    match state.mode {
        ViewMode::Volume => {
            if state.gpu_available {
                let label = if state.use_gpu {
                    "Renderer: GPU"
                } else {
                    "Renderer: CPU"
                };
                if ui.button(label) {
                    state.use_gpu = !state.use_gpu;
                }
            }
            window_and_level(ui, state);
            ui.label("DICOM folder");
            ui.text_field("dicom path", &mut state.dicom_path);
            if ui.button("Browse...") {
                state.browse_requested = true;
            }
            if ui.button("Load") {
                state.load_requested = true;
            }
            ui.label(state.status.as_str());
            ui.label("");
            ui.label("Transfer function preset");
            for name in ["grey", "bone", "heat"] {
                if ui.button(name) {
                    if let Some(tf) = TransferFunction::preset(name) {
                        state.transfer = tf;
                    }
                }
            }
            transfer_editor(ui, &mut state.transfer);
            note_controls(
                ui,
                &mut state.placing_note,
                &mut state.note_text,
                &mut state.volume_notes,
                "volume",
            );
        }
        ViewMode::Points => {
            ui.slider(
                "Size",
                &mut state.point_size,
                *POINT_SIZE_RANGE.start(),
                *POINT_SIZE_RANGE.end(),
            );
            ui.label("Point cloud file");
            ui.label("LAS, PTS, XYZ, E57");
            ui.text_field("cloud path", &mut state.cloud_path);
            if ui.button("Browse...") {
                state.cloud_browse_requested = true;
            }
            if ui.button("Load point cloud") {
                state.cloud_requested = true;
            }
            note_controls(
                ui,
                &mut state.placing_note,
                &mut state.note_text,
                &mut state.cloud_notes,
                "point cloud",
            );
        }
        ViewMode::Cad => {
            ui.label("Drag to orbit, wheel to zoom, R resets");
            ui.label("Click a part to name it");
            ui.label("Shift-click adds a part");
            ui.slider("Explode", &mut state.explode, 0.0, 1.0);
            let picked = match (&state.picked, state.picked_nodes.len()) {
                (_, n) if n > 1 => format!("{n} parts picked"),
                (Some(name), _) => format!("Part: {name}"),
                (None, _) => "No part picked".to_owned(),
            };
            ui.label(&picked);
            ui.label("Section");
            if ui.choice("Section off", !state.section_on) {
                state.section_on = false;
            }
            if ui.choice("Section on", state.section_on) {
                state.section_on = true;
            }
            if ui.choice("Cut across X", state.section_axis == 0) {
                state.section_axis = 0;
            }
            if ui.choice("Cut across Y", state.section_axis == 1) {
                state.section_axis = 1;
            }
            if ui.choice("Cut across Z", state.section_axis == 2) {
                state.section_axis = 2;
            }
            ui.slider("Position", &mut state.section_pos, 0.0, 1.0);
            if ui.button("Flip side") {
                state.section_flip = !state.section_flip;
            }
            // Isolating with no part picked shows every part, so the button has no effect then.
            let isolate_label = if state.isolate {
                "Show all parts"
            } else {
                "Isolate picked part"
            };
            if ui.button(isolate_label) {
                state.isolate = !state.isolate;
            }
            note_controls(
                ui,
                &mut state.placing_note,
                &mut state.note_text,
                &mut state.notes,
                "model",
            );
            ui.label("Report file (.pdf)");
            ui.text_field("report path", &mut state.report_path);
            if ui.button("Save report (PDF)") {
                state.report_requested = true;
            }
            ui.label("Open a CAD file or drop one on the window");
        }
        ViewMode::Slice => {
            ui.label("Axis");
            if ui.choice("Axial", state.slice_axis == Axis::Axial) {
                state.slice_axis = Axis::Axial;
            }
            if ui.choice("Coronal", state.slice_axis == Axis::Coronal) {
                state.slice_axis = Axis::Coronal;
            }
            if ui.choice("Sagittal", state.slice_axis == Axis::Sagittal) {
                state.slice_axis = Axis::Sagittal;
            }
            let last = state.slice_count.saturating_sub(1) as f32;
            let mut index = state.slice_index as f32;
            if ui.slider("Slice", &mut index, 0.0, last) {
                state.slice_index = index.round().clamp(0.0, last) as usize;
            }
            window_and_level(ui, state);
            ui.label("Click two points. Right-click drops the first.");
            ui.label(&format!("Points placed: {}/2", state.pending_points));
            for line in &state.measure_lines {
                ui.label(line);
            }
            if ui.button("Undo") {
                state.undo_requested = true;
            }
            if ui.button("Redo") {
                state.redo_requested = true;
            }
            ui.label("Report file (.pdf)");
            ui.text_field("report path", &mut state.report_path);
            if ui.button("Save report (PDF)") {
                state.report_requested = true;
            }
        }
    }
    ui.label("");
    if ui.button("Keyboard shortcuts (?)") {
        state.show_shortcuts = !state.show_shortcuts;
    }
    if !state.recent.is_empty() {
        ui.label("Recent");
        for path in state.recent.clone() {
            let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned();
            if ui.button(&name) {
                state.open_recent = Some(path);
            }
        }
        ui.label("");
    }
    ui.label("");
    ui.label("Save image as");
    ui.text_field("export path", &mut state.export_path);
    let mut scale = state.export_scale as f32;
    if ui.slider("Scale", &mut scale, 1.0, EXPORT_SCALE_MAX as f32) {
        state.export_scale = scale.round().clamp(1.0, EXPORT_SCALE_MAX as f32) as u32;
    }
    if ui.button("Export image") {
        state.export_requested = true;
    }
}

/// The window and level sliders, shared by the volume and slice views.
fn window_and_level(ui: &mut Ui, state: &mut ViewerState) {
    ui.slider(
        "Window",
        &mut state.window,
        *WINDOW_RANGE.start(),
        *WINDOW_RANGE.end(),
    );
    ui.slider(
        "Level",
        &mut state.level,
        *LEVEL_RANGE.start(),
        *LEVEL_RANGE.end(),
    );
}

/// The status line under the viewport. It shows what is on screen and the numbers behind it.
pub fn status_bar(ui: &mut Ui, state: &ViewerState) {
    let what = match state.mode {
        ViewMode::Volume => match (state.volume_dims, state.volume_spacing_m) {
            (Some([x, y, z]), Some([sx, sy, sz])) => format!(
                "Volume | {x} x {y} x {z} voxels | spacing {:.3} x {:.3} x {:.3} mm",
                sx * 1000.0,
                sy * 1000.0,
                sz * 1000.0
            ),
            _ => "Volume | no volume".to_owned(),
        },
        ViewMode::Slice => {
            let axis = match state.slice_axis {
                Axis::Axial => "axial",
                Axis::Coronal => "coronal",
                Axis::Sagittal => "sagittal",
            };
            format!(
                "Slice {axis} {} of {} | measurements {} | points placed {}/2",
                state.slice_index.min(state.slice_count.saturating_sub(1)) + 1,
                state.slice_count,
                state.measure_lines.len(),
                state.pending_points
            )
        }
        ViewMode::Cad => "CAD model | drag to orbit, wheel to zoom, R resets".to_owned(),
        ViewMode::Points => match state.cloud_stats {
            Some(stats) => format!(
                "Points | {} of {} points drawn | {} LOD nodes",
                stats.drawn, stats.total, stats.nodes
            ),
            None => "Points | demo grid | LOD: load a point cloud to see it".to_owned(),
        },
    };
    let line = if state.status.is_empty() {
        what
    } else {
        format!("{what} | {}", state.status)
    };
    ui.label(&line);
}

/// The shortcut list, one line per shortcut.
pub fn shortcut_overlay(ui: &mut Ui) {
    for (keys, action) in SHORTCUTS {
        ui.label(&format!("{keys:<24} {action}"));
    }
}

/// Edits the colour control points and the opacity curve of `tf`, over normalised values.
/// The note controls for one source: the count, placing mode, the text for the next note, and
/// renaming or removing the newest note. `what` names the thing a note is placed on.
pub fn note_controls(
    ui: &mut Ui,
    placing: &mut bool,
    text: &mut String,
    notes: &mut Vec<crate::scene::Note>,
    what: &str,
) {
    ui.label(&format!("Notes: {}", notes.len()));
    let place_label = if *placing {
        format!("Placing: click the {what}")
    } else {
        "Place a note".to_owned()
    };
    if ui.button(&place_label) {
        *placing = !*placing;
    }
    ui.text_field("Note text", text);
    if ui.button("Rename last note") {
        crate::scene::rename_last(notes, text);
    }
    if ui.button("Remove last note") {
        notes.pop();
    }
}

pub fn transfer_editor(ui: &mut Ui, tf: &mut TransferFunction) {
    ui.label("Colour points: position, then R G B");
    let mut changed = false;
    for (i, point) in tf.control_points.iter_mut().enumerate() {
        changed |= ui.slider(&format!("P{}", i + 1), &mut point.value, 0.0, 1.0);
        let mut rgb = [point.color.r, point.color.g, point.color.b];
        if ui.colour(&format!("C{}", i + 1), &mut rgb) {
            point.color = Color {
                r: rgb[0],
                g: rgb[1],
                b: rgb[2],
                a: point.color.a,
            };
            changed = true;
        }
    }
    if ui.button("Add colour point") {
        tf.add_control_point(NEW_POINT_VALUE, Color::WHITE);
        changed = true;
    }
    if ui.button("Remove last colour point") {
        let last = tf.control_points.len().checked_sub(1);
        if let Some(i) = last {
            tf.remove_control_point(i);
            changed = true;
        }
    }
    if changed {
        sort_control_points(tf);
    }

    let mut opacity: Vec<[f32; 2]> = tf
        .opacity_curve
        .points()
        .iter()
        .map(|&(x, y)| [x, y])
        .collect();
    // The curve draws its own label, and sorts its points when a drag ends.
    if ui.curve("Opacity", &mut opacity) {
        tf.opacity_curve = Curve::new(opacity.iter().map(|p| (p[0], p[1])).collect());
    }
    let mut opacity_changed = false;
    if ui.button("Add opacity point") {
        opacity.push([NEW_POINT_VALUE, 1.0]);
        opacity_changed = true;
    }
    if ui.button("Remove last opacity point") {
        opacity_changed |= opacity.pop().is_some();
    }
    if opacity_changed {
        // `Curve::new` sorts by position, so a dragged point may swap places with its neighbour.
        tf.opacity_curve = Curve::new(opacity.iter().map(|p| (p[0], p[1])).collect());
    }

    if ui.button("Reset transfer") {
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
    use tpt_nova_viz_gui::UiState;
    use tpt_nova_viz_volume::TransferControlPoint;

    #[test]
    fn sidebar_fits_its_width_without_panicking() {
        let mut img = RgbaImage::new(SIDEBAR_W, 600);
        let mut ui_state = UiState::default();
        let mut state = ViewerState::default();
        let mut ui = Ui::new(
            &mut img,
            Default::default(),
            &mut ui_state,
            [4, 4],
            SIDEBAR_W - 8,
        );
        sidebar(&mut ui, &mut state);
        assert!(ui.bottom() > 0);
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
    fn viewer_opens_on_the_volume_controls() {
        let mut img = RgbaImage::new(SIDEBAR_W, 600);
        let mut ui_state = UiState::default();
        let mut state = ViewerState::default();
        let mut ui = Ui::new(&mut img, Default::default(), &mut ui_state, [4, 4], 200);
        sidebar(&mut ui, &mut state);
        assert_eq!(state.mode, ViewMode::Volume);
        assert!(!state.transfer.control_points.is_empty());
    }

    #[test]
    fn status_line_names_the_view() {
        let mut img = RgbaImage::new(600, STATUS_H);
        let mut ui_state = UiState::default();
        let state = ViewerState {
            mode: ViewMode::Points,
            ..Default::default()
        };
        let mut ui = Ui::new(&mut img, Default::default(), &mut ui_state, [0, 0], 600);
        status_bar(&mut ui, &state);
        assert!(img.pixels.iter().any(|&b| b != 0));
    }
}
