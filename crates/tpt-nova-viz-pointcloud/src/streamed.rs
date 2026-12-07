// SPDX-License-Identifier: MIT OR Apache-2.0
//! Out-of-core octree build.
//!
//! [`OctreeBuilder`] takes points in batches and spills them to one file. [`OctreeBuilder::finish`]
//! then builds the octree by splitting spill files: each node's points are scattered into one
//! file per octant, and each child is built and finished before the next one starts. Only one
//! path of the tree is open at a time, so memory is set by the chunk capacity, not by the number
//! of points.
//!
//! A node's chunk is built from its children's chunks. A leaf keeps all of its points; an internal
//! node keeps its `max_points_per_chunk` points with the smallest position hash. A parent's
//! smallest `cap` hashes all lie among its children's smallest `cap`, so the parent is computed
//! from those without the full subtree. The result is the same as [`crate::Octree::build`] with
//! the same points, down to the node ranges and chunk contents.
//!
//! The one exception is a leaf at the depth limit, which holds every point that stays in its cell.
//! Those points must fit in memory when the leaf is written.
use crate::chunk_store::{decode_point, POINT_LEN};
use crate::loader::loader_for;
use crate::octree::{octant_of, OctreeIndex, OctreeNode};
use crate::point::sort_by_hash;
use crate::{ChunkId, ChunkStore, Point, PointCloudFormat};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use tpt_nova_viz_core::{Aabb, DVec3, VizError, VizResult};

/// Points per read or write batch.
const BATCH: usize = 1 << 16;

/// Collects points in batches and builds an octree from them out of core.
///
/// The spill directory is created by [`OctreeBuilder::new`] and removed when the builder is
/// dropped, whether or not [`OctreeBuilder::finish`] ran.
pub struct OctreeBuilder {
    dir: PathBuf,
    spill: Option<BufWriter<File>>,
    spill_path: PathBuf,
    count: usize,
    bounds: Aabb,
    cap: usize,
    max_depth: u8,
}

impl OctreeBuilder {
    /// Starts a build that spills to `dir`. `dir` is created, and removed when the builder is done.
    pub fn new(
        dir: impl Into<PathBuf>,
        max_points_per_chunk: usize,
        max_depth: u8,
    ) -> VizResult<Self> {
        if max_points_per_chunk == 0 {
            return Err(VizError::InvalidArgument(
                "max_points_per_chunk must be at least 1".into(),
            ));
        }
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        let spill_path = dir.join("points.bin");
        let spill = BufWriter::new(File::create(&spill_path)?);
        Ok(Self {
            dir,
            spill: Some(spill),
            spill_path,
            count: 0,
            bounds: Aabb::EMPTY,
            cap: max_points_per_chunk,
            max_depth,
        })
    }

    /// Adds a batch of points. Non-finite positions are dropped, as in `Octree::build`.
    pub fn push(&mut self, batch: &[Point]) -> VizResult<()> {
        let mut buf = Vec::with_capacity(batch.len() * POINT_LEN);
        for p in batch.iter().filter(|p| p.position.is_finite()) {
            crate::chunk_store::encode_point(p, &mut buf);
            self.bounds.include(p.position);
            self.count += 1;
        }
        match self.spill.as_mut() {
            Some(spill) => spill.write_all(&buf)?,
            None => {
                return Err(VizError::InvalidArgument(
                    "the octree builder is already finished".into(),
                ))
            }
        }
        Ok(())
    }

    /// Builds the octree and writes its chunks to `store`. Returns the node hierarchy, which with
    /// the chunks is what [`crate::StreamState::from_index`] needs.
    pub fn finish(mut self, store: &ChunkStore) -> VizResult<OctreeIndex> {
        if let Some(mut spill) = self.spill.take() {
            spill.flush()?;
        }
        if self.count == 0 {
            return Ok(OctreeIndex::from_parts(Vec::new(), self.cap));
        }
        // The same root cube as `Octree::build`, so both builds split the same way.
        let tight = self.bounds;
        let half = (tight.size().max_element() * 0.5).max(0.5);
        let c = tight.center();
        let root = Aabb::new(c - DVec3::splat(half), c + DVec3::splat(half));
        let mut build = Build {
            dir: &self.dir,
            store,
            cap: self.cap,
            max_depth: self.max_depth,
            nodes: Vec::new(),
            cursor: 0,
            next_file: 0,
        };
        build.node(&self.spill_path, self.count, root, 0)?;
        Ok(OctreeIndex::from_parts(build.nodes, self.cap))
    }
}

impl Drop for OctreeBuilder {
    fn drop(&mut self) {
        // Close the spill file first: Windows will not remove a directory with an open file.
        self.spill.take();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Build state shared by the recursion.
struct Build<'a> {
    dir: &'a Path,
    store: &'a ChunkStore,
    cap: usize,
    max_depth: u8,
    nodes: Vec<OctreeNode>,
    /// Next point position in the virtual arena: the order leaves are visited in.
    cursor: usize,
    next_file: u64,
}

impl Build<'_> {
    /// Builds the subtree whose `n` points are in `file`, inside `bounds`. Returns the points the
    /// subtree offers its parent: its `cap` smallest hashes, in hash order. Node ids are assigned
    /// in the same pre-order as `Octree::build`.
    fn node(&mut self, file: &Path, n: usize, bounds: Aabb, depth: u8) -> VizResult<Vec<Point>> {
        let id = self.nodes.len();
        let start = self.cursor;
        self.nodes.push(OctreeNode {
            id: ChunkId(id as u64),
            bounds,
            depth,
            range: start..start + n,
            children: Vec::new(),
        });

        if n <= self.cap || depth >= self.max_depth {
            // A leaf keeps all its points. At the depth limit this can be more than `cap`, and
            // then all of them are in memory here.
            let mut pts = read_points(file)?;
            fs::remove_file(file)?;
            sort_by_hash(&mut pts);
            self.store.write(ChunkId(id as u64), &pts)?;
            self.cursor += n;
            pts.truncate(self.cap);
            return Ok(pts);
        }

        let parts = self.partition(file, n, &bounds)?;
        fs::remove_file(file)?;
        let mut kept: Vec<Point> = Vec::new();
        for (oct, count, path) in parts {
            let child_id = self.nodes.len();
            let child = self.node(&path, count, bounds.octant(oct), depth + 1)?;
            self.nodes[id].children.push(child_id);
            kept.extend(child);
            keep_smallest(&mut kept, self.cap);
        }
        debug_assert_eq!(kept.len(), n.min(self.cap));
        self.store.write(ChunkId(id as u64), &kept)?;
        Ok(kept)
    }

    /// Scatters the points of `file` into one file per octant of `bounds`. Returns the non-empty
    /// octants in order, with their point counts.
    fn partition(
        &mut self,
        file: &Path,
        n: usize,
        bounds: &Aabb,
    ) -> VizResult<Vec<(usize, usize, PathBuf)>> {
        let center = bounds.center();
        let mut writers: [Option<(BufWriter<File>, PathBuf)>; 8] = Default::default();
        let mut counts = [0usize; 8];
        let mut input = BufReader::new(File::open(file)?);
        let mut bytes = vec![0u8; BATCH * POINT_LEN];
        let mut left = n;
        while left > 0 {
            let take = left.min(BATCH) * POINT_LEN;
            input.read_exact(&mut bytes[..take])?;
            for rec in bytes[..take].as_chunks::<POINT_LEN>().0 {
                let oct = octant_of(decode_point(rec).position, center);
                counts[oct] += 1;
                if writers[oct].is_none() {
                    let path = self.next_path();
                    writers[oct] = Some((BufWriter::new(File::create(&path)?), path));
                }
                if let Some((w, _)) = writers[oct].as_mut() {
                    // Records are the same bytes in the spill file and the chunk format.
                    w.write_all(rec)?;
                }
            }
            left -= take / POINT_LEN;
        }
        let mut parts = Vec::new();
        for (oct, slot) in writers.into_iter().enumerate() {
            if let Some((mut w, path)) = slot {
                w.flush()?;
                parts.push((oct, counts[oct], path));
            }
        }
        Ok(parts)
    }

    fn next_path(&mut self) -> PathBuf {
        self.next_file += 1;
        self.dir.join(format!("part-{:016x}.bin", self.next_file))
    }
}

/// Sorts `points` by hash and keeps the first `cap`.
fn keep_smallest(points: &mut Vec<Point>, cap: usize) {
    sort_by_hash(points);
    points.truncate(cap);
}

fn read_points(path: &Path) -> VizResult<Vec<Point>> {
    let bytes = fs::read(path)?;
    if bytes.len() % POINT_LEN != 0 {
        return Err(VizError::Format(format!(
            "spill file {} is not a whole number of points",
            path.display()
        )));
    }
    Ok(bytes
        .as_chunks::<POINT_LEN>()
        .0
        .iter()
        .map(|b| decode_point(b))
        .collect())
}

/// Builds the octree of a point file out of core, reading the file once as a stream. The format
/// comes from the extension, as in [`crate::load_file`]. `work_dir` holds the spill files and is
/// removed afterwards. E57 is not supported here, since its reader needs the whole file.
pub fn build_octree_from_file(
    path: &Path,
    store: &ChunkStore,
    max_points_per_chunk: usize,
    max_depth: u8,
    work_dir: &Path,
) -> VizResult<OctreeIndex> {
    let format = PointCloudFormat::from_path(path).ok_or_else(|| {
        VizError::InvalidArgument(format!("unknown point cloud extension: {}", path.display()))
    })?;
    let loader = loader_for(format)?;
    let mut builder = OctreeBuilder::new(work_dir, max_points_per_chunk, max_depth)?;
    let mut input = BufReader::new(File::open(path)?);
    let mut failure = None;
    loader.load(&mut input, BATCH, &mut |batch| {
        if failure.is_none() {
            if let Err(e) = builder.push(batch) {
                failure = Some(e);
            }
        }
    })?;
    if let Some(e) = failure {
        return Err(e);
    }
    builder.finish(store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Octree;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tpt-nova-viz-streamed-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    /// Deterministic points in a 100-unit cube.
    fn scatter(n: usize, seed: u64) -> Vec<Point> {
        let mut state = seed;
        let mut rand = move || {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            (z >> 11) as f64 / (1u64 << 53) as f64
        };
        (0..n)
            .map(|i| Point {
                position: DVec3::new(
                    rand() * 100.0 - 50.0,
                    rand() * 100.0 - 50.0,
                    rand() * 100.0 - 50.0,
                ),
                intensity: i as u16,
                classification: 0,
                rgb: [0; 3],
            })
            .collect()
    }

    /// Asserts that two builds have the same nodes, and the same chunk for every node.
    fn assert_same_tree(
        a: &OctreeIndex,
        store_a: &ChunkStore,
        b: &OctreeIndex,
        store_b: &ChunkStore,
    ) {
        assert_eq!(a.nodes().len(), b.nodes().len(), "node count");
        for (x, y) in a.nodes().iter().zip(b.nodes()) {
            assert_eq!(x.id.0, y.id.0);
            assert_eq!(x.depth, y.depth);
            assert_eq!(x.range, y.range, "range of node {}", x.id.0);
            assert_eq!(x.children, y.children, "children of node {}", x.id.0);
            assert_eq!(x.bounds.min, y.bounds.min);
            assert_eq!(x.bounds.max, y.bounds.max);
        }
        for node in a.nodes() {
            assert_eq!(
                store_a.read(node.id).unwrap(),
                store_b.read(node.id).unwrap(),
                "chunk {}",
                node.id.0
            );
        }
    }

    #[test]
    fn streamed_build_matches_the_in_memory_build() {
        let pts = scatter(3000, 7);
        let (mem_index, mem_points) = Octree::build(pts.clone(), 16, 8).unwrap().into_parts();
        let mem_store = ChunkStore::open(temp_dir("mem")).unwrap();
        mem_store.write_nodes(&mem_index, &mem_points).unwrap();

        let stream_store = ChunkStore::open(temp_dir("stream")).unwrap();
        let mut builder = OctreeBuilder::new(temp_dir("stream-work"), 16, 8).unwrap();
        for batch in pts.chunks(500) {
            builder.push(batch).unwrap();
        }
        let index = builder.finish(&stream_store).unwrap();

        assert_same_tree(&index, &stream_store, &mem_index, &mem_store);
    }

    #[test]
    fn internal_chunks_are_capped_and_leaves_hold_every_point() {
        let pts = scatter(3000, 11);
        let store = ChunkStore::open(temp_dir("capped")).unwrap();
        let mut builder = OctreeBuilder::new(temp_dir("capped-work"), 16, 8).unwrap();
        builder.push(&pts).unwrap();
        let index = builder.finish(&store).unwrap();

        let leaf_points: usize = index
            .nodes()
            .iter()
            .filter(|n| n.is_leaf())
            .map(|n| n.range.len())
            .sum();
        assert_eq!(leaf_points, 3000);
        for (i, node) in index.nodes().iter().enumerate() {
            let stored = store.read(node.id).unwrap().len();
            assert_eq!(stored, index.representative_len(i));
            if !node.is_leaf() {
                assert!(stored <= 16, "internal node {i} stores {stored} points");
            }
        }
        // The root is the case that used to hold every point.
        assert_eq!(store.read(index.nodes()[0].id).unwrap().len(), 16);
    }

    #[test]
    fn points_stuck_at_the_depth_limit_stay_in_one_leaf() {
        let store = ChunkStore::open(temp_dir("depth")).unwrap();
        let mut builder = OctreeBuilder::new(temp_dir("depth-work"), 8, 3).unwrap();
        builder
            .push(&vec![Point::at(DVec3::new(1.0, 2.0, 3.0)); 50])
            .unwrap();
        let index = builder.finish(&store).unwrap();

        // Every point has the same position, so each level has one child, down to the limit.
        assert_eq!(index.nodes().len(), 4);
        let leaf = index.nodes().last().unwrap();
        assert!(leaf.is_leaf());
        assert_eq!(store.read(leaf.id).unwrap().len(), 50);
        assert_eq!(store.read(index.nodes()[0].id).unwrap().len(), 8);
    }

    #[test]
    fn non_finite_positions_are_dropped() {
        let store = ChunkStore::open(temp_dir("nonfinite")).unwrap();
        let mut builder = OctreeBuilder::new(temp_dir("nonfinite-work"), 8, 8).unwrap();
        builder
            .push(&[
                Point::at(DVec3::new(0.0, 0.0, 0.0)),
                Point::at(DVec3::new(f64::NAN, 0.0, 0.0)),
                Point::at(DVec3::new(0.0, f64::INFINITY, 0.0)),
            ])
            .unwrap();
        let index = builder.finish(&store).unwrap();
        let total: usize = index
            .nodes()
            .iter()
            .filter(|n| n.is_leaf())
            .map(|n| n.range.len())
            .sum();
        assert_eq!(total, 1);
    }

    #[test]
    fn empty_input_gives_an_empty_index() {
        let store = ChunkStore::open(temp_dir("empty")).unwrap();
        let builder = OctreeBuilder::new(temp_dir("empty-work"), 8, 8).unwrap();
        let index = builder.finish(&store).unwrap();
        assert!(index.root().is_none());
    }

    #[test]
    fn a_file_builds_the_same_tree_as_loading_it_in_memory() {
        let pts = scatter(1500, 3);
        let path = std::env::temp_dir().join(format!(
            "tpt-nova-viz-streamed-file-{}.xyz",
            std::process::id()
        ));
        let text: String = pts
            .iter()
            .map(|p| format!("{} {} {}\n", p.position.x, p.position.y, p.position.z))
            .collect();
        fs::write(&path, text).unwrap();

        let loaded = crate::load_file(&path).unwrap();
        let (mem_index, mem_points) = Octree::build(loaded, 16, 8).unwrap().into_parts();
        let mem_store = ChunkStore::open(temp_dir("file-mem")).unwrap();
        mem_store.write_nodes(&mem_index, &mem_points).unwrap();

        let stream_store = ChunkStore::open(temp_dir("file-stream")).unwrap();
        let index =
            build_octree_from_file(&path, &stream_store, 16, 8, &temp_dir("file-work")).unwrap();
        fs::remove_file(&path).ok();

        assert_same_tree(&index, &stream_store, &mem_index, &mem_store);
    }
}
