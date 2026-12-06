// SPDX-License-Identifier: MIT OR Apache-2.0
//! Opens the tpt-nova-viz viewer window.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let frames = std::env::var("TPT_VIEWER_FRAMES")
        .ok()
        .and_then(|v| v.parse::<u32>().ok());
    tpt_nova_viz_ui::run(frames)
}
