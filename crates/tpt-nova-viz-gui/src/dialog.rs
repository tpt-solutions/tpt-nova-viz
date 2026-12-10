// SPDX-License-Identifier: MIT OR Apache-2.0
//! Native file and folder dialogs for the viewer (TODO M5.2). Uses `rfd`, which is MIT licensed.
//! On Linux `rfd` uses the desktop portal, so the dialogs need a desktop session. The dialogs
//! block, so the caller runs them on a worker thread.
use std::path::{Path, PathBuf};

/// Shows an open-file dialog titled `title`, offering `extensions` (without dots) as a filter,
/// and opening in `start` when that is an existing folder. Returns the chosen path, or `None`
/// when the user cancels.
pub fn open_file(title: &str, extensions: &[&str], start: Option<&Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if !extensions.is_empty() {
        dialog = dialog.add_filter("Supported files", extensions);
    }
    if let Some(dir) = start.filter(|d| d.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_file()
}

/// Shows a folder dialog titled `title`, opening in `start` when that is an existing folder.
/// Returns the chosen folder, or `None` when the user cancels.
pub fn open_folder(title: &str, start: Option<&Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if let Some(dir) = start.filter(|d| d.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_folder()
}
