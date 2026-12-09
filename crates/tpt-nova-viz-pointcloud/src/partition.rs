// SPDX-License-Identifier: MIT OR Apache-2.0
//! Out-of-core preprocessing for inputs larger than RAM.
//!
//! [`partition_file`] reads a point file as a stream, twice: once for the bounds and count, then
//! once to scatter every point into a coarse grid of bucket files on disk. Memory use is one read
//! batch plus one open writer per non-empty bucket. [`Partition::states`] then builds one bucket
//! at a time into an octree, writes that octree to a chunk store, and yields a [`StreamState`]
//! to insert as its own point cloud entity. Only one bucket's points are in memory at once.
//!
//! A bucket must fit in memory when it is built, so choose a grid whose cells hold a manageable
//! number of points. Splitting an over-full bucket again is not implemented.
use crate::chunk_store::{decode_point, encode_point, POINT_LEN};
use crate::loader::loader_for;
use crate::{ChunkStore, LodSettings, Octree, Point, PointCloudFormat, StreamState};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use tpt_nova_viz_core::{Aabb, DVec3, VizError, VizResult};

/// Points per read batch while streaming the input.
const READ_BATCH: usize = 1 << 16;

/// How to partition and build the buckets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartitionOptions {
    /// Number of cells along x, y and z. Every component must be at least 1.
    pub grid: [usize; 3],
    /// Octree leaf capacity used when a bucket is built.
    pub max_points_per_chunk: usize,
    /// Octree depth limit used when a bucket is built.
    pub max_depth: u8,
}

/// One grid cell that holds points.
#[derive(Debug, Clone)]
pub struct Bucket {
    /// Cell index in the grid.
    pub cell: [usize; 3],
    /// World bounds of the cell. Every point of the bucket lies inside it.
    pub bounds: Aabb,
    /// Number of points in the bucket.
    pub points: usize,
    file: PathBuf,
}

/// A partitioned input: the bucket files and their metadata.
#[derive(Debug, Clone)]
pub struct Partition {
    /// Bounds of all finite points.
    pub bounds: Aabb,
    /// Non-empty buckets, in cell order.
    pub buckets: Vec<Bucket>,
    /// Finite points in the input.
    pub total_points: usize,
    options: PartitionOptions,
}

fn validate(opts: &PartitionOptions) -> VizResult<()> {
    if opts.grid.contains(&0) {
        return Err(VizError::InvalidArgument(
            "grid components must be at least 1".into(),
        ));
    }
    if opts.max_points_per_chunk == 0 {
        return Err(VizError::InvalidArgument(
            "max_points_per_chunk must be at least 1".into(),
        ));
    }
    Ok(())
}

fn cell_index(p: DVec3, lo: DVec3, size: DVec3, grid: [usize; 3]) -> [usize; 3] {
    let f = ((p - lo) / size).clamp(DVec3::ZERO, DVec3::ONE);
    let g = |v: f64, n: usize| ((v * n as f64).floor() as usize).min(n - 1);
    [g(f.x, grid[0]), g(f.y, grid[1]), g(f.z, grid[2])]
}

fn flat(cell: [usize; 3], grid: [usize; 3]) -> usize {
    cell[0] + grid[0] * (cell[1] + grid[1] * cell[2])
}

/// Partitions the point file at `path` into bucket files under `work_dir`.
///
/// The format comes from the extension. LAS, PTS and XYZ stream. LAZ is rejected (TODO M6). E57 is not supported here,
/// because its reader needs the whole file.
pub fn partition_file(
    path: &Path,
    opts: PartitionOptions,
    work_dir: &Path,
) -> VizResult<Partition> {
    validate(&opts)?;
    let format = PointCloudFormat::from_path(path).ok_or_else(|| {
        VizError::InvalidArgument(format!("unknown extension: {}", path.display()))
    })?;
    let loader = loader_for(format)?;
    fs::create_dir_all(work_dir)?;

    // Pass 1: bounds and count of finite points.
    let mut lo = DVec3::splat(f64::INFINITY);
    let mut hi = DVec3::splat(f64::NEG_INFINITY);
    let mut total = 0usize;
    let mut input = BufReader::new(File::open(path)?);
    loader.load(&mut input, READ_BATCH, &mut |chunk| {
        for p in chunk.iter().filter(|p| p.position.is_finite()) {
            lo = lo.min(p.position);
            hi = hi.max(p.position);
            total += 1;
        }
    })?;
    if total == 0 {
        return Err(VizError::Format("input has no finite points".into()));
    }
    let size = (hi - lo).max(DVec3::splat(f64::MIN_POSITIVE));
    let grid = opts.grid;
    let cells = grid[0] * grid[1] * grid[2];

    // Pass 2: scatter points into per-cell files.
    let file_of = |i: usize| work_dir.join(format!("bucket-{i:08}.raw"));
    let mut writers: Vec<Option<BufWriter<File>>> = (0..cells).map(|_| None).collect();
    let mut counts = vec![0usize; cells];
    let mut scattered = 0usize;
    let mut err: Option<VizError> = None;
    let mut input = BufReader::new(File::open(path)?);
    let mut record = Vec::with_capacity(POINT_LEN);
    loader.load(&mut input, READ_BATCH, &mut |chunk| {
        if err.is_some() {
            return;
        }
        for p in chunk.iter().filter(|p| p.position.is_finite()) {
            let i = flat(cell_index(p.position, lo, size, grid), grid);
            let result = (|| -> VizResult<()> {
                if writers[i].is_none() {
                    writers[i] = Some(BufWriter::new(File::create(file_of(i))?));
                }
                record.clear();
                encode_point(p, &mut record);
                writers[i]
                    .as_mut()
                    .expect("writer was just opened")
                    .write_all(&record)?;
                Ok(())
            })();
            if let Err(e) = result {
                err = Some(e);
                return;
            }
            counts[i] += 1;
            scattered += 1;
        }
    })?;
    if let Some(e) = err {
        return Err(e);
    }
    for w in writers.iter_mut().flatten() {
        w.flush()?;
    }
    if scattered != total {
        return Err(VizError::Format(format!(
            "input changed between passes: {total} points, then {scattered}"
        )));
    }

    let cell_size = size / DVec3::new(grid[0] as f64, grid[1] as f64, grid[2] as f64);
    let mut buckets = Vec::new();
    for (i, &n) in counts.iter().enumerate() {
        if n == 0 {
            continue;
        }
        let cell = [
            i % grid[0],
            (i / grid[0]) % grid[1],
            i / (grid[0] * grid[1]),
        ];
        let min = lo + cell_size * DVec3::new(cell[0] as f64, cell[1] as f64, cell[2] as f64);
        buckets.push(Bucket {
            cell,
            bounds: Aabb::new(min, min + cell_size),
            points: n,
            file: file_of(i),
        });
    }
    Ok(Partition {
        bounds: Aabb::new(lo, hi),
        buckets,
        total_points: total,
        options: opts,
    })
}

impl Partition {
    /// Reads one bucket's points into memory.
    pub fn read_bucket(&self, bucket: &Bucket) -> VizResult<Vec<Point>> {
        let bytes = fs::read(&bucket.file)?;
        if bytes.len() != bucket.points * POINT_LEN {
            return Err(VizError::Format(format!(
                "bucket {:?} holds {} bytes, expected {}",
                bucket.cell,
                bytes.len(),
                bucket.points * POINT_LEN
            )));
        }
        Ok(bytes
            .as_chunks::<POINT_LEN>()
            .0
            .iter()
            .map(|b| decode_point(b))
            .collect())
    }

    /// Builds each bucket in turn and yields its streaming state. Bucket `i` is written under
    /// `chunk_root/bucket-i`. Only the bucket being built is in memory.
    pub fn states(&self, chunk_root: &Path, settings: LodSettings) -> BucketStates<'_> {
        BucketStates {
            partition: self,
            next: 0,
            chunk_root: chunk_root.to_path_buf(),
            settings,
        }
    }
}

/// Iterator over bucket streaming states, built lazily. See [`Partition::states`].
pub struct BucketStates<'a> {
    partition: &'a Partition,
    next: usize,
    chunk_root: PathBuf,
    settings: LodSettings,
}

impl Iterator for BucketStates<'_> {
    /// The bucket index and its streaming state.
    type Item = VizResult<(usize, StreamState)>;

    fn next(&mut self) -> Option<Self::Item> {
        let i = self.next;
        let bucket = self.partition.buckets.get(i)?;
        self.next += 1;
        Some(self.build(i, bucket))
    }
}

impl BucketStates<'_> {
    fn build(&self, i: usize, bucket: &Bucket) -> VizResult<(usize, StreamState)> {
        let opts = self.partition.options;
        let points = self.partition.read_bucket(bucket)?;
        let octree = Octree::build(points, opts.max_points_per_chunk, opts.max_depth)?;
        let store = ChunkStore::open(self.chunk_root.join(format!("bucket-{i:08}")))?;
        let state = StreamState::new(octree, self.settings, store)?;
        Ok((i, state))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tpt-partition-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A PTS file with a 10 x 10 x 1 grid of points, 0.5 apart, plus one far outlier.
    fn write_pts(dir: &Path) -> PathBuf {
        let path = dir.join("cloud.pts");
        let mut f = File::create(&path).unwrap();
        for x in 0..40 {
            for y in 0..50 {
                writeln!(
                    f,
                    "{} {} {}",
                    x as f64 * 0.5,
                    y as f64 * 0.5,
                    (x * y) as f64 * 0.01
                )
                .unwrap();
            }
        }
        writeln!(f, "1000 -1000 5").unwrap();
        path
    }

    fn opts() -> PartitionOptions {
        PartitionOptions {
            grid: [4, 4, 1],
            max_points_per_chunk: 64,
            max_depth: 8,
        }
    }

    #[test]
    fn partition_keeps_every_point_inside_its_cell() {
        let dir = temp("cells");
        let path = write_pts(&dir);
        let part = partition_file(&path, opts(), &dir.join("work")).unwrap();
        assert_eq!(part.total_points, 40 * 50 + 1);
        let sum: usize = part.buckets.iter().map(|b| b.points).sum();
        assert_eq!(sum, part.total_points);
        for b in &part.buckets {
            let pts = part.read_bucket(b).unwrap();
            assert_eq!(pts.len(), b.points);
            for p in &pts {
                assert!(
                    b.bounds.contains(p.position),
                    "{:?} outside {:?}",
                    p.position,
                    b.bounds
                );
            }
        }
    }

    #[test]
    fn states_build_one_bucket_at_a_time_with_all_points() {
        let dir = temp("states");
        let path = write_pts(&dir);
        let part = partition_file(&path, opts(), &dir.join("work")).unwrap();
        let mut total = 0;
        for item in part.states(&dir.join("chunks"), LodSettings::default()) {
            let (i, state) = item.unwrap();
            let root = state.index.root().unwrap();
            let root_len = state.index.nodes()[root].range.len();
            assert_eq!(root_len, part.buckets[i].points);
            total += root_len;
        }
        assert_eq!(total, part.total_points);
    }

    #[test]
    fn invalid_options_and_inputs_are_rejected() {
        let dir = temp("bad");
        let path = write_pts(&dir);
        let mut bad = opts();
        bad.grid[1] = 0;
        assert!(partition_file(&path, bad, &dir.join("w")).is_err());
        let mut bad = opts();
        bad.max_points_per_chunk = 0;
        assert!(partition_file(&path, bad, &dir.join("w")).is_err());
        let empty = dir.join("empty.xyz");
        fs::write(&empty, "# nothing\n").unwrap();
        assert!(partition_file(&empty, opts(), &dir.join("w")).is_err());
        assert!(partition_file(&dir.join("x.e57"), opts(), &dir.join("w")).is_err());
    }
}
