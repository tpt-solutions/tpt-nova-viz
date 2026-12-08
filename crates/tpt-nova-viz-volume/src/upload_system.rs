use crate::{
    load_raw, load_volume, upload_volume, GpuVolume, Volume, VolumeData, VolumeDataSource,
    VolumeFormat,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Mutex;
use std::time::SystemTime;
use tpt_nova_ecs::{Entity, World};
use tpt_nova_viz_core::{UVec3, Vec3, VizError, VizResult};
use tpt_nova_viz_render::GpuRenderer;

/// The inputs an upload depends on. The samples come from the source, and the grid from the
/// dimensions and voxel size, so a change to any of them makes the upload stale. The transfer
/// function and sampling rate are not part of it, since they do not change the samples.
///
/// A file source also records its modification time, so a file rewritten in place is noticed.
/// A generated source has no comparable identity, so its upload is kept until the component is
/// removed.
#[derive(Debug, Clone, PartialEq)]
struct SourceKey {
    dimensions: UVec3,
    voxel_bits: [u32; 3],
    file: Option<FileKey>,
}

#[derive(Debug, Clone, PartialEq)]
struct FileKey {
    path: PathBuf,
    format: Option<VolumeFormat>,
    modified: Option<SystemTime>,
}

impl SourceKey {
    fn of(data: &VolumeData) -> Self {
        let file = match &data.data {
            VolumeDataSource::Raw { path, format } => Some(FileKey {
                path: path.clone(),
                format: Some(*format),
                modified: modified(path),
            }),
            VolumeDataSource::Dicom { path } | VolumeDataSource::Nrrd { path } => Some(FileKey {
                path: path.clone(),
                format: None,
                modified: modified(path),
            }),
            VolumeDataSource::Generated { .. } => None,
        };
        let v = data.voxel_size;
        Self {
            dimensions: data.dimensions,
            voxel_bits: [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()],
            file,
        }
    }
}

fn modified(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// A load running on a worker thread, and the inputs it was started from.
struct PendingLoad {
    key: SourceKey,
    // A mutex makes the receiver `Sync`, which a world resource must be.
    rx: Mutex<Receiver<VizResult<Volume>>>,
}

/// The uploaded volumes, keyed by entity, each with the inputs it was built from. Stored as a
/// world resource by [`volume_upload_system`].
#[derive(Default)]
pub struct GpuVolumes {
    uploaded: HashMap<Entity, (SourceKey, GpuVolume)>,
    failed: HashMap<Entity, SourceKey>,
    loading: HashMap<Entity, PendingLoad>,
}

impl GpuVolumes {
    /// The upload for `entity`, if it has one.
    pub fn get(&self, entity: Entity) -> Option<&GpuVolume> {
        self.uploaded.get(&entity).map(|(_, gpu)| gpu)
    }

    /// Number of uploaded volumes.
    pub fn len(&self) -> usize {
        self.uploaded.len()
    }

    /// Whether no volume is uploaded.
    pub fn is_empty(&self) -> bool {
        self.uploaded.is_empty()
    }

    /// Number of file loads still running on worker threads.
    pub fn loading(&self) -> usize {
        self.loading.len()
    }
}

/// What one run of [`volume_upload_system`] did.
#[derive(Debug, Default)]
pub struct VolumeUploadReport {
    /// Entities uploaded by this run, including ones whose source changed.
    pub uploaded: Vec<Entity>,
    /// Entities whose source changed since their last upload, so the old upload was replaced.
    pub replaced: Vec<Entity>,
    /// Entities whose source could not be loaded, with the reason. Each is reported once, until
    /// its source changes.
    pub failed: Vec<(Entity, VizError)>,
    /// Uploads released because their entity no longer has `VolumeData`.
    pub released: usize,
    /// File loads started by this run, which finish on a worker thread.
    pub started: Vec<Entity>,
}

/// Uploads the volume of every `VolumeData` entity that has none yet, re-uploads one whose source
/// has changed, and releases uploads whose entity has lost its `VolumeData`. Call it once per
/// frame before rendering.
///
/// File sources (raw, DICOM, NRRD) are read on a worker thread. The frame that starts a read
/// does not wait for it, and a later frame uploads the result. Generated sources are built on
/// the calling thread, since they are cheap and need no file. Entities that are up to date cost
/// one metadata read each for file sources.
pub fn volume_upload_system(world: &mut World, renderer: &mut GpuRenderer) -> VolumeUploadReport {
    if world.resource::<GpuVolumes>().is_none() {
        world.add_resource(GpuVolumes::default());
    }
    let mut report = VolumeUploadReport::default();

    let present: HashSet<Entity> = world
        .query_1::<VolumeData>()
        .into_iter()
        .map(|(e, _)| e)
        .collect();

    // Decide what to do with the world borrowed, then act once the borrow ends.
    let mut synchronous = Vec::new();
    let mut to_start = Vec::new();
    for (entity, data) in world.query_1::<VolumeData>() {
        let key = SourceKey::of(data);
        let known = world.resource::<GpuVolumes>().is_some_and(|g| {
            g.uploaded.get(&entity).is_some_and(|(k, _)| *k == key)
                || g.failed.get(&entity) == Some(&key)
                || g.loading.get(&entity).is_some_and(|p| p.key == key)
        });
        if known {
            continue;
        }
        match detached_file_source(&data.data) {
            Some(source) => to_start.push((entity, key, source, data.dimensions, data.voxel_size)),
            None => synchronous.push((
                entity,
                key,
                load_source(&data.data, data.dimensions, data.voxel_size),
            )),
        }
    }

    let Some(gpu) = world.resource_mut::<GpuVolumes>() else {
        return report;
    };
    let before = gpu.uploaded.len();
    gpu.uploaded.retain(|e, _| present.contains(e));
    gpu.failed.retain(|e, _| present.contains(e));
    gpu.loading.retain(|e, _| present.contains(e));
    report.released = before - gpu.uploaded.len();

    for (entity, key, source, dims, voxel) in to_start {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(load_source(&source, dims, voxel));
        });
        // A load for an older version of this entity is dropped with its receiver.
        gpu.loading.insert(
            entity,
            PendingLoad {
                key,
                rx: Mutex::new(rx),
            },
        );
        report.started.push(entity);
    }

    // Finished loads, from earlier frames as well as the synchronous ones.
    let mut finished = Vec::new();
    for (entity, pending) in gpu.loading.iter() {
        let received = match pending.rx.lock() {
            Ok(rx) => rx.try_recv(),
            Err(_) => Err(TryRecvError::Disconnected),
        };
        match received {
            Ok(result) => finished.push((*entity, pending.key.clone(), result)),
            Err(TryRecvError::Disconnected) => finished.push((
                *entity,
                pending.key.clone(),
                Err(VizError::InvalidArgument("volume loader stopped".into())),
            )),
            Err(TryRecvError::Empty) => {}
        }
    }
    for (entity, _, _) in &finished {
        gpu.loading.remove(entity);
    }
    finished.extend(synchronous);

    for (entity, key, outcome) in finished {
        let upload = outcome.and_then(|volume| upload_volume(renderer, &volume));
        match upload {
            Ok(upload) => {
                gpu.failed.remove(&entity);
                if gpu.uploaded.insert(entity, (key, upload)).is_some() {
                    report.replaced.push(entity);
                }
                report.uploaded.push(entity);
            }
            Err(err) => {
                gpu.failed.insert(entity, key);
                report.failed.push((entity, err));
            }
        }
    }
    report
}

/// A copy of a file source that can be moved to a worker thread, or `None` for a generated one.
fn detached_file_source(source: &VolumeDataSource) -> Option<VolumeDataSource> {
    match source {
        VolumeDataSource::Raw { path, format } => Some(VolumeDataSource::Raw {
            path: path.clone(),
            format: *format,
        }),
        VolumeDataSource::Dicom { path } => Some(VolumeDataSource::Dicom { path: path.clone() }),
        VolumeDataSource::Nrrd { path } => Some(VolumeDataSource::Nrrd { path: path.clone() }),
        VolumeDataSource::Generated { .. } => None,
    }
}

/// Loads the samples of `source`. A raw file needs the dimensions and voxel size from the
/// component, because the file has no header. Other sources carry their own.
fn load_source(
    source: &VolumeDataSource,
    dimensions: UVec3,
    voxel_size: Vec3,
) -> VizResult<Volume> {
    match source {
        VolumeDataSource::Raw { path, format } => {
            let dims = [
                dimensions.x as usize,
                dimensions.y as usize,
                dimensions.z as usize,
            ];
            load_raw(&std::fs::read(path)?, dims, voxel_size.as_dvec3(), *format)
        }
        other => load_volume(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        render_dvr_gpu, render_dvr_uploaded, RayCamera, RenderOptions, TransferFunction,
        VolumeGenerator,
    };
    use tpt_nova_viz_core::{DVec3, UVec3, Vec3};

    /// An 8 by 8 by 8 block of ones.
    struct Block;

    impl VolumeGenerator for Block {
        fn dimensions(&self) -> [usize; 3] {
            [8, 8, 8]
        }
        fn generate(&self) -> Vec<f32> {
            vec![1.0; 512]
        }
    }

    fn spawn_volume(world: &mut World, data: VolumeDataSource) -> Entity {
        let entity = world.spawn();
        world.add_component(
            entity,
            VolumeData {
                dimensions: UVec3::splat(8),
                voxel_size: Vec3::ONE,
                data,
                transfer_function: TransferFunction::default(),
                sampling_rate: 1.0,
            },
        );
        entity
    }

    /// Runs the system until no file load is running, and merges what each run did.
    fn settle(world: &mut World, gpu: &mut GpuRenderer) -> VolumeUploadReport {
        let mut total = VolumeUploadReport::default();
        for _ in 0..10_000 {
            let r = volume_upload_system(world, gpu);
            total.uploaded.extend(r.uploaded);
            total.replaced.extend(r.replaced);
            total.failed.extend(r.failed);
            total.started.extend(r.started);
            total.released += r.released;
            if world
                .resource::<GpuVolumes>()
                .is_some_and(|g| g.loading() == 0)
            {
                return total;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("volume loads did not finish");
    }

    fn block_source() -> VolumeDataSource {
        VolumeDataSource::Generated {
            generator: Box::new(Block),
        }
    }

    #[test]
    fn each_volume_is_uploaded_once_and_released_with_its_component() {
        let Some(mut gpu) = tpt_nova_viz_render::gpu_for_test("volume upload system") else {
            return;
        };
        let mut world = World::new();
        let entity = spawn_volume(&mut world, block_source());

        let first = volume_upload_system(&mut world, &mut gpu);
        assert_eq!(first.uploaded, vec![entity]);
        assert!(first.failed.is_empty());

        let again = volume_upload_system(&mut world, &mut gpu);
        assert!(again.uploaded.is_empty(), "a second run uploads nothing");
        let uploads = world.resource::<GpuVolumes>().unwrap();
        assert_eq!(uploads.len(), 1);
        assert_eq!(uploads.get(entity).unwrap().dims(), [8, 8, 8]);

        world.remove_component::<VolumeData>(entity);
        let gone = volume_upload_system(&mut world, &mut gpu);
        assert_eq!(gone.released, 1);
        assert!(world.resource::<GpuVolumes>().unwrap().is_empty());
    }

    #[test]
    fn the_uploaded_volume_renders_like_a_one_shot_upload() {
        let Some(mut gpu) = tpt_nova_viz_render::gpu_for_test("volume upload renders") else {
            return;
        };
        let mut world = World::new();
        let entity = spawn_volume(&mut world, block_source());
        volume_upload_system(&mut world, &mut gpu);

        let volume = Volume::new([8, 8, 8], DVec3::ONE, vec![1.0; 512]).unwrap();
        let tf = TransferFunction::default();
        let camera = RayCamera {
            eye: DVec3::new(4.0, 4.0, 40.0),
            target: DVec3::splat(4.0),
            up: DVec3::Y,
            fov_y: 0.6,
        };
        let opts = RenderOptions {
            step: 0.5,
            window: 1.0,
            level: 0.5,
            clip: None,
            density: 2.0,
        };
        let expected = render_dvr_gpu(&mut gpu, &volume, &tf, &camera, 32, 32, &opts).unwrap();
        let uploads = world.resource::<GpuVolumes>().unwrap();
        let actual = render_dvr_uploaded(
            &mut gpu,
            uploads.get(entity).unwrap(),
            &tf,
            &camera,
            32,
            32,
            &opts,
        )
        .unwrap();
        assert_eq!(actual.pixels, expected.pixels);
    }

    #[test]
    fn a_missing_file_is_reported_once_and_not_retried() {
        let Some(mut gpu) = tpt_nova_viz_render::gpu_for_test("volume upload failure") else {
            return;
        };
        let mut world = World::new();
        let entity = spawn_volume(
            &mut world,
            VolumeDataSource::Nrrd {
                path: "no-such-dir/missing.nrrd".into(),
            },
        );

        let first = settle(&mut world, &mut gpu);
        assert_eq!(first.failed.len(), 1);
        assert_eq!(first.failed[0].0, entity);

        let second = volume_upload_system(&mut world, &mut gpu);
        assert!(
            second.failed.is_empty() && second.started.is_empty(),
            "the failure is not reported or loaded again"
        );
        assert!(world
            .resource::<GpuVolumes>()
            .unwrap()
            .get(entity)
            .is_none());
    }

    #[test]
    fn a_changed_source_is_uploaded_again_and_an_unchanged_one_is_not() {
        let Some(mut gpu) = tpt_nova_viz_render::gpu_for_test("volume replacement") else {
            return;
        };
        let path =
            std::env::temp_dir().join(format!("tpt-volume-replace-{}.raw", std::process::id()));
        std::fs::write(&path, vec![0u8; 512]).unwrap();
        let mut world = World::new();
        let entity = spawn_volume(
            &mut world,
            VolumeDataSource::Raw {
                path: path.clone(),
                format: VolumeFormat::Raw8,
            },
        );

        let first = settle(&mut world, &mut gpu);
        assert_eq!(first.uploaded, vec![entity]);

        let unchanged = volume_upload_system(&mut world, &mut gpu);
        assert!(unchanged.started.is_empty() && unchanged.uploaded.is_empty());

        // Rewrite the file in place and move its timestamp on, so the change is visible.
        std::fs::write(&path, vec![255u8; 512]).unwrap();
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() + std::time::Duration::from_secs(3600))
            .unwrap();
        drop(file);
        let rewritten = settle(&mut world, &mut gpu);
        assert_eq!(rewritten.replaced, vec![entity]);

        world
            .get_component_mut::<VolumeData>(entity)
            .unwrap()
            .voxel_size = Vec3::splat(2.0);
        let resized = settle(&mut world, &mut gpu);
        assert_eq!(resized.replaced, vec![entity]);
        assert_eq!(world.resource::<GpuVolumes>().unwrap().len(), 1);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_file_load_starts_on_one_frame_and_uploads_on_a_later_one() {
        let Some(mut gpu) = tpt_nova_viz_render::gpu_for_test("volume async load") else {
            return;
        };
        let path =
            std::env::temp_dir().join(format!("tpt-volume-async-{}.raw", std::process::id()));
        std::fs::write(&path, vec![7u8; 512]).unwrap();
        let mut world = World::new();
        let entity = spawn_volume(
            &mut world,
            VolumeDataSource::Raw {
                path: path.clone(),
                format: VolumeFormat::Raw8,
            },
        );

        let started = volume_upload_system(&mut world, &mut gpu);
        assert_eq!(started.started, vec![entity]);
        let done = settle(&mut world, &mut gpu);
        assert_eq!(done.uploaded, vec![entity]);
        assert!(world
            .resource::<GpuVolumes>()
            .unwrap()
            .get(entity)
            .is_some());
        let _ = std::fs::remove_file(&path);
    }
}
