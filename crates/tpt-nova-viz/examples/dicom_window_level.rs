// SPDX-License-Identifier: MIT OR Apache-2.0
//! DICOM window/level to PNG: stacks the DICOM sample, then writes one axial slice with a soft
//! tissue window (width 400, level 40 HU) as a PNG. Run with
//! `cargo run -p tpt-nova-viz --example dicom_window_level -- [folder] [out.png]`.
use std::path::PathBuf;
use tpt_nova_viz::core::VizResult;
use tpt_nova_viz::export::write_image;
use tpt_nova_viz::volume::{load_dicom_dir, render_slice, Axis, Volume};

/// Hounsfield range the normalised volume spans. Values outside it are clamped.
const HU_MIN: f32 = -1024.0;
const HU_MAX: f32 = 1024.0;

fn main() -> VizResult<()> {
    let mut args = std::env::args().skip(1);
    let folder = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/dicom"));
    let out = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("tpt-nova-viz-dicom-window.png"));

    let (hu, info) = load_dicom_dir(&folder)?;
    println!(
        "{} slices of {} x {} voxels, {} HU range",
        hu.dims[2],
        hu.dims[0],
        hu.dims[1],
        format_args!("{:.0}..{:.0}", hu.min_max().0, hu.min_max().1)
    );
    let _ = info;

    // The viewer works on values normalised to 0..=1, so map HU into that range and express the
    // window the same way.
    let scale = |v: f32| ((v - HU_MIN) / (HU_MAX - HU_MIN)).clamp(0.0, 1.0);
    let normalised = Volume::new(
        hu.dims,
        hu.spacing,
        hu.data.iter().map(|&v| scale(v)).collect(),
    )?;
    let window = 400.0 / (HU_MAX - HU_MIN);
    let level = scale(40.0);
    let mid = normalised.dims[2] / 2;
    let image = render_slice(&normalised, Axis::Axial, mid, window, level);
    write_image(&image, &out)?;
    println!("wrote {}", out.display());
    Ok(())
}
