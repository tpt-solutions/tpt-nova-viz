// SPDX-License-Identifier: MIT OR Apache-2.0
//! Disk-backed chunk storage for out-of-core point clouds.
//!
//! Each tree node's points are written to one file, `chunk-<id as 16 hex digits>.tptc`, so a
//! dataset that does not fit in memory can be preprocessed once and read back node by node.
//!
//! File layout (little endian): magic `TPTC`, `u32` version (1), `u64` point count, then per
//! point: three `f64` position components, `u16` intensity, `u8` classification, three `u8` RGB.
use crate::octree::{OctreeIndex, OctreeNode};
use crate::point::sort_by_hash;
use crate::{ChunkId, Point};
use std::fs;
use std::path::{Path, PathBuf};
use tpt_nova_viz_core::{DVec3, VizError, VizResult};

const MAGIC: &[u8; 4] = b"TPTC";
const VERSION: u32 = 1;
const HEADER_LEN: usize = 4 + 4 + 8;
/// Bytes per point in the chunk format: three `f64`, `u16`, `u8`, three `u8`.
pub(crate) const POINT_LEN: usize = 3 * 8 + 2 + 1 + 3;

/// Appends one point in the chunk format.
pub(crate) fn encode_point(p: &Point, out: &mut Vec<u8>) {
    out.extend_from_slice(&p.position.x.to_le_bytes());
    out.extend_from_slice(&p.position.y.to_le_bytes());
    out.extend_from_slice(&p.position.z.to_le_bytes());
    out.extend_from_slice(&p.intensity.to_le_bytes());
    out.push(p.classification);
    out.extend_from_slice(&p.rgb);
}

/// Decodes one point from exactly `POINT_LEN` bytes.
pub(crate) fn decode_point(b: &[u8]) -> Point {
    let f64_at = |at: usize| {
        let mut v = [0u8; 8];
        v.copy_from_slice(&b[at..at + 8]);
        f64::from_le_bytes(v)
    };
    Point {
        position: DVec3::new(f64_at(0), f64_at(8), f64_at(16)),
        intensity: u16::from_le_bytes([b[24], b[25]]),
        classification: b[26],
        rgb: [b[27], b[28], b[29]],
    }
}

/// Directory of chunk files, one per tree node.
#[derive(Debug, Clone)]
pub struct ChunkStore {
    dir: PathBuf,
}

impl ChunkStore {
    /// Opens (creating if needed) a chunk directory.
    pub fn open(dir: impl Into<PathBuf>) -> VizResult<Self> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, id: ChunkId) -> PathBuf {
        self.dir.join(format!("chunk-{:016x}.tptc", id.0))
    }

    pub fn contains(&self, id: ChunkId) -> bool {
        self.path(id).is_file()
    }

    /// Writes `points` as chunk `id`, replacing any previous contents.
    pub fn write(&self, id: ChunkId, points: &[Point]) -> VizResult<()> {
        let mut buf = Vec::with_capacity(HEADER_LEN + points.len() * POINT_LEN);
        buf.extend_from_slice(MAGIC);
        buf.extend_from_slice(&VERSION.to_le_bytes());
        buf.extend_from_slice(&(points.len() as u64).to_le_bytes());
        for p in points {
            encode_point(p, &mut buf);
        }
        // Write to a temporary file, then rename it into place, so a crash or a concurrent
        // reader never sees a truncated chunk.
        let path = self.path(id);
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, buf)?;
        fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// Reads chunk `id` back. Fails on missing files, bad headers, or truncated data.
    pub fn read(&self, id: ChunkId) -> VizResult<Vec<Point>> {
        self.read_strided(id, 1)
    }

    /// Reads every `stride`-th point of chunk `id`, starting with the first. Only those points
    /// are decoded, so a node that keeps one point in eight costs an eighth of the decoding.
    pub fn read_strided(&self, id: ChunkId, stride: usize) -> VizResult<Vec<Point>> {
        let stride = stride.max(1);
        let bytes = fs::read(self.path(id))?;
        if bytes.len() < HEADER_LEN || &bytes[0..4] != MAGIC {
            return Err(VizError::Format(format!(
                "chunk {:x} has a bad header",
                id.0
            )));
        }
        let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        if version != VERSION {
            return Err(VizError::Unsupported(format!("chunk version {version}")));
        }
        let mut count_bytes = [0u8; 8];
        count_bytes.copy_from_slice(&bytes[8..16]);
        let count = u64::from_le_bytes(count_bytes) as usize;
        let expected = count
            .checked_mul(POINT_LEN)
            .and_then(|n| n.checked_add(HEADER_LEN))
            .ok_or_else(|| VizError::Format("chunk point count overflows".into()))?;
        if bytes.len() != expected {
            return Err(VizError::Format(format!(
                "chunk {:x} holds {} bytes, expected {expected}",
                id.0,
                bytes.len()
            )));
        }
        Ok(bytes[HEADER_LEN..]
            .as_chunks::<POINT_LEN>()
            .0
            .iter()
            .step_by(stride)
            .map(|b| decode_point(b))
            .collect())
    }

    /// Deletes chunk `id`. Returns whether a file was removed.
    pub fn remove(&self, id: ChunkId) -> VizResult<bool> {
        match fs::remove_file(self.path(id)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    /// Writes every node of an index as its own chunk, keyed by the node's id. Returns the number
    /// of chunks written.
    ///
    /// A leaf's chunk holds all of its points. An internal node's chunk holds only its
    /// `max_points_per_chunk` points with the smallest position hash, see
    /// [`OctreeIndex::representative_len`]. Each chunk is in hash order, so a reader takes all of
    /// it and does not sort again at load time.
    /// Writes every node of a tree as its full point range, sorted by hash. Used for the k-d tree,
    /// whose nodes are drawn from all of their points.
    pub fn write_node_ranges(&self, nodes: &[OctreeNode], points: &[Point]) -> VizResult<usize> {
        let mut sorted = Vec::new();
        for node in nodes {
            sorted.clear();
            sorted.extend_from_slice(&points[node.range.clone()]);
            sort_by_hash(&mut sorted);
            self.write(node.id, &sorted)?;
        }
        Ok(nodes.len())
    }

    pub fn write_nodes(&self, index: &OctreeIndex, points: &[Point]) -> VizResult<usize> {
        let mut sorted = Vec::new();
        for (i, node) in index.nodes().iter().enumerate() {
            sorted.clear();
            sorted.extend_from_slice(&points[node.range.clone()]);
            sort_by_hash(&mut sorted);
            sorted.truncate(index.representative_len(i));
            self.write(node.id, &sorted)?;
        }
        Ok(index.nodes().len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KdTree, Octree};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tpt-nova-viz-chunks-{name}"));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn sample(n: usize) -> Vec<Point> {
        (0..n)
            .map(|i| Point {
                position: DVec3::new(i as f64 * 0.5, -(i as f64), 1e6 + i as f64),
                intensity: (i * 3) as u16,
                classification: (i % 7) as u8,
                rgb: [i as u8, 2, 3],
            })
            .collect()
    }

    #[test]
    fn round_trip_preserves_every_field() {
        let store = ChunkStore::open(temp_dir("round-trip")).unwrap();
        let pts = sample(257);
        store.write(ChunkId(9), &pts).unwrap();
        assert!(store.contains(ChunkId(9)));
        assert_eq!(store.read(ChunkId(9)).unwrap(), pts);
    }

    #[test]
    fn a_rewrite_replaces_the_chunk_and_leaves_no_temp_file() {
        let dir = temp_dir("atomic");
        let store = ChunkStore::open(dir.clone()).unwrap();
        store.write(ChunkId(3), &sample(10)).unwrap();
        let second = sample(20);
        store.write(ChunkId(3), &second).unwrap();
        assert_eq!(store.read(ChunkId(3)).unwrap(), second);
        let leftovers: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {leftovers:?}"
        );
    }

    #[test]
    fn octree_nodes_round_trip_through_the_store() {
        let store = ChunkStore::open(temp_dir("octree")).unwrap();
        let tree = Octree::build(sample(300), 32, 8).unwrap();
        let (index, points) = tree.clone().into_parts();
        let written = store.write_nodes(&index, &points).unwrap();
        assert_eq!(written, index.nodes().len());
        for (i, node) in index.nodes().iter().enumerate() {
            // Stored in hash order: a leaf keeps all its points, an internal node its
            // `representative_len` points with the smallest hashes.
            let mut expected = tree.node_points(i).to_vec();
            sort_by_hash(&mut expected);
            expected.truncate(index.representative_len(i));
            assert_eq!(store.read(node.id).unwrap(), expected);
        }
    }

    #[test]
    fn kd_nodes_round_trip_through_the_store() {
        let store = ChunkStore::open(temp_dir("kdtree")).unwrap();
        let tree = KdTree::build(sample(100), 8).unwrap();
        store
            .write_node_ranges(tree.nodes(), tree.points())
            .unwrap();
        let root = tree.nodes()[0].id;
        assert_eq!(store.read(root).unwrap().len(), 100);
    }

    #[test]
    fn remove_reports_whether_a_chunk_existed() {
        let store = ChunkStore::open(temp_dir("remove")).unwrap();
        store.write(ChunkId(1), &sample(2)).unwrap();
        assert!(store.remove(ChunkId(1)).unwrap());
        assert!(!store.remove(ChunkId(1)).unwrap());
        assert!(store.read(ChunkId(1)).is_err());
    }

    #[test]
    fn corrupt_and_truncated_chunks_are_rejected() {
        let store = ChunkStore::open(temp_dir("corrupt")).unwrap();
        store.write(ChunkId(5), &sample(4)).unwrap();
        let path = store.path(ChunkId(5));

        let mut bytes = fs::read(&path).unwrap();
        bytes[0] = b'X';
        fs::write(&path, &bytes).unwrap();
        assert!(matches!(store.read(ChunkId(5)), Err(VizError::Format(_))));

        store.write(ChunkId(5), &sample(4)).unwrap();
        let bytes = fs::read(&path).unwrap();
        fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
        assert!(matches!(store.read(ChunkId(5)), Err(VizError::Format(_))));
    }
}

#[cfg(test)]
mod strided_tests {
    use super::*;
    use tpt_nova_viz_core::DVec3;

    #[test]
    fn strided_read_is_every_nth_point_of_the_full_read() {
        let dir = std::env::temp_dir().join(format!("tpt-strided-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = ChunkStore::open(dir.clone()).unwrap();
        let points: Vec<Point> = (0..101)
            .map(|i| Point::at(DVec3::new(f64::from(i), 0.5, -1.0)))
            .collect();
        store.write(ChunkId(7), &points).unwrap();
        let full = store.read(ChunkId(7)).unwrap();
        assert_eq!(full, points);
        for stride in [1, 2, 8, 101, 500] {
            let strided = store.read_strided(ChunkId(7), stride).unwrap();
            let expected: Vec<Point> = full.iter().copied().step_by(stride).collect();
            assert_eq!(strided, expected, "stride {stride}");
        }
        // A stride of zero is treated as one, not as an error.
        assert_eq!(store.read_strided(ChunkId(7), 0).unwrap(), full);
        let _ = fs::remove_dir_all(&dir);
    }
}
