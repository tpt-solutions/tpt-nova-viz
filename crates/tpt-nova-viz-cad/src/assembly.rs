// SPDX-License-Identifier: MIT OR Apache-2.0
//! Assembly structure of a STEP file: the product tree, with placements.
//!
//! A product is linked to its geometry through `PRODUCT_DEFINITION_SHAPE`, which
//! `SHAPE_DEFINITION_REPRESENTATION` ties to a shape representation. The representation's items
//! are the tessellated or B-rep faces. `NEXT_ASSEMBLY_USAGE_OCCURRENCE` says which product
//! definition sits under which, and `CONTEXT_DEPENDENT_SHAPE_REPRESENTATION` gives that
//! occurrence its placement: an `ITEM_DEFINED_TRANSFORMATION` between two axis placements.
//!
//! Each occurrence becomes its own node, so a product used twice appears twice. Its meshes are
//! copied with the occurrence's world transform in `CadMesh::transform`, so the geometry is
//! placed where the file puts it. Faces that no product links to keep their own top-level node.
use crate::components::{CadMesh, CadNode};
use crate::step::{Param, StepFile};
use std::collections::{HashMap, HashSet};
use tpt_nova_viz_core::{widen, DMat4, DVec3, DVec4};

/// Deepest product nesting followed. Guards against a file whose occurrences form a cycle.
const MAX_DEPTH: usize = 32;

/// One use of a child product under its parent.
struct Occurrence {
    child: u32,
    /// Maps the child's coordinates into the parent's.
    local: DMat4,
}

/// The product structure read from a file.
struct Tree {
    /// Product definitions in the tree, in file order.
    pds: Vec<u32>,
    is_child: HashSet<u32>,
    names: HashMap<u32, String>,
    /// Mesh indices (into the source meshes) each product definition owns.
    geometry: HashMap<u32, Vec<usize>>,
    children: HashMap<u32, Vec<Occurrence>>,
}

/// Builds the node tree and returns `(meshes, nodes)`.
///
/// `meshes` are the source meshes, and `geometry` maps each geometry entity to its mesh index.
/// `faces` are the flat nodes the caller built, one per mesh. When the file has no product
/// structure, these come back unchanged.
pub(crate) fn assemble(
    file: &StepFile,
    meshes: Vec<CadMesh>,
    geometry: &[(u32, usize)],
    faces: Vec<CadNode>,
) -> (Vec<CadMesh>, Vec<CadNode>) {
    let Some(tree) = read_tree(file, geometry) else {
        return (meshes, faces);
    };
    let owned: HashSet<usize> = tree.geometry.values().flatten().copied().collect();

    let mut out_meshes = Vec::new();
    let mut out_nodes = Vec::new();
    for &root in tree.pds.iter().filter(|pd| !tree.is_child.contains(pd)) {
        build(
            &tree,
            &meshes,
            root,
            DMat4::IDENTITY,
            None,
            0,
            &mut out_meshes,
            &mut out_nodes,
        );
    }

    let face_names: HashMap<usize, &str> = faces
        .iter()
        .filter_map(|n| n.meshes.first().map(|&m| (m, n.name.as_str())))
        .collect();
    for (m, mesh) in meshes.iter().enumerate() {
        if owned.contains(&m) {
            continue;
        }
        let name = face_names
            .get(&m)
            .map_or_else(|| format!("mesh {}", m + 1), |s| s.to_string());
        out_meshes.push(mesh.clone());
        out_nodes.push(CadNode {
            name,
            parent: None,
            children: Vec::new(),
            meshes: vec![out_meshes.len() - 1],
        });
    }
    (out_meshes, out_nodes)
}

/// Adds the node for product definition `pd` under `parent`, placed at `world`, and its
/// children. Returns the node's index.
#[allow(clippy::too_many_arguments)]
fn build(
    tree: &Tree,
    meshes: &[CadMesh],
    pd: u32,
    world: DMat4,
    parent: Option<usize>,
    depth: usize,
    out_meshes: &mut Vec<CadMesh>,
    out_nodes: &mut Vec<CadNode>,
) -> usize {
    let idx = out_nodes.len();
    out_nodes.push(CadNode {
        name: tree.names[&pd].clone(),
        parent,
        children: Vec::new(),
        meshes: Vec::new(),
    });
    for &m in tree.geometry.get(&pd).into_iter().flatten() {
        let mut instance = meshes[m].clone();
        instance.transform = (world * widen(instance.transform)).as_mat4();
        out_meshes.push(instance);
        out_nodes[idx].meshes.push(out_meshes.len() - 1);
    }
    if depth < MAX_DEPTH {
        for occ in tree.children.get(&pd).into_iter().flatten() {
            let child = build(
                tree,
                meshes,
                occ.child,
                world * occ.local,
                Some(idx),
                depth + 1,
                out_meshes,
                out_nodes,
            );
            out_nodes[idx].children.push(child);
        }
    }
    idx
}

fn read_tree(file: &StepFile, geometry: &[(u32, usize)]) -> Option<Tree> {
    let mesh_of: HashMap<u32, usize> = geometry.iter().copied().collect();
    let rep_items = shape_representations(file);
    let placements = occurrence_placements(file);

    // Product definition shape -> product definition.
    let mut pds_to_pd: HashMap<u32, u32> = HashMap::new();
    for (id, args) in file.find_all_with_ids("PRODUCT_DEFINITION_SHAPE") {
        if let Some(pd) = args.get(2).and_then(ref_of) {
            pds_to_pd.insert(id, pd);
        }
    }

    // Product definition -> its shape representations.
    let mut pd_reps: HashMap<u32, Vec<u32>> = HashMap::new();
    for (_, args) in file.find_all_with_ids("SHAPE_DEFINITION_REPRESENTATION") {
        let (Some(pds), Some(rep)) = (args.first().and_then(ref_of), args.get(1).and_then(ref_of))
        else {
            continue;
        };
        if let Some(&pd) = pds_to_pd.get(&pds) {
            pd_reps.entry(pd).or_default().push(rep);
        }
    }

    let mut children: HashMap<u32, Vec<Occurrence>> = HashMap::new();
    let mut is_child = HashSet::new();
    for (nauo, args) in file.find_all_with_ids("NEXT_ASSEMBLY_USAGE_OCCURRENCE") {
        let (Some(parent), Some(child)) =
            (args.get(3).and_then(ref_of), args.get(4).and_then(ref_of))
        else {
            continue;
        };
        let local = placements.get(&nauo).copied().unwrap_or(DMat4::IDENTITY);
        children
            .entry(parent)
            .or_default()
            .push(Occurrence { child, local });
        is_child.insert(child);
    }

    let pds: Vec<u32> = file
        .order
        .iter()
        .copied()
        .filter(|id| {
            name_of(file, *id) == Some("PRODUCT_DEFINITION")
                && (pd_reps.contains_key(id) || children.contains_key(id) || is_child.contains(id))
        })
        .collect();
    if pds.is_empty() {
        return None;
    }

    let mut geometry: HashMap<u32, Vec<usize>> = HashMap::new();
    let mut claimed = HashSet::new();
    for &pd in &pds {
        for rep in pd_reps.get(&pd).into_iter().flatten() {
            for item in rep_items.get(rep).into_iter().flatten() {
                if let Some(&m) = mesh_of.get(item) {
                    if claimed.insert(m) {
                        geometry.entry(pd).or_default().push(m);
                    }
                }
            }
        }
    }
    let names = pds
        .iter()
        .map(|&pd| {
            let name = product_name(file, pd).unwrap_or_else(|| format!("PRODUCT_DEFINITION {pd}"));
            (pd, name)
        })
        .collect();
    Some(Tree {
        pds,
        is_child,
        names,
        geometry,
        children,
    })
}

/// Shape representation id -> the geometry items it holds.
fn shape_representations(file: &StepFile) -> HashMap<u32, Vec<u32>> {
    let mut out = HashMap::new();
    for (id, args) in file.all_entities() {
        let is_rep = name_of(file, id)
            .is_some_and(|n| n.ends_with("SHAPE_REPRESENTATION") && !n.contains("RELATIONSHIP"));
        if is_rep {
            let items = args
                .get(1)
                .and_then(Param::as_list)
                .unwrap_or(&[])
                .iter()
                .filter_map(ref_of)
                .collect();
            out.insert(id, items);
        }
    }
    out
}

/// Occurrence id (`NEXT_ASSEMBLY_USAGE_OCCURRENCE`) -> its placement, from the
/// `CONTEXT_DEPENDENT_SHAPE_REPRESENTATION` that refers to it.
fn occurrence_placements(file: &StepFile) -> HashMap<u32, DMat4> {
    let mut out = HashMap::new();
    for (_, args) in file.find_all_with_ids("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION") {
        let (Some(rel), Some(pds)) = (args.first().and_then(ref_of), args.get(1).and_then(ref_of))
        else {
            continue;
        };
        // The product definition shape of the occurrence points at the occurrence itself.
        let Some(nauo) = file
            .entity(pds)
            .and_then(|e| e.args.get(2))
            .and_then(ref_of)
        else {
            continue;
        };
        if let Some(local) = transform_of(file, rel) {
            out.insert(nauo, local);
        }
    }
    out
}

/// The `ITEM_DEFINED_TRANSFORMATION` used by relationship `rel`, as the child-to-parent matrix.
/// `rel` may be a complex entity, so its typed parts are searched too.
fn transform_of(file: &StepFile, rel: u32) -> Option<DMat4> {
    let entity = file.entity(rel)?;
    let mut refs = Vec::new();
    for arg in &entity.args {
        match arg {
            Param::Typed(_, inner) => refs.extend(inner.iter().filter_map(ref_of)),
            other => refs.extend(ref_of(other)),
        }
    }
    let item = refs
        .into_iter()
        .find(|id| name_of(file, *id) == Some("ITEM_DEFINED_TRANSFORMATION"))?;
    let args = &file.entity(item)?.args;
    // Parent frame times the inverse of the child frame: child coordinates, placed in the parent.
    let parent = placement(file, args.get(2).and_then(ref_of)?)?;
    let child = placement(file, args.get(3).and_then(ref_of)?)?;
    Some(parent * child.inverse())
}

/// The matrix of an `AXIS2_PLACEMENT_3D`: its origin, and axes from the axis and ref direction.
pub(crate) fn placement(file: &StepFile, id: u32) -> Option<DMat4> {
    let entity = file.entity(id)?;
    if entity.name != "AXIS2_PLACEMENT_3D" {
        return None;
    }
    let origin = triple(file, entity.args.get(1).and_then(ref_of)?)?;
    let z = match entity.args.get(2).and_then(ref_of) {
        Some(d) => triple(file, d)?.normalize(),
        None => DVec3::Z,
    };
    let ref_dir = match entity.args.get(3).and_then(ref_of) {
        Some(d) => triple(file, d)?,
        None => DVec3::X,
    };
    // Orthogonalise the reference direction against the axis.
    let x = (ref_dir - z * ref_dir.dot(z)).normalize();
    let y = z.cross(x);
    Some(DMat4::from_cols(
        DVec4::new(x.x, x.y, x.z, 0.0),
        DVec4::new(y.x, y.y, y.z, 0.0),
        DVec4::new(z.x, z.y, z.z, 0.0),
        DVec4::new(origin.x, origin.y, origin.z, 1.0),
    ))
}

/// The three numbers of a `CARTESIAN_POINT` or `DIRECTION`.
fn triple(file: &StepFile, id: u32) -> Option<DVec3> {
    let entity = file.entity(id)?;
    if entity.name != "CARTESIAN_POINT" && entity.name != "DIRECTION" {
        return None;
    }
    let values: Vec<f64> = entity
        .args
        .get(1)?
        .as_list()?
        .iter()
        .map(Param::as_f64)
        .collect::<Option<_>>()?;
    match values[..] {
        [x, y, z] => Some(DVec3::new(x, y, z)),
        _ => None,
    }
}

fn name_of(file: &StepFile, id: u32) -> Option<&str> {
    file.entity(id).map(|e| e.name.as_str())
}

fn ref_of(p: &Param) -> Option<u32> {
    match p {
        Param::Ref(r) => Some(*r),
        _ => None,
    }
}

/// The name of the product behind product definition `pd`: `PRODUCT_DEFINITION` ->
/// `PRODUCT_DEFINITION_FORMATION` -> `PRODUCT`.
fn product_name(file: &StepFile, pd: u32) -> Option<String> {
    let pd = file.entity(pd)?;
    let formation = file.entity(pd.args.get(2).and_then(ref_of)?)?;
    let product = file.entity(formation.args.get(2).and_then(ref_of)?)?;
    product
        .args
        .get(1)
        .and_then(Param::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
