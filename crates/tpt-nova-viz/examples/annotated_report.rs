// SPDX-License-Identifier: MIT OR Apache-2.0
//! Measurement report as PDF: a rendered view, the measurements with undo applied, a dimension
//! line, and an annotation. Written with the in-house PDF writer. Run with
//! `cargo run -p tpt-nova-viz --example annotated_report -- [out.pdf]`.
use std::path::PathBuf;
use tpt_nova_ecs::World;
use tpt_nova_viz::annotate::{
    add_layer, create_annotation, AnnotationKind, AnnotationStyle, LineStyle,
};
use tpt_nova_viz::core::{Color, DVec3};
use tpt_nova_viz::export::{write_pdf, PdfImage, PdfLine, PdfPage, PdfText};
use tpt_nova_viz::measure::{Measurement, MeasurementHistory, MeasurementKind, MeasurementUnit};
use tpt_nova_viz::volume::{load_volume, render_slice, source_for_path, Axis};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("tpt-nova-viz-report.pdf"));

    // Two measurements, then one is undone, so the report lists only the first.
    let mut history = MeasurementHistory::default();
    let mut span = Measurement::new(
        MeasurementKind::Distance,
        MeasurementUnit::Millimeters,
        vec![DVec3::ZERO, DVec3::new(0.120, 0.0, 0.0)],
    );
    span.label = "base span".into();
    span.recalculate()?;
    history.push(&span);
    let mut height = Measurement::new(
        MeasurementKind::Distance,
        MeasurementUnit::Millimeters,
        vec![DVec3::ZERO, DVec3::new(0.0, 0.0, 0.068)],
    );
    height.label = "height".into();
    height.recalculate()?;
    history.push(&height);
    history.undo();

    // A4 page in points, with a title, the dimension line for the span, and the history.
    let (w, h) = (595.0f32, 842.0f32);
    let mut texts = vec![
        PdfText {
            at: [50.0, h - 60.0],
            size: 18.0,
            text: "Measurement report: L-bracket".into(),
        },
        PdfText {
            at: [50.0, h - 80.0],
            size: 10.0,
            text: "Units: millimetres. Source: bracket.obj".into(),
        },
    ];
    let mut y = h - 120.0;
    for entry in &history.entries {
        let value = entry
            .value
            .map(|v| format!("{v:.2} {:?}", entry.unit))
            .unwrap_or_else(|| "invalid".into());
        texts.push(PdfText {
            at: [50.0, y],
            size: 11.0,
            text: format!("{}: {value}", entry.label),
        });
        y -= 18.0;
    }
    texts.push(PdfText {
        at: [50.0, y - 10.0],
        size: 9.0,
        text: "Undone measurements are left out of the report.".into(),
    });

    // An annotation on the span's far end. It is created in the annotate crate and its text is
    // repeated in the report, since the PDF writer does not read annotation layers.
    let mut world = World::new();
    let layer = add_layer(&mut world, "review");
    let note = "Checked against drawing rev B";
    create_annotation(
        &mut world,
        layer,
        AnnotationKind::Callout {
            target: DVec3::new(0.120, 0.0, 0.0),
            line_style: LineStyle::Dashed,
        },
        DVec3::new(0.060, 0.0, 0.0),
        note,
        AnnotationStyle {
            color: Color::rgb(1.0, 0.2, 0.2),
            ..Default::default()
        },
    )
    .expect("the review layer is unlocked");
    texts.push(PdfText {
        at: [50.0, y - 30.0],
        size: 10.0,
        text: format!("Annotation (review): {note}"),
    });

    // A dimension line for the 120 mm span, drawn to scale at 2 pt per mm.
    let scale = 2.0f32;
    let (x0, y0) = (50.0, 200.0);
    let lines = vec![
        PdfLine {
            from: [x0, y0],
            to: [x0 + 120.0 * scale, y0],
            width: 1.0,
            rgb: [0.1, 0.3, 0.8],
        },
        PdfLine {
            from: [x0, y0 - 6.0],
            to: [x0, y0 + 6.0],
            width: 1.0,
            rgb: [0.1, 0.3, 0.8],
        },
        PdfLine {
            from: [x0 + 120.0 * scale, y0 - 6.0],
            to: [x0 + 120.0 * scale, y0 + 6.0],
            width: 1.0,
            rgb: [0.1, 0.3, 0.8],
        },
    ];
    texts.push(PdfText {
        at: [x0, y0 + 10.0],
        size: 10.0,
        text: "120 mm".into(),
    });

    // The rendered view: the middle axial slice of the ball sample, 200 pt square.
    let ball = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/ball.nrrd");
    let volume = load_volume(&source_for_path(&ball).ok_or("ball.nrrd is not a volume")?)?;
    let (lo, hi) = volume.min_max();
    let normalised = tpt_nova_viz::volume::Volume::new(
        volume.dims,
        volume.spacing,
        volume.data.iter().map(|v| (v - lo) / (hi - lo)).collect(),
    )?;
    let slice = render_slice(&normalised, Axis::Axial, normalised.dims[2] / 2, 1.0, 0.5);
    let view = PdfImage::from_rgba([330.0, 480.0], [200.0, 200.0], &slice);
    texts.push(PdfText {
        at: [330.0, 690.0],
        size: 10.0,
        text: "Rendered view: ball sample, middle axial slice".into(),
    });

    let page = PdfPage {
        width: w,
        height: h,
        lines,
        texts,
        images: vec![view],
    };
    std::fs::write(&out, write_pdf(&page))?;
    println!("wrote {}", out.display());
    Ok(())
}
