// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reads a DICOM series on a worker thread, so the frame loop does not wait for the disk or the
//! parser. The GPU upload still happens on the frame thread, when the result is taken.
use crate::scene::normalise;
use std::error::Error;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use tpt_nova_viz_volume::{load_volume, source_for_path, Volume};

/// A series being read in the background. Its result arrives once; poll for it each frame.
pub struct PendingLoad {
    rx: Receiver<Result<Volume, String>>,
}

impl PendingLoad {
    /// Starts reading the DICOM series in `path` (a folder) on a new thread.
    pub fn spawn(path: &str) -> Self {
        let path = path.trim().to_owned();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = read_series(Path::new(&path)).map_err(|e| e.to_string());
            // The receiver is gone only when the viewer has closed, so a failed send is ignored.
            let _ = tx.send(result);
        });
        Self { rx }
    }

    /// `None` while the read is still running. A worker that stopped without a result is a
    /// failure.
    pub fn poll(&self) -> Option<Result<Volume, String>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the loader thread stopped".into())),
        }
    }
}

/// Reads and stacks the series, then maps its values onto `0..=1` for the window controls.
fn read_series(path: &Path) -> Result<Volume, Box<dyn Error>> {
    // A folder is a DICOM series; a file is one NRRD or DICOM file.
    let raw = if path.is_dir() {
        tpt_nova_viz_volume::load_dicom_dir(path)?.0
    } else {
        let source = source_for_path(path).ok_or("not a volume file the viewer reads")?;
        load_volume(&source)?
    };
    Ok(normalise(&raw)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn el(tag: (u16, u16), value: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&tag.0.to_le_bytes());
        out.extend_from_slice(&tag.1.to_le_bytes());
        out.extend_from_slice(&(value.len() as u32).to_le_bytes());
        out.extend_from_slice(value);
        out
    }

    /// An implicit-VR little-endian 2×2, 16-bit slice with the given pixels.
    fn slice(pixels: [u16; 4]) -> Vec<u8> {
        let mut file = vec![0u8; 128];
        file.extend_from_slice(b"DICM");
        let uid = b"1.2.840.10008.1.2\0";
        file.extend_from_slice(&0x0002u16.to_le_bytes());
        file.extend_from_slice(&0x0010u16.to_le_bytes());
        file.extend_from_slice(b"UI");
        file.extend_from_slice(&(uid.len() as u16).to_le_bytes());
        file.extend_from_slice(uid);
        file.extend(el((0x0028, 0x0010), &2u16.to_le_bytes()));
        file.extend(el((0x0028, 0x0011), &2u16.to_le_bytes()));
        file.extend(el((0x0028, 0x0100), &16u16.to_le_bytes()));
        let px: Vec<u8> = pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
        file.extend(el((0x7FE0, 0x0010), &px));
        file
    }

    /// Waits for a pending load to finish, with a limit so a hang fails the test.
    fn wait(pending: &PendingLoad) -> Result<Volume, String> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(result) = pending.poll() {
                return result;
            }
            assert!(Instant::now() < deadline, "load did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn background_load_returns_the_normalised_series() {
        let dir = std::env::temp_dir().join(format!("tpt-ui-load-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.dcm"), slice([0, 100, 200, 300])).unwrap();
        std::fs::write(dir.join("b.dcm"), slice([400, 500, 600, 700])).unwrap();
        let pending = PendingLoad::spawn(dir.to_str().unwrap());
        let loaded = wait(&pending);
        std::fs::remove_dir_all(&dir).unwrap();
        let volume = loaded.unwrap();
        assert_eq!(volume.dims, [2, 2, 2]);
        // Normalised: the smallest value maps to 0 and the largest to 1.
        assert_eq!(volume.min_max(), (0.0, 1.0));
    }

    #[test]
    fn missing_folder_reports_the_error_on_the_result() {
        let dir = std::env::temp_dir().join("tpt-ui-load-does-not-exist");
        let pending = PendingLoad::spawn(dir.to_str().unwrap());
        assert!(wait(&pending).is_err());
    }
}
