// SPDX-License-Identifier: MIT OR Apache-2.0
//! The egui layout: a controls panel on the left and the viewport filling the rest.
use crate::scene::{ViewMode, ViewerState, LEVEL_RANGE, POINT_SIZE_RANGE, WINDOW_RANGE};
use egui::{CentralPanel, Image, Panel, Slider, TextureId, Ui, Vec2};

/// Lays out the controls and the viewport in `ui`. The viewport is shown from `texture` when
/// one is given. Returns the size of the viewport area in points, so the caller can size the
/// render target to match.
pub fn viewer_ui(ui: &mut Ui, state: &mut ViewerState, texture: Option<TextureId>) -> Vec2 {
    Panel::left("controls")
        .resizable(false)
        .default_size(200.0)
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
                }
                ViewMode::Points => {
                    ui.label("Point size");
                    ui.add(Slider::new(&mut state.point_size, POINT_SIZE_RANGE).suffix(" px"));
                }
            }
            ui.separator();
            ui.label("Save viewport as");
            ui.text_edit_singleline(&mut state.export_path);
            if ui.button("Export image").clicked() {
                state.export_requested = true;
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, RawInput, Rect};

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
}
