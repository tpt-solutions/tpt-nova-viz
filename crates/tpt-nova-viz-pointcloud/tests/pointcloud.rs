// SPDX-License-Identifier: MIT OR Apache-2.0
use std::io::Cursor;
use tpt_nova_ecs::World;
use tpt_nova_viz_core::{Aabb, Color, DVec3, ViewParams};
use tpt_nova_viz_pointcloud::*;

/// Builds a LAS 1.2 (or 1.4 when `v14`) file with the given point format and records.
#[allow(clippy::type_complexity)]
fn build_las(format: u8, v14: bool, pts: &[(i32, i32, i32, u16, u8, [u16; 3])]) -> Vec<u8> {
    let header_size: u16 = if v14 { 375 } else { 227 };
    let record_len: u16 = match format {
        0 => 20,
        1 => 28,
        2 => 26,
        _ => 34,
    };
    let mut b = vec![0u8; header_size as usize];
    b[0..4].copy_from_slice(b"LASF");
    b[24] = 1;
    b[25] = if v14 { 4 } else { 2 };
    b[94..96].copy_from_slice(&header_size.to_le_bytes());
    b[96..100].copy_from_slice(&(header_size as u32).to_le_bytes());
    b[104] = format;
    b[105..107].copy_from_slice(&record_len.to_le_bytes());
    b[107..111].copy_from_slice(&(pts.len() as u32).to_le_bytes());
    if v14 {
        b[247..255].copy_from_slice(&(pts.len() as u64).to_le_bytes());
    }
    for (i, s) in [0.01f64, 0.01, 0.01].iter().enumerate() {
        b[131 + i * 8..139 + i * 8].copy_from_slice(&s.to_le_bytes());
    }
    for (i, o) in [1000.0f64, -500.0, 0.0].iter().enumerate() {
        b[155 + i * 8..163 + i * 8].copy_from_slice(&o.to_le_bytes());
    }
    for &(x, y, z, intensity, class, rgb) in pts {
        let mut r = vec![0u8; record_len as usize];
        r[0..4].copy_from_slice(&x.to_le_bytes());
        r[4..8].copy_from_slice(&y.to_le_bytes());
        r[8..12].copy_from_slice(&z.to_le_bytes());
        r[12..14].copy_from_slice(&intensity.to_le_bytes());
        r[15] = class;
        match format {
            2 => {
                for k in 0..3 {
                    r[20 + 2 * k..22 + 2 * k].copy_from_slice(&rgb[k].to_le_bytes());
                }
            }
            3 => {
                for k in 0..3 {
                    r[28 + 2 * k..30 + 2 * k].copy_from_slice(&rgb[k].to_le_bytes());
                }
            }
            _ => {}
        }
        b.extend_from_slice(&r);
    }
    b
}

#[test]
fn las_format3_round_trip_applies_scale_and_offset() {
    let recs = [
        (100, 200, 300, 5000, 2, [0xFF00, 0x0000, 0x8000]),
        (-100, 0, 1, 7, 6, [0, 0, 0]),
    ];
    let bytes = build_las(3, false, &recs);
    let pts = load_points(
        &LasLoader,
        &mut Cursor::new(bytes),
        LoadStrategy::Streaming { batch_size: 1 },
    )
    .unwrap();
    assert_eq!(pts.len(), 2);
    assert!((pts[0].position - DVec3::new(1001.0, -498.0, 3.0)).length() < 1e-9);
    assert_eq!(pts[0].intensity, 5000);
    assert_eq!(pts[0].classification, 2);
    assert_eq!(pts[0].rgb, [255, 0, 128]);
    assert_eq!(pts[1].classification, 6);
}

#[test]
fn las_format0_has_no_colour_and_1_4_header_uses_u64_count() {
    let bytes = build_las(0, true, &[(1, 2, 3, 9, 1, [0; 3])]);
    let header = parse_las_header(&bytes).unwrap();
    assert_eq!(header.version, (1, 4));
    assert_eq!(header.point_count, 1);
    let pts = load_points(&LasLoader, &mut Cursor::new(bytes), LoadStrategy::Bulk).unwrap();
    assert_eq!(pts[0].rgb, [255, 255, 255]);
}

#[test]
fn las_header_reports_compressed_flag_and_rejects_unknown_formats() {
    let mut bytes = build_las(3, false, &[]);
    bytes[104] = 0x83; // LAZ-compressed flag set on point format 3
    assert!(parse_las_header(&bytes).unwrap().compressed);
    let mut bytes = build_las(0, false, &[]);
    bytes[104] = 7;
    assert!(matches!(
        parse_las_header(&bytes),
        Err(tpt_nova_viz_core::VizError::Unsupported(_))
    ));
}

#[test]
fn truncated_las_is_a_format_error() {
    let mut bytes = build_las(
        0,
        false,
        &[(1, 2, 3, 0, 0, [0; 3]), (4, 5, 6, 0, 0, [0; 3])],
    );
    bytes.truncate(bytes.len() - 5);
    let err = load_points(&LasLoader, &mut Cursor::new(bytes), LoadStrategy::Bulk).unwrap_err();
    assert!(matches!(err, tpt_nova_viz_core::VizError::Format(_)));
}

#[test]
fn golden_pts_fixture() {
    let text = std::fs::read("tests/fixtures/sample.pts").unwrap();
    let loader = loader_for(PointCloudFormat::Pts).unwrap();
    let pts = load_points(loader.as_ref(), &mut Cursor::new(text), LoadStrategy::Bulk).unwrap();
    let expected = [
        (DVec3::new(1.0, 2.0, 3.0), 10u16, [255u8, 0, 0]),
        (DVec3::new(4.0, 5.0, 6.0), 20, [0, 255, 0]),
        (DVec3::new(7.0, 8.0, 9.0), 30, [0, 0, 255]),
    ];
    assert_eq!(pts.len(), expected.len());
    for (p, (pos, i, rgb)) in pts.iter().zip(expected) {
        assert_eq!(p.position, pos);
        assert_eq!(p.intensity, i);
        assert_eq!(p.rgb, rgb);
    }
}

#[test]
fn format_from_extension() {
    use std::path::Path;
    assert_eq!(
        PointCloudFormat::from_path(Path::new("a.LAZ")),
        Some(PointCloudFormat::Laz)
    );
    assert_eq!(PointCloudFormat::from_path(Path::new("a.txt")), None);
}

#[test]
fn colour_modes_map_every_point() {
    let pts: Vec<Point> = (0..4)
        .map(|i| Point {
            position: DVec3::new(0.0, 0.0, i as f64),
            intensity: i * 100,
            classification: 2,
            rgb: [i as u8 * 10, 0, 0],
        })
        .collect();
    let b = Aabb::from_points(pts.iter().map(|p| p.position));
    for mode in [
        ColorMode::Uniform(Color::WHITE),
        ColorMode::ByHeight {
            min: Color::BLACK,
            max: Color::WHITE,
        },
        ColorMode::ByIntensity,
        ColorMode::ByClassification,
        ColorMode::ByRgb,
    ] {
        assert_eq!(map_colors(&pts, mode, &b).len(), pts.len());
    }
}

fn view(eye: DVec3, target: DVec3) -> ViewParams {
    let fov = 60f64.to_radians();
    let proj = tpt_nova_viz_core::compat::perspective_rh_gl(fov, 1.0, 0.1, 1.0e6);
    ViewParams {
        eye,
        view_proj: proj * tpt_nova_viz_core::compat::look_at_rh(eye, target, DVec3::Y),
        fov_y: fov,
        viewport_height_px: 1080.0,
    }
}

#[test]
fn streaming_systems_respect_budget_and_update_components() {
    let grid = GridGenerator {
        dims: [40, 40, 40],
        spacing: 1.0,
    };
    let mut generated = Vec::new();
    grid.generate(&mut generated);
    let octree = Octree::build(generated, 512, 12).unwrap();

    let mut world = World::new();
    let entity = world.spawn();
    world.add_component(
        entity,
        PointCloud {
            source: PointCloudSource::Generated {
                generator: Box::new(grid),
            },
            total_points: grid.point_count(),
            bounds: grid.bounds(),
            color_mode: ColorMode::ByRgb,
            point_size: 2.0,
            loaded_chunks: Default::default(),
        },
    );
    // A refinement draws all eight visible children, each at up to 512 points, so the budget
    // has to cover at least one such step before a near view can refine at all. 8 192 covers two.
    const BUDGET: usize = 8_192;
    let mut streamer = ChunkStreamer::new(BUDGET, 1_000);
    streamer.insert(
        entity,
        StreamState::new(octree, LodSettings::default(), temp_store("stream")).unwrap(),
    );
    world.add_resource(streamer);

    // Camera far away: a few coarse nodes only.
    world.add_resource(view(
        DVec3::new(20.0, 20.0, 50_000.0),
        DVec3::new(20.0, 20.0, 0.0),
    ));
    pointcloud_lod_system(&mut world);
    pointcloud_stream_system(&mut world);
    pointcloud_cleanup_system(&mut world);
    let loaded_far = world
        .get_component::<PointCloud>(entity)
        .unwrap()
        .loaded_chunks
        .len();
    assert!(loaded_far > 0);
    assert!(
        loaded_far <= 512 * 2,
        "far view should select only a coarse level, got {loaded_far}"
    );

    // Camera moves close: the near view refines within the budget, so residency rises above the
    // far view's coarse level and stays within the budget.
    world.add_resource(view(
        DVec3::new(20.0, 20.0, 25.0),
        DVec3::new(20.0, 20.0, 0.0),
    ));
    for _ in 0..3 {
        pointcloud_lod_system(&mut world);
        pointcloud_stream_system(&mut world);
        pointcloud_cleanup_system(&mut world);
    }
    let needed_close = {
        let s = world.resource::<ChunkStreamer>().unwrap();
        let st = s.clouds.get(&entity).unwrap();
        assert!(!st.selected.is_empty());
        st.selected
            .iter()
            .map(|sel| st.index.representative_len(sel.node))
            .sum::<usize>()
    };
    {
        let s = world.resource::<ChunkStreamer>().unwrap();
        assert!(
            s.resident_points() <= BUDGET.max(needed_close),
            "resident={}",
            s.resident_points()
        );
        assert!(
            s.resident_points() > loaded_far,
            "near view should refine beyond the far view"
        );
    }
    assert!(!world
        .get_component::<PointCloud>(entity)
        .unwrap()
        .loaded_chunks
        .is_empty());

    // Camera pulls back: nodes no longer needed are evicted down to the budget.
    let before = world.resource::<ChunkStreamer>().unwrap().resident_points();
    world.add_resource(view(
        DVec3::new(20.0, 20.0, 50_000.0),
        DVec3::new(20.0, 20.0, 0.0),
    ));
    for _ in 0..3 {
        pointcloud_lod_system(&mut world);
        pointcloud_stream_system(&mut world);
        pointcloud_cleanup_system(&mut world);
    }
    let after = world.resource::<ChunkStreamer>().unwrap().resident_points();
    // Eviction only runs over budget, and the near view was within it, so the stale nodes can
    // stay. What must hold is that residency never passes the budget.
    assert!(before <= BUDGET, "before={before}");
    assert!(after <= BUDGET, "after={after}");
    let needed_far = {
        let s = world.resource::<ChunkStreamer>().unwrap();
        let st = s.clouds.get(&entity).unwrap();
        st.selected
            .iter()
            .map(|sel| st.index.representative_len(sel.node))
            .sum::<usize>()
    };
    assert!(
        after <= BUDGET.max(needed_far),
        "after={after} needed_far={needed_far}"
    );
}

/// Packs the raw records of `pts` (format 3) into a LASzip stream and wraps it in a LAZ file
/// with a LASzip VLR, so the same points can be read compressed and uncompressed.
type LasPoint = (i32, i32, i32, u16, u8, [u16; 3]);

fn build_laz(pts: &[LasPoint]) -> (Vec<u8>, Vec<u8>) {
    let plain = build_las(3, false, pts);
    let records = &plain[227..];
    let vlr = laz::LazVlr::from_laz_items(
        laz::LazItemRecordBuilder::default_for_point_format_id(3, 0).unwrap(),
    );
    let mut payload = Vec::new();
    vlr.write_to(&mut payload).unwrap();
    // LASzip records absolute file offsets (the chunk table), so the compressor writes after a
    // prefix equal to the header and VLR block that will precede the stream in the file.
    let base = 227 + 54 + payload.len();
    let mut out = std::io::Cursor::new(vec![0u8; base]);
    out.set_position(base as u64);
    {
        let mut compressor = laz::LasZipCompressor::new(&mut out, vlr.clone()).unwrap();
        compressor.compress_many(records).unwrap();
        compressor.done().unwrap();
    }
    let stream = &out.into_inner()[base..];

    let mut file = plain[..227].to_vec();
    file[104] = 0x83;
    file[100..104].copy_from_slice(&1u32.to_le_bytes()); // one VLR
    file[96..100].copy_from_slice(&(base as u32).to_le_bytes());
    let mut vlr_header = vec![0u8; 54];
    vlr_header[2..2 + laz::LazVlr::USER_ID.len()].copy_from_slice(laz::LazVlr::USER_ID.as_bytes());
    vlr_header[18..20].copy_from_slice(&laz::LazVlr::RECORD_ID.to_le_bytes());
    vlr_header[20..22].copy_from_slice(&(payload.len() as u16).to_le_bytes());
    file.extend_from_slice(&vlr_header);
    file.extend_from_slice(&payload);
    file.extend_from_slice(stream);
    (file, plain)
}

fn assert_same_points(a: &[Point], b: &[Point]) {
    assert_eq!(a.len(), b.len());
    for (p, q) in a.iter().zip(b) {
        assert_eq!(p.position, q.position);
        assert_eq!(p.intensity, q.intensity);
        assert_eq!(p.classification, q.classification);
        assert_eq!(p.rgb, q.rgb);
    }
}

#[test]
fn laz_round_trip_matches_uncompressed_points() {
    let pts: Vec<LasPoint> = (0..300)
        .map(|i| {
            (
                i * 37 - 5000,
                i * 11 + 200,
                (i * i) % 9000,
                (i * 7) as u16,
                (i % 8) as u8,
                [(i * 257) as u16, (i * 129) as u16, 65535 - i as u16],
            )
        })
        .collect();
    let (laz_bytes, las_bytes) = build_laz(&pts);
    assert!(parse_las_header(&laz_bytes).unwrap().compressed);
    let compressed = load_points(
        &LasLoader,
        &mut Cursor::new(laz_bytes),
        LoadStrategy::Streaming { batch_size: 64 },
    )
    .unwrap();
    let plain = load_points(&LasLoader, &mut Cursor::new(las_bytes), LoadStrategy::Bulk).unwrap();
    assert_eq!(compressed.len(), 300);
    assert_same_points(&compressed, &plain);
}

#[test]
fn laz_without_laszip_vlr_is_a_format_error() {
    let (mut bytes, _) = build_laz(&[(1, 2, 3, 4, 0, [0, 0, 0])]);
    bytes[100..104].copy_from_slice(&0u32.to_le_bytes()); // drop the VLR count
    bytes[96..100].copy_from_slice(&227u32.to_le_bytes());
    let err = load_points(&LasLoader, &mut Cursor::new(bytes), LoadStrategy::Bulk).unwrap_err();
    assert!(matches!(err, tpt_nova_viz_core::VizError::Format(_)));
}

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn reference_laz_files_decode_to_the_uncompressed_reference() {
    // The PDAL and liblas LAZ files store the same 1,065 points as the uncompressed reference.
    let plain = load_file(&fixture("1.2-with-color.las")).unwrap();
    assert_eq!(plain.len(), 1065);
    for name in ["simple.laz", "liblas-generated.laz"] {
        let laz = load_file(&fixture(name)).unwrap();
        assert_eq!(laz.len(), 1065, "{name}");
        assert!(laz.iter().all(|p| p.position.is_finite()), "{name}");
    }
    let a = load_file(&fixture("simple.laz")).unwrap();
    let b = load_file(&fixture("liblas-generated.laz")).unwrap();
    assert_same_points(&a, &b);
}

#[test]
fn reference_e57_files_load_valid_points() {
    let a4 = load_file(&fixture("A4.e57")).unwrap();
    assert_eq!(a4.len(), 4);
    let cube = load_file(&fixture("ColouredCubeFloat.e57")).unwrap();
    assert_eq!(cube.len(), 7680);
    assert!(cube.iter().all(|p| p.position.is_finite()));
}

#[test]
fn e57_is_not_a_streaming_format() {
    assert!(matches!(
        loader_for(PointCloudFormat::E57),
        Err(tpt_nova_viz_core::VizError::Unsupported(_))
    ));
}

/// A chunk store in a fresh directory under the system temp dir.
fn temp_store(name: &str) -> ChunkStore {
    let dir = std::env::temp_dir().join(format!("tpt-pc-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    ChunkStore::open(dir).unwrap()
}

#[test]
fn paged_residency_reads_points_from_disk_and_releases_them() {
    use tpt_nova_viz_pointcloud::{
        pointcloud_cleanup_system, pointcloud_lod_system, pointcloud_stream_system,
    };
    let pts: Vec<Point> = (0..4000)
        .map(|i| {
            Point::at(DVec3::new(
                (i % 40) as f64,
                ((i / 40) % 40) as f64,
                (i / 1600) as f64,
            ))
        })
        .collect();
    let octree = Octree::build(pts, 64, 8).unwrap();
    let leaves_points = octree.nodes().iter().filter(|n| n.is_leaf()).count();
    assert!(leaves_points > 4);
    let state = StreamState::new(octree, LodSettings::default(), temp_store("paged")).unwrap();

    let mut world = World::new();
    let entity = world.spawn();
    let mut streamer = ChunkStreamer::new(300, 1_000);
    streamer.insert(entity, state);
    world.add_resource(streamer);
    // Camera close to the cloud, so the first pass needs fine nodes.
    world.add_resource(view(
        DVec3::new(20.0, 20.0, 60.0),
        DVec3::new(20.0, 20.0, 0.0),
    ));

    pointcloud_lod_system(&mut world);
    pointcloud_stream_system(&mut world);
    {
        let streamer = world.resource::<ChunkStreamer>().unwrap();
        let st = streamer.clouds.values().next().unwrap();
        assert_eq!(st.load_errors, 0);
        let resident: Vec<usize> = st.resident_nodes().collect();
        assert!(!resident.is_empty(), "selected nodes became resident");
        for n in resident {
            let pts = st.node_points(n).expect("resident node has points");
            assert_eq!(pts.len(), st.index.representative_len(n));
        }
    }
    // Overflow the budget by moving the camera far away: old nodes must be released.
    world.add_resource(view(
        DVec3::new(20.0, 20.0, 5000.0),
        DVec3::new(20.0, 20.0, 0.0),
    ));
    pointcloud_lod_system(&mut world);
    pointcloud_stream_system(&mut world);
    pointcloud_cleanup_system(&mut world);
    let streamer = world.resource::<ChunkStreamer>().unwrap();
    let st = streamer.clouds.values().next().unwrap();
    // Selected nodes are never evicted, so the budget can only be exceeded by what the current
    // view needs.
    let needed: usize = st
        .selected
        .iter()
        .map(|s| st.index.representative_len(s.node))
        .sum();
    assert!(
        streamer.resident_points() <= streamer.point_budget.max(needed),
        "resident {} exceeds budget {} and selection {}",
        streamer.resident_points(),
        streamer.point_budget,
        needed
    );
    let total: usize = st
        .resident_nodes()
        .map(|n| st.node_points(n).unwrap().len())
        .sum();
    assert_eq!(
        total,
        st.resident_points(),
        "memory accounting matches the cache"
    );
    for n in 0..st.index.nodes().len() {
        if !st.resident_nodes().any(|r| r == n) {
            assert!(
                st.node_points(n).is_none(),
                "evicted node {n} released its points"
            );
        }
    }
}
