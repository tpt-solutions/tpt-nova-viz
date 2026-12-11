//! Reads the committed CT slice from `samples/real/`.

use std::path::{Path, PathBuf};
use tpt_nova_viz_volume::load_dicom_slices;

fn sample(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples")
        .join(rel)
}

#[test]
fn real_ct_slice_reads_as_a_one_slice_volume() {
    let bytes = std::fs::read(sample("real/CT_small.dcm")).unwrap();
    let (volume, info) = load_dicom_slices(&[bytes]).unwrap();
    assert_eq!(info.rows, 128);
    assert_eq!(info.columns, 128);
    assert_eq!(volume.dims, [128, 128, 1]);
}
