// SPDX-License-Identifier: MIT OR Apache-2.0
//! Native open-file dialog for the viewer (TODO M5.2). Uses `rfd`, which is MIT licensed.
//! On Linux `rfd` uses the desktop portal, so the dialog needs a desktop session.
use std::path::PathBuf;

/// Shows an open-file dialog titled `title`, offering `extensions` (without dots) as a filter.
/// Returns the chosen path, or `None` when the user cancels.
pub fn open_file(title: &str, extensions: &[&str]) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if !extensions.is_empty() {
        dialog = dialog.add_filter("Supported files", extensions);
    }
    dialog.pick_file()
}
