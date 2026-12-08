// SPDX-License-Identifier: MIT OR Apache-2.0
//! Assembly diff between two revisions of a CAD model.
//!
//! Parts are matched by their path of node names from the root (`"Frame/Bracket"`). A name
//! that repeats under the same parent gets a `#2`, `#3` suffix in order. Each matched part is
//! compared on its world-space geometry: triangle count, bounds and surface area. A part is
//! `changed` when any of those differ beyond the tolerances.

use crate::CadModel;
use std::collections::BTreeMap;
use tpt_nova_viz_core::{Aabb, DVec3};

/// Geometry tolerances for [`diff_models`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiffTolerance {
    /// Largest allowed change of a bounds corner, in the model's units.
    pub length: f64,
    /// Largest allowed relative change of surface area.
    pub area_relative: f64,
}

impl Default for DiffTolerance {
    fn default() -> Self {
        Self {
            length: 1e-6,
            area_relative: 1e-6,
        }
    }
}

/// Result of comparing two revisions. Each list holds part paths, sorted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssemblyDiff {
    /// Present only in the new revision.
    pub added: Vec<String>,
    /// Present only in the old revision.
    pub removed: Vec<String>,
    /// Present in both, with different geometry.
    pub changed: Vec<String>,
    /// Present in both, with matching geometry.
    pub unchanged: Vec<String>,
}

impl AssemblyDiff {
    /// True when nothing was added, removed or changed.
    pub fn is_identical(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }
}

#[derive(Debug, Clone, Copy)]
struct Fingerprint {
    triangles: usize,
    bounds: Aabb,
    area: f64,
}

impl Fingerprint {
    fn matches(&self, other: &Fingerprint, tol: DiffTolerance) -> bool {
        if self.triangles != other.triangles {
            return false;
        }
        let close = |a: DVec3, b: DVec3| (a - b).abs().max_element() <= tol.length;
        if !close(self.bounds.min, other.bounds.min) || !close(self.bounds.max, other.bounds.max) {
            return false;
        }
        let scale = self.area.abs().max(other.area.abs());
        (self.area - other.area).abs() <= tol.area_relative * scale.max(f64::MIN_POSITIVE)
    }
}

/// Maps each part path to its geometry fingerprint. Nodes without meshes are skipped.
fn fingerprints(model: &CadModel) -> BTreeMap<String, Fingerprint> {
    let mut out = BTreeMap::new();
    // Nodes need not be stored parent-before-child, so each path is resolved by walking up
    // to the root.
    let paths: Vec<String> = (0..model.nodes.len())
        .map(|i| node_path(model, i))
        .collect();
    // Disambiguate repeated paths in node order.
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (i, node) in model.nodes.iter().enumerate() {
        if node.meshes.is_empty() {
            continue;
        }
        let base = paths[i].clone();
        let count = seen.entry(base.clone()).or_insert(0);
        *count += 1;
        let key = if *count == 1 {
            base
        } else {
            format!("{base}#{count}")
        };
        let mut triangles = 0usize;
        let mut area = 0.0f64;
        let mut bounds = Aabb::EMPTY;
        for &m in &node.meshes {
            let Some(mesh) = model.meshes.get(m) else {
                continue;
            };
            let world = tpt_nova_viz_core::widen(mesh.transform);
            let pts: Vec<DVec3> = mesh
                .vertices
                .iter()
                .map(|v| world.transform_point3(v.as_dvec3()))
                .collect();
            for p in &pts {
                bounds.include(*p);
            }
            for tri in mesh.indices.as_chunks::<3>().0 {
                let (a, b, c) = (
                    pts[tri[0] as usize],
                    pts[tri[1] as usize],
                    pts[tri[2] as usize],
                );
                area += 0.5 * (b - a).cross(c - a).length();
                triangles += 1;
            }
        }
        out.insert(
            key,
            Fingerprint {
                triangles,
                bounds,
                area,
            },
        );
    }
    out
}

fn node_path(model: &CadModel, mut index: usize) -> String {
    let mut names = Vec::new();
    // Bounded by the node count, so a malformed parent cycle cannot loop forever.
    for _ in 0..=model.nodes.len() {
        let node = &model.nodes[index];
        names.push(node.name.clone());
        match node.parent {
            Some(p) if p < model.nodes.len() => index = p,
            _ => break,
        }
    }
    names.reverse();
    names.join("/")
}

/// Compares two revisions of a model by part path and geometry.
pub fn diff_models(old: &CadModel, new: &CadModel, tol: DiffTolerance) -> AssemblyDiff {
    let a = fingerprints(old);
    let b = fingerprints(new);
    let mut diff = AssemblyDiff::default();
    for (path, fa) in &a {
        match b.get(path) {
            None => diff.removed.push(path.clone()),
            Some(fb) if fa.matches(fb, tol) => diff.unchanged.push(path.clone()),
            Some(_) => diff.changed.push(path.clone()),
        }
    }
    for path in b.keys() {
        if !a.contains_key(path) {
            diff.added.push(path.clone());
        }
    }
    // BTreeMap iteration is sorted, so the lists are already sorted.
    diff
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CadMesh, CadNode, CadParts, CadSource};
    use tpt_nova_viz_core::{Mat4, Vec3};

    fn triangle(scale: f32) -> CadMesh {
        CadMesh {
            vertices: vec![
                Vec3::ZERO,
                Vec3::new(scale, 0.0, 0.0),
                Vec3::new(0.0, scale, 0.0),
            ],
            normals: vec![Vec3::Z; 3],
            indices: vec![0, 1, 2],
            material_index: 0,
            transform: Mat4::IDENTITY,
        }
    }

    fn node(name: &str, parent: Option<usize>, meshes: Vec<usize>) -> CadNode {
        CadNode {
            name: name.into(),
            parent,
            children: Vec::new(),
            meshes,
        }
    }

    /// Root assembly "Frame" with parts "Bracket" (mesh 0) and "Pin" (mesh 1).
    fn model(bracket_scale: f32, with_pin: bool) -> CadModel {
        let mut meshes = vec![triangle(bracket_scale)];
        let mut nodes = vec![
            node("Frame", None, vec![]),
            node("Bracket", Some(0), vec![0]),
        ];
        if with_pin {
            meshes.push(triangle(1.0));
            nodes.push(node("Pin", Some(0), vec![1]));
        }
        CadModel::from_parts(
            CadSource::Obj {
                path: "x.obj".into(),
            },
            CadParts {
                meshes,
                nodes,
                ..Default::default()
            },
        )
    }

    #[test]
    fn identical_revisions_have_no_changes() {
        let d = diff_models(
            &model(10.0, true),
            &model(10.0, true),
            DiffTolerance::default(),
        );
        assert!(d.is_identical());
        assert_eq!(d.unchanged, vec!["Frame/Bracket", "Frame/Pin"]);
    }

    #[test]
    fn added_removed_and_changed_parts_are_reported() {
        let old = model(10.0, true);
        let new = model(12.0, false);
        let d = diff_models(&old, &new, DiffTolerance::default());
        assert_eq!(d.changed, vec!["Frame/Bracket"]);
        assert_eq!(d.removed, vec!["Frame/Pin"]);
        assert!(d.added.is_empty());
        assert!(!d.is_identical());
    }

    #[test]
    fn a_move_within_tolerance_is_not_a_change() {
        let old = model(10.0, false);
        let mut new = model(10.0, false);
        new.meshes[0].transform = Mat4::from_translation(Vec3::new(1e-9, 0.0, 0.0));
        let d = diff_models(&old, &new, DiffTolerance::default());
        assert!(d.is_identical());
        // The same move is a change at a tighter tolerance.
        let tight = DiffTolerance {
            length: 1e-12,
            ..Default::default()
        };
        assert_eq!(
            diff_models(&old, &new, tight).changed,
            vec!["Frame/Bracket"]
        );
    }
}
