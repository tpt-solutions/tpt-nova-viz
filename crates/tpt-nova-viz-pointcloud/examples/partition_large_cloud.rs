//! Prepares a point cloud too large for memory: the file is streamed into bucket files on disk,
//! and each bucket is built into an octree chunk store, one at a time. The viewer then streams
//! the chunks it needs.
//!
//! Usage: `cargo run -p tpt-nova-viz-pointcloud --example partition_large_cloud -- <cloud> <work-dir> [cells-per-axis]`
use std::error::Error;
use std::path::Path;
use tpt_nova_viz_pointcloud::{partition_file, LodSettings, PartitionOptions};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (input, work) = match args.as_slice() {
        [input, work, ..] => (input.as_str(), Path::new(work.as_str())),
        _ => return Err("usage: partition_large_cloud <cloud> <work-dir> [cells-per-axis]".into()),
    };
    let cells: usize = match args.get(2) {
        Some(text) => text.parse()?,
        None => 4,
    };

    let options = PartitionOptions {
        grid: [cells; 3],
        max_points_per_chunk: 4096,
        max_depth: 16,
    };
    let partition = partition_file(Path::new(input), options, &work.join("buckets"))?;
    println!(
        "{} points in {} non-empty buckets",
        partition.total_points,
        partition.buckets.len()
    );

    let mut built = 0usize;
    for state in partition.states(&work.join("chunks"), LodSettings::default()) {
        let (index, _stream) = state?;
        built += 1;
        println!("bucket {index} built");
    }
    println!(
        "{built} octrees written under {}",
        work.join("chunks").display()
    );
    Ok(())
}
