// SPDX-License-Identifier: MIT OR Apache-2.0
//! The point-cloud loader as a registered driver: each version loads a file into the streamer,
//! and the active version can be swapped on the registry.
use std::path::PathBuf;
use std::sync::Arc;
use tpt_nova_drivers::{CapabilitySet, Driver, DriverContext, DriverRegistry, DriverVersion};
use tpt_nova_ecs::{ComponentTypeId, World};
use tpt_nova_viz_pointcloud::{
    ChunkStreamer, LoaderMode, LodSettings, PointCloudFormat, PointCloudLoaderDriver,
    PointCloudSource,
};

fn sample_pts() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.pts")
}

fn work_root(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("tpt-loader-{name}-{}", std::process::id()))
}

fn loader(name: &str, version: DriverVersion, mode: LoaderMode) -> PointCloudLoaderDriver {
    PointCloudLoaderDriver::new(
        "pointcloud_loader",
        version,
        mode,
        work_root(name),
        LodSettings::default(),
        64,
        8,
    )
    .unwrap()
}

fn world_with_source() -> (World, tpt_nova_ecs::Entity) {
    let mut world = World::new();
    world.add_resource(ChunkStreamer::new(100_000, 16));
    let entity = world.spawn();
    world.add_component(
        entity,
        PointCloudSource::File {
            path: sample_pts(),
            format: PointCloudFormat::Pts,
        },
    );
    (world, entity)
}

fn context() -> DriverContext {
    DriverContext::new(0, 0.016, CapabilitySet::empty())
}

#[test]
fn bulk_and_streaming_versions_build_the_same_tree() {
    let mut node_counts = Vec::new();
    for (name, mode) in [
        ("bulk", LoaderMode::Bulk),
        ("stream", LoaderMode::Streaming),
    ] {
        let (mut world, entity) = world_with_source();
        let driver = loader(name, DriverVersion::new(1, 0, 0), mode);
        assert_eq!(driver.mode(), mode);
        driver.update(&context(), &mut world).unwrap();

        let streamer = world.resource::<ChunkStreamer>().unwrap();
        let state = streamer.clouds.get(&entity).expect("cloud is loaded");
        assert!(state.index.root().is_some(), "{name}: empty tree");
        node_counts.push(state.index.nodes().len());
    }
    // The out-of-core build matches the in-memory one node for node (see `build_octree_from_file`).
    assert_eq!(node_counts[0], node_counts[1]);
}

#[test]
fn a_cloud_is_loaded_once() {
    let (mut world, _) = world_with_source();
    let driver = loader("once", DriverVersion::new(1, 0, 0), LoaderMode::Bulk);
    driver.update(&context(), &mut world).unwrap();
    driver.update(&context(), &mut world).unwrap();
    assert_eq!(world.resource::<ChunkStreamer>().unwrap().clouds.len(), 1);
}

#[test]
fn active_loader_version_is_swapped_on_the_registry() {
    let registry = DriverRegistry::new();
    let component = ComponentTypeId::of::<PointCloudSource>();
    let bulk = DriverVersion::new(1, 0, 0);
    let streaming = DriverVersion::new(1, 1, 0);
    registry
        .register(Arc::new(loader("swap", bulk, LoaderMode::Bulk)))
        .unwrap();
    registry
        .register(Arc::new(loader("swap", streaming, LoaderMode::Streaming)))
        .unwrap();
    registry.activate(component, bulk).unwrap();

    let (mut world, first) = world_with_source();
    registry
        .active(component)
        .unwrap()
        .update(&context(), &mut world)
        .unwrap();

    registry.activate(component, streaming).unwrap();
    assert_eq!(
        registry.snapshot().active_version(component),
        Some(streaming)
    );
    let second = world.spawn();
    world.add_component(
        second,
        PointCloudSource::File {
            path: sample_pts(),
            format: PointCloudFormat::Pts,
        },
    );
    registry
        .active(component)
        .unwrap()
        .update(&context(), &mut world)
        .unwrap();

    let streamer = world.resource::<ChunkStreamer>().unwrap();
    assert!(
        streamer.clouds.contains_key(&first),
        "bulk-loaded cloud kept"
    );
    assert!(
        streamer.clouds.contains_key(&second),
        "streamed cloud loaded"
    );
}
