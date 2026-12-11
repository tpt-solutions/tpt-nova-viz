// SPDX-License-Identifier: MIT OR Apache-2.0
//! The CAD view: an orbit around the model, driven by the pointer, and the background read that
//! loads the model. The read runs on a worker thread so the frame loop does not wait for it.
use crate::ui::{fill_rect, CANVAS_BG};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use tpt_nova_viz_cad::{load_cad, render_model, CadModel};
use tpt_nova_viz_camera::framed_view;
use tpt_nova_viz_core::{DVec3, RgbaImage, VizResult};

/// Light direction for the CAD view, in world space.
const LIGHT: [f64; 3] = [0.3, 0.5, 1.0];

/// Draws `model` from the orbit camera at `width` by `height` pixels, over the viewer's canvas
/// colour. With no model it is the canvas alone. The viewport and the export both use this, so
/// they match.
pub fn render_cad_image(
    model: Option<&CadModel>,
    orbit: Orbit,
    width: u32,
    height: u32,
) -> VizResult<RgbaImage> {
    let mut base = RgbaImage::new(width, height);
    fill_rect(&mut base, 0, 0, width, height, CANVAS_BG);
    let Some(model) = model else {
        return Ok(base);
    };
    let view = framed_view(
        &model.bounds,
        orbit.yaw,
        orbit.pitch,
        orbit.zoom,
        width,
        height,
    );
    let light = DVec3::from_array(LIGHT);
    let drawn = render_model(model, &view, width, height, light, "phong")?;
    // The pan is a fraction of the viewport, so the offset is in pixels here.
    let dx = (orbit.pan[0] * f64::from(width)).round() as i64;
    let dy = (orbit.pan[1] * f64::from(height)).round() as i64;
    over_background(&mut base, &drawn, dx, dy);
    Ok(base)
}

/// Draws a straight-alpha image over the opaque `base`, moved by `(dx, dy)` pixels. Pixels that
/// land outside `base` are dropped.
fn over_background(base: &mut RgbaImage, src: &RgbaImage, dx: i64, dy: i64) {
    for y in 0..src.height {
        for x in 0..src.width {
            let (tx, ty) = (i64::from(x) + dx, i64::from(y) + dy);
            if tx < 0 || ty < 0 || tx >= i64::from(base.width) || ty >= i64::from(base.height) {
                continue;
            }
            let s = src.get(x, y);
            let a = f32::from(s[3]) / 255.0;
            if a <= 0.0 {
                continue;
            }
            let (tx, ty) = (tx as u32, ty as u32);
            let d = base.get(tx, ty);
            let mix = |i: usize| {
                (f32::from(s[i]) * a + f32::from(d[i]) * (1.0 - a))
                    .round()
                    .clamp(0.0, 255.0) as u8
            };
            base.set(tx, ty, [mix(0), mix(1), mix(2), 255]);
        }
    }
}

/// Radians of orbit per pixel dragged.
const ORBIT_RATE: f64 = 0.01;
/// Pitch stays inside this, so the view never flips over the pole.
const PITCH_LIMIT: f64 = 1.5;
/// Zoom factor per wheel step, and the range the zoom may take.
const ZOOM_STEP: f64 = 1.1;
pub const ZOOM_RANGE: (f64, f64) = (0.05, 20.0);
/// The pan may move the model by up to one viewport from the centre.
pub const PAN_LIMIT: f64 = 1.0;

/// The orbit camera: yaw and pitch in radians, a zoom on the framing distance, and a pan as a
/// fraction of the viewport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Orbit {
    pub yaw: f64,
    pub pitch: f64,
    pub zoom: f64,
    pub pan: [f64; 2],
}

impl Default for Orbit {
    fn default() -> Self {
        Self {
            yaw: std::f64::consts::FRAC_PI_4,
            pitch: 0.5,
            zoom: 1.0,
            pan: [0.0, 0.0],
        }
    }
}

impl Orbit {
    /// Turns the view by a pointer drag of `dx` and `dy` pixels.
    pub fn drag(&mut self, dx: f32, dy: f32) {
        self.yaw -= f64::from(dx) * ORBIT_RATE;
        self.pitch = (self.pitch + f64::from(dy) * ORBIT_RATE).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }

    /// Moves the model by a pointer drag of `dx` and `dy` pixels in a `vw` by `vh` viewport.
    pub fn pan_by(&mut self, dx: f32, dy: f32, vw: u32, vh: u32) {
        if vw == 0 || vh == 0 {
            return;
        }
        self.pan[0] = (self.pan[0] + f64::from(dx) / f64::from(vw)).clamp(-PAN_LIMIT, PAN_LIMIT);
        self.pan[1] = (self.pan[1] + f64::from(dy) / f64::from(vh)).clamp(-PAN_LIMIT, PAN_LIMIT);
    }

    /// Zooms by `steps` wheel steps: positive zooms in, negative zooms out.
    pub fn zoom_by(&mut self, steps: f32) {
        let factor = ZOOM_STEP.powf(-f64::from(steps));
        self.zoom = (self.zoom * factor).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
    }
}

/// A CAD model being read in the background. Its result arrives once; poll for it each frame.
pub struct PendingCad {
    rx: Receiver<Result<CadModel, String>>,
}

impl PendingCad {
    /// Starts reading the model at `path` on a new thread.
    pub fn spawn(path: &str) -> Self {
        let path = path.trim().to_owned();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = load_cad(Path::new(&path)).map_err(|e| e.to_string());
            // The viewer may have closed by now; a failed send is ignored.
            let _ = tx.send(result);
        });
        Self { rx }
    }

    /// `None` while the read is still running.
    pub fn poll(&self) -> Option<Result<CadModel, String>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the loader thread stopped".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_pan_is_a_fraction_of_the_viewport_and_stays_in_range() {
        let mut o = Orbit::default();
        o.pan_by(50.0, -20.0, 100, 200);
        assert_eq!(o.pan, [0.5, -0.1]);
        o.pan_by(1000.0, 0.0, 100, 200);
        assert_eq!(o.pan[0], PAN_LIMIT);
        o.pan_by(5.0, 5.0, 0, 200);
        assert_eq!(o.pan[0], PAN_LIMIT, "a zero-size viewport changes nothing");
    }

    #[test]
    fn a_shifted_image_lands_at_its_offset_and_drops_what_leaves() {
        let mut base = RgbaImage::new(4, 4);
        fill_rect(&mut base, 0, 0, 4, 4, [0, 0, 0, 255]);
        let mut src = RgbaImage::new(2, 2);
        fill_rect(&mut src, 0, 0, 2, 2, [255, 255, 255, 255]);
        super::over_background(&mut base, &src, 1, 1);
        assert_eq!(base.get(1, 1), [255, 255, 255, 255]);
        assert_eq!(base.get(2, 2), [255, 255, 255, 255]);
        assert_eq!(base.get(0, 0), [0, 0, 0, 255]);
        assert_eq!(base.get(3, 3), [0, 0, 0, 255]);
        super::over_background(&mut base, &src, 3, 3);
        assert_eq!(
            base.get(3, 3),
            [255, 255, 255, 255],
            "only the corner lands inside"
        );
    }

    use super::*;

    #[test]
    fn drag_turns_the_view_and_the_pitch_stops_at_the_limit() {
        let mut o = Orbit::default();
        o.drag(100.0, 0.0);
        assert!((o.yaw - (std::f64::consts::FRAC_PI_4 - 1.0)).abs() < 1e-12);
        o.drag(0.0, 100_000.0);
        assert_eq!(o.pitch, PITCH_LIMIT);
        o.drag(0.0, -1_000_000.0);
        assert_eq!(o.pitch, -PITCH_LIMIT);
    }

    #[test]
    fn wheel_zooms_in_and_out_within_the_range() {
        let mut o = Orbit::default();
        o.zoom_by(1.0);
        assert!(o.zoom < 1.0);
        o.zoom_by(-2.0);
        assert!(o.zoom > 1.0);
        for _ in 0..500 {
            o.zoom_by(1.0);
        }
        assert_eq!(o.zoom, ZOOM_RANGE.0);
    }
}
