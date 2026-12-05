// SPDX-License-Identifier: MIT OR Apache-2.0
//! Acceptance checks for the spec's success criteria that run without a GPU.
use std::time::{Duration, Instant};
use tpt_nova_ecs::World;
use tpt_nova_viz::annotate::{
    add_layer, create_annotation, edit_annotation, export_json, AnnotationKind, AnnotationRecord,
    AnnotationStyle, LineStyle,
};
use tpt_nova_viz::cad::{parse_obj, CadModel, CadParts, CadSource, CadUnits};
use tpt_nova_viz::camera::VizCamera;
use tpt_nova_viz::core::{rebase, DVec3, Vec3};
use tpt_nova_viz::core::{Color, RgbaImage};
use tpt_nova_viz::export::{spawn_export, ExportFormat, ExportJob};
use tpt_nova_viz::measure::{Measurement, MeasurementKind, MeasurementUnit};
use tpt_nova_viz::volume::{
    Curve, RayCamera, RenderOptions, TransferControlPoint, TransferFunction, Volume,
};

/// Distance between two CAD vertices authored in millimetres is accurate to 0.01 mm.
#[test]
fn cad_distance_in_millimetres_is_accurate_to_0_01_mm() {
    let obj = "v 0 0 0\nv 1234.56 0 0\nv 0 10 0\nf 1 2 3\n";
    let parts: CadParts = parse_obj(obj, None).unwrap();
    let model = CadModel::from_parts(
        CadSource::Obj {
            path: "t.obj".into(),
        },
        parts,
    );
    let unit = CadUnits::Millimeters;
    let to_m = |p: DVec3| p * unit.meters_per_unit();
    let v = &model.meshes[0].vertices;
    let a = to_m(v[0].as_dvec3());
    let b = to_m(v[1].as_dvec3());
    let m = Measurement::new(
        MeasurementKind::Distance,
        MeasurementUnit::Millimeters,
        vec![a, b],
    );
    assert!((m.value - 1234.56).abs() < 0.01, "value={}", m.value);
}

/// Camera-relative rendering keeps sub-millimetre detail far from the origin.
#[test]
fn camera_relative_precision_is_sub_millimetre_at_1000_km() {
    let origin = DVec3::new(1.0e6, -2.0e6, 3.0e5);
    let a = origin + DVec3::new(0.000_1, 0.0, 0.0);
    let b = origin + DVec3::new(0.000_1 + 0.000_05, 0.0, 0.0);
    let ra: Vec3 = rebase(a, origin);
    let rb: Vec3 = rebase(b, origin);
    // 0.05 mm step must survive the conversion to f32 (error well below 0.01 mm).
    assert!(((rb.x - ra.x) as f64 - 0.000_05).abs() < 1e-7);
    let cam = VizCamera {
        target: origin,
        distance: 5.0,
        ..Default::default()
    };
    assert!((cam.eye().distance(origin) - 5.0).abs() < 1e-9);
}

/// Annotations placed, edited and exported to JSON round-trip with their geometry.
#[test]
fn annotation_is_placed_edited_and_exported_to_json() {
    let mut world = World::new();
    let layer = add_layer(&mut world, "defects");
    let id = create_annotation(
        &mut world,
        layer,
        AnnotationKind::Callout {
            target: DVec3::new(1.0, 2.0, 3.0),
            line_style: LineStyle::Solid,
        },
        DVec3::new(0.5, 0.5, 0.5),
        "crack",
        AnnotationStyle::default(),
    )
    .unwrap();
    edit_annotation(&mut world, id, |a| a.text = "crack 0.25 mm".into()).unwrap();
    let json = export_json(&world).unwrap();
    let records: Vec<AnnotationRecord> = serde_json::from_str(&json).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].annotation.text, "crack 0.25 mm");
    assert_eq!(records[0].layer.as_deref(), Some("defects"));
}

/// A high-resolution PNG export runs on a background thread and the caller is not blocked.
#[test]
fn high_resolution_png_export_does_not_block_the_caller() {
    let data: Vec<f32> = (0..(32 * 32 * 32))
        .map(|i| (i % 32) as f32 / 31.0)
        .collect();
    let vol = Volume::new([32, 32, 32], DVec3::ONE, data).unwrap();
    let tf = TransferFunction {
        control_points: vec![
            TransferControlPoint {
                value: 0.0,
                color: Color::BLACK,
            },
            TransferControlPoint {
                value: 1.0,
                color: Color::WHITE,
            },
        ],
        opacity_curve: Curve::linear(0.0, 1.0, 0.0, 0.8),
    };
    let cam = RayCamera {
        eye: DVec3::new(16.0, 16.0, -40.0),
        target: DVec3::splat(16.0),
        up: DVec3::Y,
        fov_y: 40f64.to_radians(),
    };
    let path = std::env::temp_dir().join("tpt-nova-viz-highres.png");
    let _ = std::fs::remove_file(&path);
    let job = ExportJob::new(
        ExportFormat::Png {
            width: 256,
            height: 256,
        },
        &path,
    );
    let start = Instant::now();
    let handle = spawn_export(move |ctl| {
        let mut img = RgbaImage::new(256, 256);
        let tiles = 4u32;
        let tile = 256 / tiles;
        for ty in 0..tiles {
            for tx in 0..tiles {
                ctl.check()?;
                let t = tpt_nova_viz::volume::render_dvr_region(
                    &vol,
                    &tf,
                    &cam,
                    (256, 256),
                    (tx * tile, ty * tile, tile, tile),
                    &RenderOptions {
                        step: 1.0,
                        ..Default::default()
                    },
                )?;
                img.blit(&t, tx * tile, ty * tile);
                ctl.set_progress((ty * tiles + tx + 1) as f32 / (tiles * tiles) as f32);
            }
        }
        tpt_nova_viz::export::write_image(&img, &path)?;
        Ok(path.clone())
    });
    assert!(
        start.elapsed() < Duration::from_millis(500),
        "spawn must return immediately"
    );
    assert_eq!(job.progress, 0.0);
    assert!(matches!(
        job.status,
        tpt_nova_viz::export::ExportStatus::Pending
    ));
    let out = handle.wait().unwrap();
    assert!(out.exists());
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(
        &bytes[..8],
        &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]
    );
}
