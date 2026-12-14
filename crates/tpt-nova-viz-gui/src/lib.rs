// SPDX-License-Identifier: MIT OR Apache-2.0
//! Immediate-mode widgets drawn into a CPU frame (TODO M5.2).
//!
//! Each frame, build a [`Ui`] over the frame image with the current [`Input`] and a persistent
//! [`UiState`], then call the widgets in order. A widget returns `true` when it was clicked or its
//! value changed. The values belong to the caller, so the UI holds no copy of them.
//!
//! Text uses the 8 × 8 bitmap font from `tpt-nova-viz-soft`, so every glyph is 8 px wide.

mod dialog;

pub use dialog::{open_file, open_folder};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use tpt_nova_viz_core::RgbaImage;
use tpt_nova_viz_soft::bitmap;

/// Height of one widget row, in pixels.
pub const ROW: u32 = 16;
/// Gap between rows, in pixels.
pub const GAP: u32 = 4;
/// Glyph cell size, in pixels.
pub const GLYPH: u32 = 8;
const PAD: u32 = 4;
const TRACK_H: u32 = 6;
const CURVE_H: u32 = 96;
const POINT_HIT: f32 = 8.0;

const FG: [u8; 4] = [230, 230, 230, 255];
const BG: [u8; 4] = [40, 40, 48, 255];
const HOT: [u8; 4] = [70, 70, 90, 255];
const ACTIVE: [u8; 4] = [100, 100, 140, 255];
const TRACK: [u8; 4] = [20, 20, 26, 255];
const ACCENT: [u8; 4] = [90, 160, 230, 255];
const CURVE: [u8; 4] = [240, 200, 90, 255];

/// Pointer and text state for one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Input {
    /// Pointer position in frame pixels, y down.
    pub pos: [f32; 2],
    /// Primary button is held.
    pub down: bool,
    /// Primary button went down this frame.
    pub pressed: bool,
    /// Primary button went up this frame.
    pub released: bool,
    /// Wheel movement in lines this frame; positive scrolls up.
    pub scroll: f32,
    /// Characters typed this frame, in order.
    pub text: String,
    /// Backspace went down this frame.
    pub backspace: bool,
}

/// Interaction state kept between frames: which widget owns the pointer, which curve point, and
/// which text field has the keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiState {
    active: Option<u64>,
    point: Option<usize>,
    focus: Option<u64>,
}

impl UiState {
    /// `true` while a text field has keyboard focus, so keyboard shortcuts should not fire.
    pub fn editing(&self) -> bool {
        self.focus.is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

impl Rect {
    fn contains(self, p: [f32; 2]) -> bool {
        p[0] >= self.x as f32
            && p[0] < (self.x + self.w) as f32
            && p[1] >= self.y as f32
            && p[1] < (self.y + self.h) as f32
    }

    fn intersects(self, o: Rect) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }
}

fn id_of(label: &str) -> u64 {
    let mut h = DefaultHasher::new();
    label.hash(&mut h);
    h.finish()
}

/// Immediate-mode context for one frame. Widgets are stacked top to bottom from `origin`.
pub struct Ui<'a> {
    img: &'a mut RgbaImage,
    input: Input,
    state: &'a mut UiState,
    x: u32,
    y: u32,
    width: u32,
    clip: Rect,
}

impl<'a> Ui<'a> {
    /// Starts a frame at `origin` (top-left, in pixels), with widgets `width` pixels wide.
    pub fn new(
        img: &'a mut RgbaImage,
        input: Input,
        state: &'a mut UiState,
        origin: [u32; 2],
        width: u32,
    ) -> Self {
        let clip = Rect {
            x: 0,
            y: 0,
            w: img.width,
            h: img.height,
        };
        Self {
            img,
            input,
            state,
            x: origin[0],
            y: origin[1],
            width,
            clip,
        }
    }

    /// Limits drawing and pointer hits to the rectangle at `(x, y)` with size `w` by `h`. Widgets
    /// outside it are cut off and cannot be clicked.
    pub fn clip(&mut self, x: u32, y: u32, w: u32, h: u32) {
        self.clip = Rect { x, y, w, h };
    }

    /// The row position after the last widget, in pixels. A caller uses it to size a scroll area.
    pub fn bottom(&self) -> u32 {
        self.y
    }

    /// Writes `text` in the foreground colour at the next row.
    pub fn label(&mut self, text: &str) {
        let r = self.row();
        self.text(r.x + PAD, r.y + (ROW - GLYPH) / 2, text, FG);
        self.advance();
    }

    /// A push button. Returns `true` on the release that completes a click that began on it.
    pub fn button(&mut self, label: &str) -> bool {
        self.choice_row(label, false)
    }

    /// A button that shows whether it is `selected`, for picking one of several options. Returns
    /// `true` on a completed click, like [`Ui::button`].
    pub fn choice(&mut self, label: &str, selected: bool) -> bool {
        self.choice_row(label, selected)
    }

    fn choice_row(&mut self, label: &str, selected: bool) -> bool {
        let id = id_of(label);
        let r = self.row();
        let hot = self.hit(r);
        if hot && self.input.pressed {
            self.state.active = Some(id);
        }
        let mut clicked = false;
        if self.input.released && self.state.active == Some(id) {
            self.state.active = None;
            clicked = hot;
        }
        let pressed_here = self.state.active == Some(id) && self.input.down;
        let fill = if selected {
            ACCENT
        } else if pressed_here {
            ACTIVE
        } else if hot {
            HOT
        } else {
            BG
        };
        self.fill(r, fill);
        self.text(r.x + PAD, r.y + (ROW - GLYPH) / 2, label, FG);
        self.advance();
        clicked
    }

    /// A single-line text field. Click it to focus it; typed characters are appended and
    /// Backspace removes the last one. A click elsewhere removes the focus. Returns `true` when
    /// the text changed. Long text shows its end.
    pub fn text_field(&mut self, label: &str, text: &mut String) -> bool {
        let id = id_of(label);
        let r = self.row();
        if self.input.pressed {
            if self.hit(r) {
                self.state.focus = Some(id);
            } else if self.state.focus == Some(id) {
                self.state.focus = None;
            }
        }
        let focused = self.state.focus == Some(id);
        let mut changed = false;
        if focused {
            for c in self.input.text.chars().filter(|c| !c.is_control()) {
                text.push(c);
                changed = true;
            }
            if self.input.backspace && text.pop().is_some() {
                changed = true;
            }
        }
        self.fill(r, if focused { ACTIVE } else { TRACK });
        let fit = (self.width.saturating_sub(2 * PAD) / GLYPH).saturating_sub(1) as usize;
        let count = text.chars().count();
        let mut shown: String = text.chars().skip(count.saturating_sub(fit)).collect();
        if focused {
            shown.push('_');
        }
        self.text(r.x + PAD, r.y + (ROW - GLYPH) / 2, &shown, FG);
        self.advance();
        changed
    }

    /// A horizontal slider for `value` in `min..=max`. Returns `true` when the value changed.
    pub fn slider(&mut self, label: &str, value: &mut f32, min: f32, max: f32) -> bool {
        self.slider_with_id(label, label, value, min, max)
    }

    /// Three sliders for an RGB colour in `0..=1`. Returns `true` when any channel changed.
    pub fn colour(&mut self, label: &str, rgb: &mut [f32; 3]) -> bool {
        let mut changed = false;
        for (name, v) in ["R", "G", "B"].into_iter().zip(rgb.iter_mut()) {
            let id = format!("{label}/{name}");
            let mut value = *v;
            // The display name is the channel; the id keeps the colour's label, so the three
            // channels do not share state.
            changed |= self.slider_with_id(&id, name, &mut value, 0.0, 1.0);
            *v = value;
        }
        changed
    }

    /// A curve editor for points in the unit square. Drag a point near the pointer to move it.
    /// Points are sorted by x when the drag ends. Returns `true` when a point moved.
    pub fn curve(&mut self, label: &str, points: &mut [[f32; 2]]) -> bool {
        self.label(label);
        let id = id_of(label);
        let r = Rect {
            x: self.x,
            y: self.y,
            w: self.width,
            h: CURVE_H,
        };
        let to_px = |p: [f32; 2]| {
            [
                r.x as f32 + p[0].clamp(0.0, 1.0) * (r.w - 1) as f32,
                r.y as f32 + (1.0 - p[1].clamp(0.0, 1.0)) * (r.h - 1) as f32,
            ]
        };
        self.fill(r, TRACK);
        for pair in points.windows(2) {
            let (a, b) = (to_px(pair[0]), to_px(pair[1]));
            self.line(a, b, CURVE);
        }
        for p in points.iter() {
            let c = to_px(*p);
            self.fill(
                Rect {
                    x: (c[0] as u32).saturating_sub(2),
                    y: (c[1] as u32).saturating_sub(2),
                    w: 5,
                    h: 5,
                },
                CURVE,
            );
        }

        let mut changed = false;
        let pos = self.input.pos;
        if self.hit(r) && self.input.pressed {
            let nearest = points
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let c = to_px(*p);
                    (i, (c[0] - pos[0]).hypot(c[1] - pos[1]))
                })
                .filter(|&(_, d)| d <= POINT_HIT)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((i, _)) = nearest {
                self.state.active = Some(id);
                self.state.point = Some(i);
            }
        }
        if self.state.active == Some(id) && self.input.down {
            if let Some(i) = self.state.point.filter(|&i| i < points.len()) {
                let nx = ((pos[0] - r.x as f32) / (r.w - 1).max(1) as f32).clamp(0.0, 1.0);
                let ny = 1.0 - ((pos[1] - r.y as f32) / (r.h - 1).max(1) as f32).clamp(0.0, 1.0);
                if points[i] != [nx, ny] {
                    points[i] = [nx, ny];
                    changed = true;
                }
            }
        }
        if self.input.released && self.state.active == Some(id) {
            self.state.active = None;
            self.state.point = None;
            points.sort_by(|a, b| a[0].total_cmp(&b[0]));
        }
        self.y += CURVE_H + GAP;
        changed
    }

    fn slider_with_id(
        &mut self,
        id_label: &str,
        display: &str,
        value: &mut f32,
        min: f32,
        max: f32,
    ) -> bool {
        let id = id_of(id_label);
        let r = self.row();
        let label_w = self.width / 3;
        let track = Rect {
            x: r.x + label_w,
            y: r.y + (ROW - TRACK_H) / 2,
            w: self.width - label_w,
            h: TRACK_H,
        };
        let hit = Rect {
            x: track.x,
            y: r.y,
            w: track.w,
            h: ROW,
        };
        if self.hit(hit) && self.input.pressed {
            self.state.active = Some(id);
        }
        let mut changed = false;
        if self.state.active == Some(id) && self.input.down {
            let t = fraction(self.input.pos[0], track.x, track.w);
            let nv = min + t * (max - min);
            if nv != *value {
                *value = nv;
                changed = true;
            }
        }
        if self.input.released && self.state.active == Some(id) {
            self.state.active = None;
        }
        let t = ((*value - min) / (max - min).max(f32::EPSILON)).clamp(0.0, 1.0);
        self.text(r.x + PAD, r.y + (ROW - GLYPH) / 2, display, FG);
        self.fill(track, TRACK);
        self.fill(
            Rect {
                w: (t * track.w as f32).round() as u32,
                ..track
            },
            ACCENT,
        );
        self.advance();
        changed
    }

    /// `true` when the pointer is over `r` and inside the clip rectangle.
    fn hit(&self, r: Rect) -> bool {
        r.contains(self.input.pos) && self.clip.contains(self.input.pos) && self.clip.intersects(r)
    }

    fn row(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            w: self.width,
            h: ROW,
        }
    }

    fn advance(&mut self) {
        self.y += ROW + GAP;
    }

    fn put(&mut self, x: i64, y: i64, c: [u8; 4]) {
        if x < 0 || y < 0 {
            return;
        }
        let (x, y) = (x as u32, y as u32);
        if x < self.img.width && y < self.img.height && self.clip.contains([x as f32, y as f32]) {
            self.img.set(x, y, c);
        }
    }

    fn fill(&mut self, r: Rect, c: [u8; 4]) {
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                self.put(x as i64, y as i64, c);
            }
        }
    }

    fn text(&mut self, x: u32, y: u32, s: &str, c: [u8; 4]) {
        for (i, ch) in s.chars().enumerate() {
            let Some(rows) = bitmap(ch) else { continue };
            for (ry, bits) in rows.iter().enumerate() {
                for cx in 0..GLYPH {
                    if bits >> cx & 1 == 1 {
                        self.put(
                            (x + i as u32 * GLYPH + cx) as i64,
                            (y + ry as u32) as i64,
                            c,
                        );
                    }
                }
            }
        }
    }

    /// Bresenham line between two points, in pixels.
    fn line(&mut self, a: [f32; 2], b: [f32; 2], c: [u8; 4]) {
        let (mut x, mut y) = (a[0].round() as i64, a[1].round() as i64);
        let (x1, y1) = (b[0].round() as i64, b[1].round() as i64);
        let (dx, dy) = ((x1 - x).abs(), -(y1 - y).abs());
        let (sx, sy) = (if x < x1 { 1 } else { -1 }, if y < y1 { 1 } else { -1 });
        let mut err = dx + dy;
        loop {
            self.put(x, y, c);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }
}

fn fraction(pos: f32, start: u32, len: u32) -> f32 {
    if len == 0 {
        return 0.0;
    }
    ((pos - start as f32) / len as f32).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> RgbaImage {
        let mut img = RgbaImage::new(200, 200);
        for p in img.pixels.as_chunks_mut::<4>().0.iter_mut() {
            *p = [0, 0, 0, 255];
        }
        img
    }

    fn at(pos: [f32; 2], down: bool, pressed: bool, released: bool) -> Input {
        Input {
            pos,
            down,
            pressed,
            released,
            ..Default::default()
        }
    }

    #[test]
    fn label_draws_glyph_pixels_in_the_foreground_colour() {
        let mut img = frame();
        let mut st = UiState::default();
        let mut ui = Ui::new(&mut img, Input::default(), &mut st, [0, 0], 100);
        ui.label("A");
        // Row 0 of 'A' is 0x0C, so pixels 2 and 3 are set, at y = (ROW - GLYPH) / 2 + 0.
        let y = (ROW - GLYPH) / 2;
        assert_eq!(img.get(PAD + 2, y), FG);
        assert_eq!(img.get(PAD, y), [0, 0, 0, 255]);
    }

    #[test]
    fn button_clicks_on_release_inside_and_not_otherwise() {
        let mut img = frame();
        let mut st = UiState::default();
        let press = at([10.0, 8.0], true, true, false);
        let mut ui = Ui::new(&mut img, press.clone(), &mut st, [0, 0], 100);
        assert!(!ui.button("ok"));
        let up_outside = at([150.0, 150.0], false, false, true);
        let mut ui = Ui::new(&mut img, up_outside, &mut st, [0, 0], 100);
        assert!(
            !ui.button("ok"),
            "release away from the button is not a click"
        );

        let mut ui = Ui::new(&mut img, press.clone(), &mut st, [0, 0], 100);
        assert!(!ui.button("ok"));
        let up = at([10.0, 8.0], false, false, true);
        let mut ui = Ui::new(&mut img, up, &mut st, [0, 0], 100);
        assert!(ui.button("ok"));
    }

    #[test]
    fn clipped_widgets_are_not_clickable_outside_the_clip() {
        let mut img = frame();
        let mut st = UiState::default();
        let press = at([10.0, 8.0], true, true, false);
        let mut ui = Ui::new(&mut img, press.clone(), &mut st, [0, 0], 100);
        ui.clip(0, 40, 100, 100);
        assert!(!ui.button("ok"));
        assert_eq!(
            img.get(0, 0),
            [0, 0, 0, 255],
            "clipped pixels stay untouched"
        );
    }

    #[test]
    fn choice_shows_the_selected_option_in_the_accent_colour() {
        let mut img = frame();
        let mut st = UiState::default();
        let mut ui = Ui::new(&mut img, Input::default(), &mut st, [0, 0], 100);
        ui.choice("Axial", true);
        assert_eq!(img.get(99, 0), ACCENT);
    }

    #[test]
    fn text_field_takes_typed_characters_while_focused() {
        let mut img = frame();
        let mut st = UiState::default();
        let mut text = String::from("ab");
        let click = at([10.0, 8.0], true, true, false);
        let mut ui = Ui::new(&mut img, click, &mut st, [0, 0], 100);
        assert!(!ui.text_field("path", &mut text));
        assert!(st.editing());

        let typed = Input {
            text: "c".into(),
            ..Default::default()
        };
        let mut ui = Ui::new(&mut img, typed, &mut st, [0, 0], 100);
        assert!(ui.text_field("path", &mut text));
        assert_eq!(text, "abc");

        let back = Input {
            backspace: true,
            ..Default::default()
        };
        let mut ui = Ui::new(&mut img, back, &mut st, [0, 0], 100);
        assert!(ui.text_field("path", &mut text));
        assert_eq!(text, "ab");

        let away = at([150.0, 150.0], true, true, false);
        let mut ui = Ui::new(&mut img, away, &mut st, [0, 0], 100);
        ui.text_field("path", &mut text);
        assert!(!st.editing(), "a click elsewhere removes the focus");
    }

    #[test]
    fn slider_follows_the_pointer_and_reports_changes() {
        let mut img = frame();
        let mut st = UiState::default();
        let mut v = 0.5f32;
        let track_x = 100 / 3;
        let press = at([(track_x + 1) as f32, 8.0], true, true, false);
        let mut ui = Ui::new(&mut img, press.clone(), &mut st, [0, 0], 100);
        assert!(ui.slider("gain", &mut v, 0.0, 1.0));
        assert!(
            v < 0.05,
            "pressing at the left end sets the minimum, got {v}"
        );

        let drag = at([99.0, 8.0], true, false, false);
        let mut ui = Ui::new(&mut img, drag, &mut st, [0, 0], 100);
        assert!(ui.slider("gain", &mut v, 0.0, 1.0));
        assert!(
            v > 0.95,
            "dragging to the right end sets the maximum, got {v}"
        );

        let up = at([99.0, 8.0], false, false, true);
        let mut ui = Ui::new(&mut img, up, &mut st, [0, 0], 100);
        assert!(!ui.slider("gain", &mut v, 0.0, 1.0));
        assert_eq!(st.active, None);
    }

    #[test]
    fn colour_sliders_do_not_share_state() {
        let mut img = frame();
        let mut st = UiState::default();
        let mut rgb = [0.0f32, 0.5, 1.0];
        let press = at([99.0, 12.0], true, true, false);
        let mut ui = Ui::new(&mut img, press.clone(), &mut st, [0, 0], 100);
        assert!(ui.colour("tint", &mut rgb));
        assert!(rgb[0] > 0.95, "red follows the pointer on its row");
        assert_eq!(rgb[1], 0.5);
        assert_eq!(rgb[2], 1.0);
    }

    #[test]
    fn curve_point_drags_and_sorts_on_release() {
        let mut img = frame();
        let mut st = UiState::default();
        let mut pts = vec![[0.0, 0.0], [1.0, 1.0]];
        // Row for the label is 16 px, and the curve box starts after it.
        let box_y = ROW + GAP;
        let w = 100u32;
        // Point 0 sits at the bottom-left corner of the box.
        let grab = at([0.0, (box_y + CURVE_H - 1) as f32], true, true, false);
        let mut ui = Ui::new(&mut img, grab, &mut st, [0, 0], w);
        ui.curve("tf", &mut pts);
        assert_eq!(st.point, Some(0));
        // Drag point 0 to the right of point 1, then release: the list is sorted by x.
        let to = at([95.0, (box_y + CURVE_H / 2) as f32], true, false, false);
        let mut ui = Ui::new(&mut img, to, &mut st, [0, 0], w);
        assert!(ui.curve("tf", &mut pts));
        let end = at([95.0, (box_y + CURVE_H / 2) as f32], false, false, true);
        let mut ui = Ui::new(&mut img, end, &mut st, [0, 0], w);
        ui.curve("tf", &mut pts);
        assert_eq!(st.point, None);
        assert!(pts[0][0] <= pts[1][0], "sorted by x: {pts:?}");
    }

    #[test]
    fn widgets_outside_the_image_do_not_panic() {
        let mut img = RgbaImage::new(8, 8);
        let mut st = UiState::default();
        let mut v = 0.0f32;
        let mut rgb = [0.0f32; 3];
        let mut pts = vec![[0.0, 0.0], [1.0, 1.0]];
        let mut text = String::new();
        let mut ui = Ui::new(&mut img, Input::default(), &mut st, [100, 100], 64);
        ui.label("far away");
        ui.button("b");
        ui.slider("s", &mut v, 0.0, 1.0);
        ui.colour("c", &mut rgb);
        ui.curve("k", &mut pts);
        ui.text_field("t", &mut text);
    }
}

/// Draws `s` with the 8 by 8 font at `(x, y)`, one pixel per set bit, clipped to the image. Used
/// for labels drawn over a picture, such as notes on a model.
pub fn draw_text(img: &mut RgbaImage, x: u32, y: u32, s: &str, c: [u8; 4]) {
    for (i, ch) in s.chars().enumerate() {
        let Some(rows) = bitmap(ch) else { continue };
        for (ry, bits) in rows.iter().enumerate() {
            for cx in 0..GLYPH {
                let (px, py) = (x + i as u32 * GLYPH + cx, y + ry as u32);
                if bits >> cx & 1 == 1 && px < img.width && py < img.height {
                    img.set(px, py, c);
                }
            }
        }
    }
}

#[cfg(test)]
mod draw_text_tests {
    use super::*;

    #[test]
    fn text_is_drawn_inside_the_image_and_clipped_at_its_edge() {
        let mut img = RgbaImage::new(20, 10);
        draw_text(&mut img, 0, 0, "A", [255, 255, 255, 255]);
        let lit = (0..10)
            .flat_map(|y| (0..20).map(move |x| (x, y)))
            .filter(|&(x, y)| img.get(x, y)[3] == 255)
            .count();
        assert!(lit > 0, "the glyph draws some pixels");
        // Drawn off the edge, the text is clipped rather than panicking.
        draw_text(&mut img, 18, 8, "WWW", [1, 2, 3, 255]);
    }
}
