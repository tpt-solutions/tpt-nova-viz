// SPDX-License-Identifier: MIT OR Apache-2.0
//! Picking, part selection and isolation.
use crate::CadModel;
use std::collections::HashSet;
use tpt_nova_ecs::{Entity, World};
use tpt_nova_viz_core::DVec3;

/// Nearest triangle hit by a ray.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PickHit {
    pub node: usize,
    pub mesh: usize,
    pub triangle: usize,
    pub distance: f64,
}

/// Möller–Trumbore ray/triangle intersection in double precision.
fn ray_triangle(o: DVec3, d: DVec3, a: DVec3, b: DVec3, c: DVec3) -> Option<f64> {
    const EPS: f64 = 1e-12;
    let e1 = b - a;
    let e2 = c - a;
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < EPS {
        return None;
    }
    let inv = 1.0 / det;
    let s = o - a;
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = d.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv;
    (t > EPS).then_some(t)
}

/// Finds the nearest triangle hit by the ray `origin + t * dir`, `t > 0`.
pub fn pick(model: &CadModel, origin: DVec3, dir: DVec3) -> Option<PickHit> {
    let dir = dir.try_normalize()?;
    let owners = model.mesh_owners();
    let mut best: Option<PickHit> = None;
    for (mi, mesh) in model.meshes.iter().enumerate() {
        let Some(node) = owners[mi] else { continue };
        let m = tpt_nova_viz_core::widen(mesh.transform);
        let world: Vec<DVec3> = mesh
            .vertices
            .iter()
            .map(|v| m.transform_point3(v.as_dvec3()))
            .collect();
        for (ti, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
            let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| world[i as usize]);
            if let Some(t) = ray_triangle(origin, dir, a, b, c) {
                if best.is_none_or(|h| t < h.distance) {
                    best = Some(PickHit {
                        node,
                        mesh: mi,
                        triangle: ti,
                        distance: t,
                    });
                }
            }
        }
    }
    best
}

/// Current selection and isolation state for one model.
#[derive(Debug, Clone, Default)]
pub struct CadSelection {
    /// Entity whose model the node indices refer to.
    pub entity: Option<Entity>,
    pub selected: HashSet<usize>,
    /// When true, only selected nodes are visible.
    pub isolated: bool,
}

impl CadSelection {
    /// Selects `node`. With `additive` the selection is extended; otherwise it is replaced.
    pub fn select(&mut self, node: usize, additive: bool) {
        if !additive {
            self.selected.clear();
        }
        if !self.selected.insert(node) && additive {
            self.selected.remove(&node);
        }
    }

    pub fn clear(&mut self) {
        self.selected.clear();
        self.isolated = false;
    }

    /// Isolates the current selection. No effect when nothing is selected.
    pub fn isolate(&mut self) {
        if !self.selected.is_empty() {
            self.isolated = true;
        }
    }

    pub fn show_all(&mut self) {
        self.isolated = false;
    }

    pub fn is_node_visible(&self, node: usize) -> bool {
        !self.isolated || self.selected.contains(&node)
    }

    /// Per-mesh visibility for `model`.
    pub fn visible_meshes(&self, model: &CadModel) -> Vec<bool> {
        model
            .mesh_owners()
            .into_iter()
            .map(|o| o.is_some_and(|n| self.is_node_visible(n)))
            .collect()
    }
}

/// Drops selections that no longer match the model they refer to.
pub fn cad_select_system(world: &mut World) {
    let Some(entity) = world.resource::<CadSelection>().and_then(|s| s.entity) else {
        return;
    };
    let node_count = world
        .get_component::<crate::CadModel>(entity)
        .map(|m| m.nodes.len());
    if let Some(sel) = world.resource_mut::<CadSelection>() {
        match node_count {
            Some(n) => sel.selected.retain(|&i| i < n),
            None => sel.clear(),
        }
        if node_count.is_none() {
            sel.entity = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_toggle_and_isolation() {
        let mut s = CadSelection::default();
        s.select(1, false);
        s.select(2, true);
        assert_eq!(s.selected.len(), 2);
        s.select(2, true);
        assert_eq!(s.selected.len(), 1);
        s.isolate();
        assert!(s.is_node_visible(1));
        assert!(!s.is_node_visible(0));
        s.show_all();
        assert!(s.is_node_visible(0));
    }

    #[test]
    fn ray_hits_triangle() {
        let t = ray_triangle(
            DVec3::new(0.25, 0.25, 5.0),
            DVec3::NEG_Z,
            DVec3::ZERO,
            DVec3::X,
            DVec3::Y,
        );
        assert!((t.unwrap() - 5.0).abs() < 1e-12);
        assert!(ray_triangle(
            DVec3::new(2.0, 2.0, 5.0),
            DVec3::NEG_Z,
            DVec3::ZERO,
            DVec3::X,
            DVec3::Y
        )
        .is_none());
    }
}
