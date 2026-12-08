// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reads a point cloud on a worker thread and builds its octree, so the frame loop does not wait
//! for the disk or the build.
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use tpt_nova_viz_pointcloud::{load_file, Octree};

/// Points per octree leaf, and the deepest level the build splits to.
const LEAF_POINTS: usize = 256;
const MAX_DEPTH: u8 = 16;

/// A point cloud being read in the background. Its result arrives once; poll for it each frame.
pub struct PendingCloud {
    rx: Receiver<Result<Octree, String>>,
}

impl PendingCloud {
    /// Starts reading and indexing the cloud at `path` on a new thread.
    pub fn spawn(path: &str) -> Self {
        let path = path.trim().to_owned();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = read_cloud(Path::new(&path)).map_err(|e| e.to_string());
            // The viewer may have closed by now; a failed send is ignored.
            let _ = tx.send(result);
        });
        Self { rx }
    }

    /// `None` while the read is still running.
    pub fn poll(&self) -> Option<Result<Octree, String>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the loader thread stopped".into())),
        }
    }
}

fn read_cloud(path: &Path) -> Result<Octree, Box<dyn std::error::Error + Send + Sync>> {
    let points = load_file(path).map_err(|e| e.to_string())?;
    if points.is_empty() {
        return Err("the file has no points".into());
    }
    Octree::build(points, LEAF_POINTS, MAX_DEPTH).map_err(|e| e.to_string().into())
}
