// SPDX-License-Identifier: MIT OR Apache-2.0
//! Octree chunking and screen-space-error level-of-detail selection.
//!
//! Points are reordered so that every node owns a contiguous range of the arena.
//! Internal nodes render a decimated *representative* of their range; leaves render
//! all of their points. A node is drawn once its projected size drops below the
//! configured pixel error; otherwise its children are visited.
use crate::{ChunkId, Point};
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::ops::Range;
use tpt_nova_viz_core::{Aabb, DVec3, ViewParams, VizResult};

/// One octree cell.
#[derive(Debug, Clone)]
pub struct OctreeNode {
    pub id: ChunkId,
    pub bounds: Aabb,
    pub depth: u8,
    /// Points of this subtree, as indices into the octree arena.
    pub range: Range<usize>,
    pub children: Vec<usize>,
}

impl OctreeNode {
    pub fn is_leaf(&self) -> bool {
        self.children.is_empty()
    }
}

/// LOD parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LodSettings {
    /// A node is drawn once its projected size is at most this many pixels.
    pub max_screen_error_px: f64,
}

impl Default for LodSettings {
    fn default() -> Self {
        Self {
            max_screen_error_px: 2.0,
        }
    }
}

/// A node chosen for drawing this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LodSelection {
    pub node: usize,
    /// Projected size of the node in pixels (infinite when the eye is inside it).
    pub screen_error_px: f64,
    /// Detail weight in `0..=1`; see `detail_weight`.
    pub detail_weight: f32,
}

/// Spatial index over a point set.
#[derive(Debug, Clone)]
pub struct Octree {
    nodes: Vec<OctreeNode>,
    points: Vec<Point>,
    max_points_per_chunk: usize,
}

fn octant_of(p: DVec3, center: DVec3) -> usize {
    (p.x >= center.x) as usize
        | ((p.y >= center.y) as usize) << 1
        | ((p.z >= center.z) as usize) << 2
}

impl Octree {
    /// Builds an octree. Non-finite points are dropped. Nodes split while they hold more
    /// than `max_points_per_chunk` points and are shallower than `max_depth`.
    pub fn build(
        mut points: Vec<Point>,
        max_points_per_chunk: usize,
        max_depth: u8,
    ) -> VizResult<Self> {
        if max_points_per_chunk == 0 {
            return Err(tpt_nova_viz_core::VizError::InvalidArgument(
                "max_points_per_chunk must be at least 1".into(),
            ));
        }
        points.retain(|p| p.position.is_finite());
        let mut octree = Self {
            nodes: Vec::new(),
            points: Vec::new(),
            max_points_per_chunk,
        };
        if points.is_empty() {
            return Ok(octree);
        }
        let tight = Aabb::from_points(points.iter().map(|p| p.position));
        let half = (tight.size().max_element() * 0.5).max(0.5);
        let c = tight.center();
        let root = Aabb::new(c - DVec3::splat(half), c + DVec3::splat(half));
        let n = points.len();
        build_node(
            &mut points,
            &mut octree.nodes,
            root,
            0,
            0,
            max_points_per_chunk,
            max_depth,
        );
        octree.points = points;
        debug_assert_eq!(octree.points.len(), n);
        Ok(octree)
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

    pub fn max_points_per_chunk(&self) -> usize {
        self.max_points_per_chunk
    }

    /// All points owned by `node`.
    pub fn node_points(&self, node: usize) -> &[Point] {
        &self.points[self.nodes[node].range.clone()]
    }

    /// The points drawn for `node`: all of them for leaves, otherwise an evenly strided
    /// subset of at most `max_points_per_chunk` points.
    pub fn representative(&self, node: usize) -> impl Iterator<Item = &Point> + '_ {
        let pts = self.node_points(node);
        let stride = pts.len().div_ceil(self.max_points_per_chunk).max(1);
        let stride = if self.nodes[node].is_leaf() {
            1
        } else {
            stride
        };
        pts.iter().step_by(stride)
    }

    /// Number of points [`Octree::representative`] yields for `node`.
    pub fn representative_len(&self, node: usize) -> usize {
        representative_len(&self.nodes[node], self.max_points_per_chunk)
    }

    /// Frustum-culled, screen-error-driven selection of nodes to draw.
    pub fn select(&self, view: &ViewParams, settings: LodSettings) -> Vec<LodSelection> {
        select_nodes(&self.nodes, self.root(), view, settings)
    }

    /// Splits the tree into its node hierarchy and the point arena. The hierarchy alone is
    /// enough for selection; the points can be written to a chunk store and released.
    pub fn into_parts(self) -> (OctreeIndex, Vec<Point>) {
        (
            OctreeIndex {
                nodes: self.nodes,
                max_points_per_chunk: self.max_points_per_chunk,
            },
            self.points,
        )
    }
}

fn representative_len(node: &OctreeNode, cap: usize) -> usize {
    let n = node.range.len();
    if node.is_leaf() {
        n
    } else {
        n.div_ceil(n.div_ceil(cap).max(1))
    }
}

/// The node hierarchy of an octree, without its points.
pub struct OctreeIndex {
    nodes: Vec<OctreeNode>,
    max_points_per_chunk: usize,
}

impl OctreeIndex {
    pub fn nodes(&self) -> &[OctreeNode] {
        &self.nodes
    }

    pub fn root(&self) -> Option<usize> {
        (!self.nodes.is_empty()).then_some(0)
    }

    pub fn max_points_per_chunk(&self) -> usize {
        self.max_points_per_chunk
    }

    /// Number of points drawn for `node`, as [`Octree::representative_len`].
    pub fn representative_len(&self, node: usize) -> usize {
        representative_len(&self.nodes[node], self.max_points_per_chunk)
    }

    /// Reduces the full point range of `node` to the points drawn for it, using the same
    /// stride as [`Octree::representative`].
    pub fn representative_of(&self, node: usize, points: Vec<Point>) -> Vec<Point> {
        points
            .into_iter()
            .step_by(self.representative_stride(node))
            .collect()
    }

    /// Step between the points drawn for `node` in its stored order: 1 for a leaf, and otherwise
    /// the number of points divided into at most `max_points_per_chunk` strides.
    pub fn representative_stride(&self, node: usize) -> usize {
        let n = &self.nodes[node];
        if n.is_leaf() {
            1
        } else {
            n.range.len().div_ceil(self.max_points_per_chunk).max(1)
        }
    }

    pub fn select(&self, view: &ViewParams, settings: LodSettings) -> Vec<LodSelection> {
        select_nodes(&self.nodes, self.root(), view, settings)
    }

    /// Like [`OctreeIndex::select`], but refines only while the points the selection needs stay
    /// within `budget`. Each node costs its [`OctreeIndex::representative_len`], which is what
    /// the streamer makes resident. Nodes are refined largest screen error first, so the budget
    /// goes to what is nearest and largest on screen. A node that would overrun the budget is
    /// drawn as it is. The selected nodes partition the visible points, and every
    /// `detail_weight` is 1, because the budget replaces the cross-fade.
    pub fn select_within_budget(
        &self,
        view: &ViewParams,
        settings: LodSettings,
        budget: usize,
    ) -> Vec<LodSelection> {
        select_within_budget(
            &self.nodes,
            self.root(),
            view,
            settings,
            budget,
            self.max_points_per_chunk,
        )
    }
}

/// Screen-error LOD selection over any hierarchy of [`OctreeNode`]s (octree or k-d tree).
pub(crate) fn select_nodes(
    nodes: &[OctreeNode],
    root: Option<usize>,
    view: &ViewParams,
    settings: LodSettings,
) -> Vec<LodSelection> {
    let mut out = Vec::new();
    if let Some(root) = root {
        let frustum = view.frustum();
        select_rec(nodes, root, view, &frustum, settings, 1.0, &mut out);
    }
    out
}

/// Budgeted selection over any hierarchy of [`OctreeNode`]s. `cap` is the points per chunk the
/// representative subsets are cut to. See [`OctreeIndex::select_within_budget`].
pub(crate) fn select_within_budget(
    nodes: &[OctreeNode],
    root: Option<usize>,
    view: &ViewParams,
    settings: LodSettings,
    budget: usize,
    cap: usize,
) -> Vec<LodSelection> {
    let Some(root) = root else {
        return Vec::new();
    };
    let frustum = view.frustum();
    let Some(root_err) = visible_error(nodes, root, view, &frustum) else {
        return Vec::new();
    };
    let cost = |idx: usize| representative_len(&nodes[idx], cap);

    let mut out = Vec::new();
    let mut heap = BinaryHeap::new();
    let mut spent = cost(root);
    heap.push(Pending {
        err: root_err,
        node: root,
    });
    while let Some(Pending { err, node }) = heap.pop() {
        let n = &nodes[node];
        if !n.is_leaf() && err > settings.max_screen_error_px {
            // Visible children replace this node if their points fit in the budget.
            let kids: Vec<Pending> = n
                .children
                .iter()
                .filter_map(|&c| {
                    visible_error(nodes, c, view, &frustum).map(|err| Pending { err, node: c })
                })
                .collect();
            let kids_cost: usize = kids.iter().map(|k| cost(k.node)).sum();
            let next = spent - cost(node) + kids_cost;
            if next <= budget {
                spent = next;
                heap.extend(kids);
                continue;
            }
        }
        out.push(LodSelection {
            node,
            screen_error_px: err,
            detail_weight: 1.0,
        });
    }
    out
}

/// Projected size of `node` in pixels, or `None` when it is outside the frustum.
fn visible_error(
    nodes: &[OctreeNode],
    idx: usize,
    view: &ViewParams,
    frustum: &tpt_nova_viz_core::Frustum,
) -> Option<f64> {
    let node = &nodes[idx];
    if !frustum.intersects_aabb(&node.bounds) {
        return None;
    }
    let dist = distance_to_box(view.eye, &node.bounds);
    Some(if dist <= 0.0 {
        f64::INFINITY
    } else {
        node.bounds.diagonal() * view.pixels_per_unit(dist)
    })
}

/// A frontier entry for budgeted selection. Larger error sorts first.
struct Pending {
    err: f64,
    node: usize,
}

impl PartialEq for Pending {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Pending {}

impl PartialOrd for Pending {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Pending {
    fn cmp(&self, other: &Self) -> Ordering {
        self.err
            .total_cmp(&other.err)
            .then_with(|| other.node.cmp(&self.node))
    }
}

/// Walks the tree and records the nodes to draw.
///
/// `carry` is the share of this subtree's detail that belongs to this level, from 0 to 1. A
/// node inside the transition band (error between the budget and twice the budget) is drawn
/// with `carry * w` and its children share the rest, `carry * (1 - w)`, where `w` is its
/// [`detail_weight`]. So the weights of the drawn nodes along any path sum to `carry`, and a
/// renderer that draws each node at its weight cross-fades between levels without a gap.
fn select_rec(
    nodes: &[OctreeNode],
    idx: usize,
    view: &ViewParams,
    frustum: &tpt_nova_viz_core::Frustum,
    settings: LodSettings,
    carry: f32,
    out: &mut Vec<LodSelection>,
) {
    let node = &nodes[idx];
    if !frustum.intersects_aabb(&node.bounds) {
        return;
    }
    let dist = distance_to_box(view.eye, &node.bounds);
    let err = if dist <= 0.0 {
        f64::INFINITY
    } else {
        node.bounds.diagonal() * view.pixels_per_unit(dist)
    };
    let w = detail_weight(err, settings.max_screen_error_px);
    if node.is_leaf() || w >= 1.0 {
        out.push(LodSelection {
            node: idx,
            screen_error_px: err,
            detail_weight: carry,
        });
        return;
    }
    if w <= 0.0 {
        for &child in &node.children {
            select_rec(nodes, child, view, frustum, settings, carry, out);
        }
        return;
    }
    out.push(LodSelection {
        node: idx,
        screen_error_px: err,
        detail_weight: carry * w,
    });
    for &child in &node.children {
        select_rec(
            nodes,
            child,
            view,
            frustum,
            settings,
            carry * (1.0 - w),
            out,
        );
    }
}

fn build_node(
    points: &mut [Point],
    nodes: &mut Vec<OctreeNode>,
    bounds: Aabb,
    depth: u8,
    offset: usize,
    max: usize,
    max_depth: u8,
) -> usize {
    let idx = nodes.len();
    nodes.push(OctreeNode {
        id: ChunkId(idx as u64),
        bounds,
        depth,
        range: offset..offset + points.len(),
        children: Vec::new(),
    });
    if points.len() <= max || depth >= max_depth {
        return idx;
    }
    let center = bounds.center();
    points.sort_unstable_by_key(|p| octant_of(p.position, center));
    let mut start = 0;
    for oct in 0..8 {
        let len = points[start..]
            .iter()
            .take_while(|p| octant_of(p.position, center) == oct)
            .count();
        if len > 0 {
            let child = build_node(
                &mut points[start..start + len],
                nodes,
                bounds.octant(oct),
                depth + 1,
                offset + start,
                max,
                max_depth,
            );
            nodes[idx].children.push(child);
        }
        start += len;
    }
    idx
}

fn distance_to_box(p: DVec3, b: &Aabb) -> f64 {
    p.clamp(b.min, b.max).distance(p)
}

/// Detail weight: `1.0` while the node is within the error budget, falling to `0.0` at
/// twice the budget. Renderers cross-fade between levels with this value to avoid popping.
pub fn detail_weight(error_px: f64, threshold_px: f64) -> f32 {
    if threshold_px <= 0.0 {
        return 0.0;
    }
    ((2.0 * threshold_px - error_px) / threshold_px).clamp(0.0, 1.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use tpt_nova_viz_core::{DMat4, Frustum};

    fn grid_points(n: usize) -> Vec<Point> {
        let mut v = Vec::new();
        for z in 0..n {
            for y in 0..n {
                for x in 0..n {
                    v.push(Point::at(DVec3::new(x as f64, y as f64, z as f64)));
                }
            }
        }
        v
    }

    #[test]
    fn build_keeps_every_point_and_partitions_ranges() {
        let tree = Octree::build(grid_points(8), 16, 10).unwrap();
        assert_eq!(tree.points().len(), 512);
        // Leaves partition the arena exactly.
        let mut covered = vec![false; 512];
        for node in tree.nodes().iter().filter(|n| n.is_leaf()) {
            assert!(node.range.len() <= 16);
            for i in node.range.clone() {
                assert!(!covered[i]);
                covered[i] = true;
                assert!(node.bounds.contains(tree.points()[i].position));
            }
        }
        assert!(covered.iter().all(|&c| c));
    }

    #[test]
    fn empty_and_invalid_inputs() {
        assert!(Octree::build(Vec::new(), 4, 4).unwrap().root().is_none());
        assert!(Octree::build(grid_points(2), 0, 4).is_err());
        let mut pts = grid_points(2);
        pts.push(Point::at(DVec3::new(f64::NAN, 0.0, 0.0)));
        assert_eq!(Octree::build(pts, 4, 4).unwrap().points().len(), 8);
    }

    #[test]
    fn lod_refines_nearby_and_coarsens_far() {
        let big: Vec<Point> = (0..20_000)
            .map(|i| {
                let f = i as f64;
                Point::at(DVec3::new(
                    f.sin() * 100.0,
                    (f * 0.7).cos() * 100.0,
                    (f * 0.3).sin() * 100.0,
                ))
            })
            .collect();
        let tree = Octree::build(big, 256, 12).unwrap();
        let settings = LodSettings::default();
        let view_at = |eye: DVec3| {
            let proj = DMat4::perspective_rh_gl(60f64.to_radians(), 1.0, 0.1, 100_000.0);
            let view = DMat4::look_at_rh(eye, DVec3::ZERO, DVec3::Y);
            ViewParams {
                eye,
                view_proj: proj * view,
                fov_y: 60f64.to_radians(),
                viewport_height_px: 1000.0,
            }
        };
        let near = tree.select(&view_at(DVec3::new(0.0, 0.0, 400.0)), settings);
        let far = tree.select(&view_at(DVec3::new(0.0, 0.0, 50_000.0)), settings);
        assert!(!near.is_empty() && !far.is_empty());
        assert!(
            near.len() > far.len(),
            "near={} far={}",
            near.len(),
            far.len()
        );
        for s in &far {
            assert!(
                s.detail_weight <= 1.0 && s.detail_weight >= 0.0,
                "weight out of range: {}",
                s.detail_weight
            );
            assert!(
                s.screen_error_px <= 2.0 * settings.max_screen_error_px
                    || tree.nodes()[s.node].is_leaf()
            );
        }
    }

    /// A 20 000-point cloud within 100 units of the origin, and a camera looking at it from `eye`.
    fn budget_cloud() -> Vec<Point> {
        (0..20_000)
            .map(|i| {
                let f = i as f64;
                Point::at(DVec3::new(
                    f.sin() * 100.0,
                    (f * 0.7).cos() * 100.0,
                    (f * 0.3).sin() * 100.0,
                ))
            })
            .collect()
    }

    fn looking_at_origin(eye: DVec3) -> ViewParams {
        let proj = DMat4::perspective_rh_gl(60f64.to_radians(), 1.0, 0.1, 100_000.0);
        let view = DMat4::look_at_rh(eye, DVec3::ZERO, DVec3::Y);
        ViewParams {
            eye,
            view_proj: proj * view,
            fov_y: 60f64.to_radians(),
            viewport_height_px: 1000.0,
        }
    }

    #[test]
    fn budgeted_selection_stays_within_budget_and_partitions_the_visible_points() {
        let (index, _) = Octree::build(budget_cloud(), 256, 12).unwrap().into_parts();
        let settings = LodSettings::default();
        let view = looking_at_origin(DVec3::new(0.0, 0.0, 400.0));
        let root = index.root().unwrap();
        for budget in [1, 300, 1_000, 4_000, 20_000, usize::MAX] {
            let sel = index.select_within_budget(&view, settings, budget);
            let cost: usize = sel.iter().map(|s| index.representative_len(s.node)).sum();
            // The root is always drawn, so it is the floor when the budget is smaller than it.
            assert!(
                cost <= budget.max(index.representative_len(root)),
                "budget {budget}: cost {cost}"
            );
            // The whole cloud is in view, so the selected ranges tile it exactly once.
            let mut ranges: Vec<_> = sel
                .iter()
                .map(|s| index.nodes()[s.node].range.clone())
                .collect();
            ranges.sort_by_key(|r| r.start);
            let mut next = 0;
            for r in &ranges {
                assert_eq!(r.start, next, "budget {budget}: gap or overlap");
                next = r.end;
            }
            assert_eq!(next, 20_000, "budget {budget}: points missing");
            assert!(sel.iter().all(|s| s.detail_weight == 1.0));
        }
    }

    #[test]
    fn bigger_budgets_select_more_detail() {
        let (index, _) = Octree::build(budget_cloud(), 256, 12).unwrap().into_parts();
        let settings = LodSettings::default();
        let view = looking_at_origin(DVec3::new(0.0, 0.0, 400.0));
        let coarse = index.select_within_budget(&view, settings, 300).len();
        let fine = index.select_within_budget(&view, settings, 20_000).len();
        assert!(fine > coarse, "coarse={coarse} fine={fine}");
    }

    #[test]
    fn frustum_culls_everything_behind_the_camera() {
        let tree = Octree::build(grid_points(8), 8, 8).unwrap();
        let eye = DVec3::new(3.5, 3.5, 100.0);
        let proj = DMat4::perspective_rh_gl(60f64.to_radians(), 1.0, 0.1, 1000.0);
        let view = DMat4::look_at_rh(eye, eye + DVec3::Z * 10.0, DVec3::Y); // looking away
        let vp = ViewParams {
            eye,
            view_proj: proj * view,
            fov_y: 60f64.to_radians(),
            viewport_height_px: 800.0,
        };
        assert!(tree.select(&vp, LodSettings::default()).is_empty());
        assert!(!Frustum::from_view_proj(vp.view_proj).contains_point(DVec3::ZERO));
    }

    #[test]
    fn transition_band_shares_weight_with_children() {
        let pts: Vec<Point> = (0..4000)
            .map(|i| {
                Point::at(DVec3::new(
                    (i % 64) as f64,
                    ((i / 64) % 64) as f64,
                    (i / 4096) as f64,
                ))
            })
            .collect();
        let tree = Octree::build(pts, 16, 10).unwrap();
        let settings = LodSettings::default();
        let view_at = |eye: DVec3| ViewParams {
            eye,
            view_proj: DMat4::perspective_rh(60f64.to_radians(), 1.0, 0.1, 1e5)
                * DMat4::look_at_rh(eye, DVec3::new(32.0, 32.0, 0.0), DVec3::Y),
            fov_y: 60f64.to_radians(),
            viewport_height_px: 800.0,
        };
        // Sweep the eye distance geometrically until a non-leaf node lands strictly inside the band.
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
            .expect("no node fell in the transition band");
        // Each strict descendant of the band node carries at most the remainder of its weight.
        // (Siblings each get the same share, so the bound is per path, not a sum over nodes.)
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

    #[test]
    fn detail_weight_ramps() {
        assert_eq!(detail_weight(0.5, 2.0), 1.0);
        assert_eq!(detail_weight(4.0, 2.0), 0.0);
        assert!((detail_weight(3.0, 2.0) - 0.5).abs() < 1e-6);
    }
}
