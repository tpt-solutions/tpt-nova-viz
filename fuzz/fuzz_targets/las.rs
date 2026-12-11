#![no_main]
use libfuzzer_sys::fuzz_target;

use std::io::Cursor;
use tpt_nova_viz_pointcloud::{load_points, LasLoader, LoadStrategy};

fuzz_target!(|data: &[u8]| {
    let _ = load_points(&LasLoader, &mut Cursor::new(data), LoadStrategy::Bulk);
});
