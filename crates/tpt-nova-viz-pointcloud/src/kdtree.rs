// SPDX-License-Identifier: MIT OR Apache-2.0
//! k-d tree chunking: balanced median splits along the widest axis.
//!
//! Compared with the octree, each node's bounds are the tight box of its own points, so cells
//! never overlap and empty space is not culled into work. Splits are by count, so every leaf
//! holds at most `max_points_per_leaf` points and the depth grows with `log2(n / max)`.
//!
//! Nodes use the same [`OctreeNode`] layout and the same screen-error selection as the octree.
use crate::octree::{select_nodes, LodSelection, LodSettings, OctreeNode};
use crate::{ChunkId, Point};
use tpt_nova_viz_core::{Aabb, ViewParams, VizError, VizResult};

/// Balanced k-d tree over a point set.
#[derive(Debug, Clone)]
pub struct KdTree {
    nodes: Vec<OctreeNode>,
    points: Vec<Point>,
    max_points_per_leaf: usize,
}

fn coord(p: &Point, axis: usize) -> f64 {
    match axis {
        0 => p.position.x,
        1 => p.position.y,
        _ => p.position.z,
    }
}

impl KdTree {
    /// Builds a k-d tree. Non-finite points are dropped.
    pub fn build(mut points: Vec<Point>, max_points_per_leaf: usize) -> VizResult<Self> {
        if max_points_per_leaf == 0 {
            return Err(VizError::InvalidArgument(
                "max_points_per_leaf must be at least 1".into(),
            ));
        }
        points.retain(|p| p.position.is_finite());
        let mut tree = Self {
            nodes: Vec::new(),
            points: Vec::new(),
            max_points_per_leaf,
        };
        if points.is_empty() {
            return Ok(tree);
        }
        build_node(&mut points, &mut tree.nodes, 0, 0, max_points_per_leaf);
        tree.points = points;
        Ok(tree)
    }

    pub fn nodes(&self) -> &[OctreeNode] {
        &self.nodes
    }

    /// Arena of all points, grouped by node range.
    pub fn points(&self) -> &[Point] {
        &self.points
    }

    pub fn root(&self) -> Option<usize> {
        (!self.nodes.is_empty()).then_some(0)
    }

    pub fn max_points_per_leaf(&self) -> usize {
        self.max_points_per_leaf
    }

    /// All points owned by `node`.
    pub fn node_points(&self, node: usize) -> &[Point] {
        &self.points[self.nodes[node].range.clone()]
    }

    /// Frustum-culled, screen-error-driven selection of nodes to draw.
    pub fn select(&self, view: &ViewParams, settings: LodSettings) -> Vec<LodSelection> {
        select_nodes(&self.nodes, self.root(), view, settings)
    }
}

fn build_node(
    points: &mut [Point],
    nodes: &mut Vec<OctreeNode>,
    offset: usize,
    depth: u8,
    max: usize,
) -> usize {
    let bounds = Aabb::from_points(points.iter().map(|p| p.position));
    let idx = nodes.len();
    nodes.push(OctreeNode {
        id: ChunkId(idx as u64),
        bounds,
        depth,
        range: offset..offset + points.len(),
        children: Vec::new(),
    });
    if points.len() <= max {
        return idx;
    }
    let size = bounds.size();
    let axis = if size.x >= size.y && size.x >= size.z {
        0
    } else if size.y >= size.z {
        1
    } else {
        2
    };
    // `len > max >= 1`, so `len >= 2` and both halves are non-empty.
    let mid = points.len() / 2;
    points.select_nth_unstable_by(mid, |a, b| coord(a, axis).total_cmp(&coord(b, axis)));
    let (left, right) = points.split_at_mut(mid);
    let l = build_node(left, nodes, offset, depth.saturating_add(1), max);
    let r = build_node(right, nodes, offset + mid, depth.saturating_add(1), max);
    nodes[idx].children = vec![l, r];
    idx
}

#[cfg(test)]
mod tests {
    use super::*;
    use tpt_nova_viz_core::DVec3;

    /// Deterministic pseudo-random points in a cube of half-width 10.
    fn scatter(n: usize) -> Vec<Point> {
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        (0..n)
            .map(|_| {
                Point::at(DVec3::new(
                    next() * 20.0 - 10.0,
                    next() * 20.0 - 10.0,
                    next() * 20.0 - 10.0,
                ))
            })
            .collect()
    }

    #[test]
    fn transition_band_shares_weight_with_children() {
        // Same cross-fade rule as the octree: a node in the band is drawn at its weight, and
        // its descendants share only the remainder.
        let pts: Vec<Point> = (0..4000)
            .map(|i| {
                Point::at(DVec3::new(
                    (i % 64) as f64,
                    ((i / 64) % 64) as f64,
                    (i / 4096) as f64,
                ))
            })
            .collect();
        let tree = KdTree::build(pts, 16).unwrap();
        let settings = LodSettings::default();
        let view_at = |eye: DVec3| view_from(eye, DVec3::new(32.0, 32.0, 0.0));
        let (sel, band) = (0..800)
            .find_map(|k| {
                let sel = tree.select(
                    &view_at(DVec3::new(32.0, 32.0, 40.0 + k as f64 * 4.0)),
                    settings,
                );
                sel.iter()
                    .find(|s| {
                        s.detail_weight > 0.0
                            && s.detail_weight < 1.0
                            && !tree.nodes()[s.node].is_leaf()
                    })
                    .copied()
                    .map(|band| (sel.clone(), band))
            })
            .expect("no k-d node fell in the transition band");
        let remainder = 1.0 - band.detail_weight;
        let mut stack = tree.nodes()[band.node].children.clone();
        let mut drawn_below = 0;
        while let Some(c) = stack.pop() {
            if let Some(s) = sel.iter().find(|s| s.node == c) {
                drawn_below += 1;
                assert!(
                    s.detail_weight <= remainder + 1e-5,
                    "child weight {} exceeds remainder {remainder}",
                    s.detail_weight
                );
            }
            stack.extend(tree.nodes()[c].children.iter().copied());
        }
        assert!(
            drawn_below > 0,
            "no descendants of the band node were drawn"
        );
    }

    fn view_from(eye: DVec3, target: DVec3) -> ViewParams {
        let proj = tpt_nova_viz_core::compat::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e4);
        let view = tpt_nova_viz_core::compat::look_at_rh(eye, target, DVec3::Y);
        ViewParams {
            eye,
            view_proj: proj * view,
            fov_y: 60f64.to_radians(),
            viewport_height_px: 800.0,
        }
    }

    #[test]
    fn leaves_partition_all_points_and_respect_the_cap() {
        let tree = KdTree::build(scatter(1000), 16).unwrap();
        assert_eq!(tree.points().len(), 1000);
        let mut leaves: Vec<_> = tree
            .nodes()
            .iter()
            .filter(|n| n.is_leaf())
            .map(|n| n.range.clone())
            .collect();
        leaves.sort_by_key(|r| r.start);
        assert!(leaves.iter().all(|r| r.len() <= 16 && !r.is_empty()));
        assert_eq!(leaves.first().unwrap().start, 0);
        for pair in leaves.windows(2) {
            assert_eq!(pair[0].end, pair[1].start, "leaves must be contiguous");
        }
        assert_eq!(leaves.last().unwrap().end, 1000);
    }

    #[test]
    fn node_bounds_contain_their_points() {
        let tree = KdTree::build(scatter(500), 8).unwrap();
        for (i, node) in tree.nodes().iter().enumerate() {
            for p in tree.node_points(i) {
                assert!(node.bounds.contains(p.position), "node {i}");
            }
        }
    }

    #[test]
    fn selection_covers_every_point_at_any_error_budget() {
        let tree = KdTree::build(scatter(800), 10).unwrap();
        let view = view_from(DVec3::new(0.0, 0.0, 60.0), DVec3::ZERO);
        // Huge budget: the root alone is enough.
        let coarse = tree.select(
            &view,
            LodSettings {
                max_screen_error_px: 1e9,
            },
        );
        assert_eq!(coarse.len(), 1);
        assert_eq!(tree.nodes()[coarse[0].node].range.len(), 800);
        // Zero budget: only leaves, which still cover everything exactly once.
        let fine = tree.select(
            &view,
            LodSettings {
                max_screen_error_px: 0.0,
            },
        );
        let covered: usize = fine.iter().map(|s| tree.nodes()[s.node].range.len()).sum();
        assert_eq!(covered, 800);
    }

    #[test]
    fn view_facing_away_selects_nothing() {
        let tree = KdTree::build(scatter(200), 8).unwrap();
        let away = view_from(DVec3::new(0.0, 0.0, 60.0), DVec3::new(0.0, 0.0, 200.0));
        assert!(tree.select(&away, LodSettings::default()).is_empty());
    }

    #[test]
    fn empty_and_invalid_inputs() {
        assert!(KdTree::build(Vec::new(), 4).unwrap().root().is_none());
        assert!(matches!(
            KdTree::build(scatter(3), 0),
            Err(VizError::InvalidArgument(_))
        ));
        let mut pts = scatter(4);
        pts.push(Point::at(DVec3::new(f64::NAN, 0.0, 0.0)));
        assert_eq!(KdTree::build(pts, 2).unwrap().points().len(), 4);
    }
}
