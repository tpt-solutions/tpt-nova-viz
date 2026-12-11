#![no_main]
use libfuzzer_sys::fuzz_target;

use std::io::Cursor;
use tpt_nova_viz_pointcloud::{load_points, AsciiLoader, LoadStrategy, PointCloudFormat};

fuzz_target!(|data: &[u8]| {
    let loader = AsciiLoader { format: PointCloudFormat::Pts };
    let _ = load_points(&loader, &mut Cursor::new(data), LoadStrategy::Bulk);
});
