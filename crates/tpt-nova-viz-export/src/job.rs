// SPDX-License-Identifier: MIT OR Apache-2.0
//! Export jobs: components, background execution, progress and cancellation.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use tpt_nova_ecs::{Component, Entity, World};
use tpt_nova_viz_core::{VizError, VizResult};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PageSize {
    A4Landscape,
    A4Portrait,
    Letter,
    /// Width and height in millimetres.
    Custom {
        width_mm: f32,
        height_mm: f32,
    },
}

impl PageSize {
    /// Size in PDF points (1/72 inch).
    pub fn points(self) -> (f32, f32) {
        let mm = 72.0 / 25.4;
        match self {
            PageSize::A4Landscape => (297.0 * mm, 210.0 * mm),
            PageSize::A4Portrait => (210.0 * mm, 297.0 * mm),
            PageSize::Letter => (8.5 * 72.0, 11.0 * 72.0),
            PageSize::Custom {
                width_mm,
                height_mm,
            } => (width_mm * mm, height_mm * mm),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ExportFormat {
    Png {
        width: u32,
        height: u32,
    },
    Jpeg {
        width: u32,
        height: u32,
        quality: u8,
    },
    Pdf {
        page_size: PageSize,
    },
    Mp4 {
        width: u32,
        height: u32,
        fps: u32,
        bitrate: u32,
    },
    Gltf {
        binary: bool,
    },
    Obj,
    Stl,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExportStatus {
    Pending,
    InProgress,
    Complete,
    Failed { error: String },
}

/// Tuning for tiled rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportSettings {
    /// Edge length of square render tiles in pixels.
    pub tile_size: u32,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self { tile_size: 512 }
    }
}

/// An export request and its state. Lives on an entity.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportJob {
    pub format: ExportFormat,
    pub output_path: PathBuf,
    pub settings: ExportSettings,
    pub status: ExportStatus,
    /// `0.0..=1.0`.
    pub progress: f32,
}

impl Component for ExportJob {}

impl ExportJob {
    pub fn new(format: ExportFormat, output_path: impl Into<PathBuf>) -> Self {
        Self {
            format,
            output_path: output_path.into(),
            settings: ExportSettings::default(),
            status: ExportStatus::Pending,
            progress: 0.0,
        }
    }
}

/// Shared progress and cancellation flags for one background job.
#[derive(Debug, Clone, Default)]
pub struct ExportControl {
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU32>,
}

impl ExportControl {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Returns `Err(Cancelled)` once cancellation was requested. Call between work units.
    pub fn check(&self) -> VizResult<()> {
        if self.is_cancelled() {
            Err(VizError::Cancelled)
        } else {
            Ok(())
        }
    }

    pub fn set_progress(&self, p: f32) {
        self.progress
            .store(p.clamp(0.0, 1.0).to_bits(), Ordering::SeqCst);
    }

    pub fn progress(&self) -> f32 {
        f32::from_bits(self.progress.load(Ordering::SeqCst))
    }
}

/// A running background export.
pub struct ExportHandle {
    pub control: ExportControl,
    rx: Receiver<VizResult<PathBuf>>,
}

impl ExportHandle {
    /// Non-blocking poll for the outcome.
    pub fn try_result(&self) -> Option<VizResult<PathBuf>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err(VizError::Format("export thread panicked".into())))
            }
        }
    }

    /// Blocks until the export finishes.
    pub fn wait(self) -> VizResult<PathBuf> {
        self.rx
            .recv()
            .unwrap_or_else(|_| Err(VizError::Format("export thread panicked".into())))
    }
}

/// Runs `work` on a background thread. `work` receives the control block and should call
/// [`ExportControl::check`] and [`ExportControl::set_progress`] as it goes.
pub fn spawn_export<F>(work: F) -> ExportHandle
where
    F: FnOnce(ExportControl) -> VizResult<PathBuf> + Send + 'static,
{
    let control = ExportControl::default();
    let (tx, rx) = channel();
    let c = control.clone();
    std::thread::spawn(move || {
        let result = work(c.clone());
        if result.is_ok() {
            c.set_progress(1.0);
        }
        let _ = tx.send(result);
    });
    ExportHandle { control, rx }
}

/// Running jobs keyed by the entity holding their [`ExportJob`].
#[derive(Default)]
pub struct ExportJobs {
    running: Vec<(Entity, Mutex<ExportHandle>)>,
}

impl ExportJobs {
    pub fn insert(&mut self, entity: Entity, handle: ExportHandle) {
        self.running.push((entity, Mutex::new(handle)));
    }

    pub fn len(&self) -> usize {
        self.running.len()
    }

    pub fn is_empty(&self) -> bool {
        self.running.is_empty()
    }
}

/// Copies progress into each [`ExportJob`] and records finished or failed jobs.
pub fn export_progress_system(world: &mut World) {
    let updates = {
        let Some(jobs) = world.resource_mut::<ExportJobs>() else {
            return;
        };
        let mut finished = Vec::new();
        let mut still = Vec::new();
        for (entity, handle) in jobs.running.drain(..) {
            let h = handle.into_inner().unwrap_or_else(|e| e.into_inner());
            let progress = h.control.progress();
            match h.try_result() {
                Some(result) => finished.push((entity, Some(result), progress)),
                None => {
                    finished.push((entity, None, progress));
                    still.push((entity, Mutex::new(h)));
                }
            }
        }
        jobs.running = still;
        finished
    };
    for (entity, result, progress) in updates {
        if let Some(job) = world.get_component_mut::<ExportJob>(entity) {
            job.progress = progress;
            job.status = match &result {
                Some(Ok(_)) => ExportStatus::Complete,
                Some(Err(e)) => ExportStatus::Failed {
                    error: e.to_string(),
                },
                None => ExportStatus::InProgress,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn background_export_reports_progress_and_cancels() {
        let handle = spawn_export(|ctl| {
            for i in 0..1000 {
                ctl.check()?;
                ctl.set_progress(i as f32 / 1000.0);
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(PathBuf::from("done.png"))
        });
        std::thread::sleep(Duration::from_millis(20));
        handle.control.cancel();
        let res = handle.wait();
        assert!(matches!(res, Err(VizError::Cancelled)));
    }

    #[test]
    fn system_marks_jobs_complete() {
        let mut world = World::new();
        let e = world.spawn();
        world.add_component(e, ExportJob::new(ExportFormat::Obj, "out.obj"));
        world.add_resource(ExportJobs::default());
        let handle = spawn_export(|_| Ok(PathBuf::from("out.obj")));
        world
            .resource_mut::<ExportJobs>()
            .unwrap()
            .insert(e, handle);
        let start = Instant::now();
        loop {
            export_progress_system(&mut world);
            if world.get_component::<ExportJob>(e).unwrap().status == ExportStatus::Complete {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(world.resource::<ExportJobs>().unwrap().is_empty());
    }

    #[test]
    fn page_sizes_in_points() {
        let (w, h) = PageSize::Letter.points();
        assert_eq!((w, h), (612.0, 792.0));
        let (lw, lh) = PageSize::A4Landscape.points();
        assert!(lw > lh);
    }
}
