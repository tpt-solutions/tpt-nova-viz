#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = tpt_nova_viz_volume::load_dicom_slices(&[data.to_vec()]);
});
