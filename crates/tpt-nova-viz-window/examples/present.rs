// SPDX-License-Identifier: MIT OR Apache-2.0
//! Opens a tpt-window window and presents an animated CPU frame for 300 frames, then exits.
//! Run with `cargo run -p tpt-nova-viz-window --example present` (Windows).
#![cfg(windows)]

use std::time::Duration;
use tpt_nova_viz_core::RgbaImage;
use tpt_nova_viz_window::present;
use tpt_window::prelude::*;

const W: u32 = 640;
const H: u32 = 360;
const FRAMES: u32 = 300;

fn gradient(t: u32) -> RgbaImage {
    let mut img = RgbaImage::new(W, H);
    for y in 0..H {
        for x in 0..W {
            let r = (x * 255 / (W - 1)) as u8;
            let g = (y * 255 / (H - 1)) as u8;
            let b = ((t * 2) % 256) as u8;
            img.set(x, y, [r, g, b, 255]);
        }
    }
    img
}

fn main() {
    let mut event_loop = new_event_loop().expect("event loop");
    let window = WindowBuilder::new()
        .with_title("tpt-nova-viz CPU present")
        .with_inner_size(LogicalSize::new(W as f64, H as f64))
        .build(&event_loop)
        .expect("window");
    let mut queue = EventQueue::with_capacity(DEFAULT_CAPACITY);
    'main: for frame in 0..FRAMES {
        let status = event_loop.poll_events(&mut EventSink::new(&mut queue));
        for ev in queue.drain() {
            if ev.event == WindowEvent::CloseRequested {
                break 'main;
            }
        }
        if status == PollStatus::Exit {
            break;
        }
        present(&window, &gradient(frame)).expect("present");
        std::thread::sleep(Duration::from_millis(16));
    }
}
