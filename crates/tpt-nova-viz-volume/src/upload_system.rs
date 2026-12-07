// SPDX-License-Identifier: MIT OR Apache-2.0
//! ECS system that keeps each volume entity's samples on the GPU.
//!
//! [`volume_upload_system`] loads and uploads every `VolumeData` entity it has not yet seen, and
//! releases the upload when the entity loses its `VolumeData`. Rendering reads the handle from
//! [`GpuVolumes`] with [`render_dvr_uploaded`](crate::render_dvr_uploaded), so the samples are
//! not copied again on each frame.
//!
//! Loading runs on the calling thread, so a large file blocks that frame. A source that fails
//! is reported once and not retried until its `VolumeData` is removed.
use crate::{
    load_raw, load_volume, upload_volume, GpuVolume, Volume, VolumeData, VolumeDataSource,
};
use std::collections::{HashMap, HashSet};
use tpt_nova_ecs::{Entity, World};
use tpt_nova_viz_core::{VizError, VizResult};
use tpt_nova_viz_render::GpuRenderer;

/// The uploaded volumes, keyed by entity. Stored as a world resource by
/// [`volume_upload_system`].
#[derive(Default)]
pub struct GpuVolumes {
    uploaded: HashMap<Entity, GpuVolume>,
    failed: HashSet<Entity>,
}

impl GpuVolumes {
    /// The upload for `entity`, if it has one.
    pub fn get(&self, entity: Entity) -> Option<&GpuVolume> {
        self.uploaded.get(&entity)
    }

    /// Number of uploaded volumes.
    pub fn len(&self) -> usize {
        self.uploaded.len()
    }

    /// Whether no volume is uploaded.
    pub fn is_empty(&self) -> bool {
        self.uploaded.is_empty()
    }
}

/// What one run of [`volume_upload_system`] did.
#[derive(Debug, Default)]
pub struct VolumeUploadReport {
    /// Entities uploaded by this run.
    pub uploaded: Vec<Entity>,
    /// Entities whose source could not be loaded, with the reason. Each is reported once.
    pub failed: Vec<(Entity, VizError)>,
    /// Uploads released because their entity no longer has `VolumeData`.
    pub released: usize,
}

/// Uploads the volume of every `VolumeData` entity that has none yet, and releases uploads whose
/// entity has lost its `VolumeData`. Call it once per frame before rendering. Entities that are
/// already uploaded cost nothing here.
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

    // Load with the world borrowed, then store the results once the borrow ends.
    let mut outcomes = Vec::new();
    for (entity, data) in world.query_1::<VolumeData>() {
        let known = world
            .resource::<GpuVolumes>()
            .is_some_and(|g| g.uploaded.contains_key(&entity) || g.failed.contains(&entity));
        if known {
            continue;
        }
        outcomes.push((entity, load_and_upload(data, renderer)));
    }

    let Some(gpu) = world.resource_mut::<GpuVolumes>() else {
        return report;
    };
    let before = gpu.uploaded.len();
    gpu.uploaded.retain(|e, _| present.contains(e));
    gpu.failed.retain(|e| present.contains(e));
    report.released = before - gpu.uploaded.len();

    for (entity, outcome) in outcomes {
        match outcome {
            Ok(upload) => {
                gpu.uploaded.insert(entity, upload);
                report.uploaded.push(entity);
            }
            Err(err) => {
                gpu.failed.insert(entity);
                report.failed.push((entity, err));
            }
        }
    }
    report
}

fn load_and_upload(data: &VolumeData, renderer: &mut GpuRenderer) -> VizResult<GpuVolume> {
    let volume = load_source(data)?;
    upload_volume(renderer, &volume)
}

/// Loads the samples for `data`. A raw file needs the dimensions and voxel size from the
/// component, because the file has no header. Other sources carry their own.
fn load_source(data: &VolumeData) -> VizResult<Volume> {
    match &data.data {
        VolumeDataSource::Raw { path, format } => {
            let d = data.dimensions;
            let dims = [d.x as usize, d.y as usize, d.z as usize];
            load_raw(
                &std::fs::read(path)?,
                dims,
                data.voxel_size.as_dvec3(),
                *format,
            )
        }
        source => load_volume(source),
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

        let first = volume_upload_system(&mut world, &mut gpu);
        assert_eq!(first.failed.len(), 1);
        assert_eq!(first.failed[0].0, entity);

        let second = volume_upload_system(&mut world, &mut gpu);
        assert!(
            second.failed.is_empty(),
            "the failure is not reported again"
        );
        assert!(world
            .resource::<GpuVolumes>()
            .unwrap()
            .get(entity)
            .is_none());
    }
}
