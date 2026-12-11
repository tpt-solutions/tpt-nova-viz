// SPDX-License-Identifier: MIT OR Apache-2.0
//! Wavefront OBJ parser with MTL material support.
use crate::{CadMaterial, CadMesh, CadNode, CadParts, CadUnits};
use std::collections::HashMap;
use std::path::Path;
use tpt_nova_viz_core::{DVec3, Mat4, Vec3, VizError, VizResult};

/// Mesh under construction: one per (group, material) pair.
struct Builder {
    name: String,
    material: usize,
    /// Output vertices: position plus optional file normal.
    verts: Vec<(Vec3, Option<Vec3>)>,
    /// Dedup map from (position index, normal index) to output vertex.
    dedup: HashMap<(usize, Option<usize>), u32>,
    indices: Vec<u32>,
}

/// Parses OBJ text. `base_dir` is used to resolve `mtllib` references.
pub fn parse_obj(text: &str, base_dir: Option<&Path>) -> VizResult<CadParts> {
    let mut positions: Vec<DVec3> = Vec::new();
    let mut normals: Vec<Vec3> = Vec::new();
    let mut materials = vec![CadMaterial::default_material()];
    let mut material_ids: HashMap<String, usize> = HashMap::new();
    let mut builders: Vec<Builder> = Vec::new();
    let mut group = String::from("default");
    let mut material = 0usize;
    let mut parts = CadParts::default();

    for raw in text.lines() {
        let line = raw.trim();
        if let Some(comment) = line.strip_prefix('#') {
            if let Some((k, v)) = comment.split_once(':') {
                let k = k.trim();
                if !k.is_empty() && k.len() <= 32 && !k.contains(' ') {
                    parts
                        .metadata
                        .properties
                        .insert(k.to_string(), v.trim().to_string());
                }
            }
            continue;
        }
        let mut tok = line.split_whitespace();
        let Some(kind) = tok.next() else { continue };
        match kind {
            "v" => positions.push(parse_vec3(&mut tok, line)?),
            "vn" => normals.push(parse_vec3(&mut tok, line)?.as_vec3()),
            "o" | "g" => group = tok.collect::<Vec<_>>().join(" ").trim().to_string(),
            "usemtl" => {
                let name = tok.collect::<Vec<_>>().join(" ");
                material = *material_ids.entry(name.clone()).or_insert_with(|| {
                    materials.push(CadMaterial {
                        name,
                        ..CadMaterial::default_material()
                    });
                    materials.len() - 1
                });
            }
            "mtllib" => {
                for file in tok {
                    // A reference that escapes the model's folder is an error. A library that
                    // cannot be read is a warning: the faces keep the default material.
                    let Some(dir) = base_dir else {
                        parts.metadata.warnings.push(format!(
                            "material library {file:?} not loaded: no folder to read it from"
                        ));
                        continue;
                    };
                    let path = crate::gltf::join_relative(dir, file)?;
                    match std::fs::read_to_string(&path) {
                        Ok(src) => {
                            for m in parse_mtl(&src) {
                                let id = materials.len();
                                material_ids.insert(m.name.clone(), id);
                                materials.push(m);
                            }
                        }
                        Err(e) => parts.metadata.warnings.push(format!(
                            "material library {file:?} not loaded ({}): faces use the default material",
                            e.kind()
                        )),
                    }
                }
            }
            "f" => {
                let mut corners = Vec::new();
                for t in tok {
                    corners.push(parse_face_corner(t, positions.len(), normals.len(), line)?);
                }
                if corners.len() < 3 {
                    return Err(VizError::Format(format!(
                        "face with fewer than 3 vertices: {line:?}"
                    )));
                }
                let bi = find_or_create(&mut builders, &group, material);
                let b = &mut builders[bi];
                let mut ids = Vec::with_capacity(corners.len());
                for &(vi, ni) in &corners {
                    let id = match b.dedup.get(&(vi, ni)) {
                        Some(&id) => id,
                        None => {
                            let id = b.verts.len() as u32;
                            b.verts
                                .push((positions[vi].as_vec3(), ni.map(|n| normals[n])));
                            b.dedup.insert((vi, ni), id);
                            id
                        }
                    };
                    ids.push(id);
                }
                // Fan triangulation of convex/planar polygons.
                for k in 1..ids.len() - 1 {
                    b.indices.extend_from_slice(&[ids[0], ids[k], ids[k + 1]]);
                }
            }
            _ => {}
        }
    }

    if materials.is_empty() {
        materials.push(CadMaterial::default_material());
    }
    parts.materials = materials;
    parts.metadata.units = CadUnits::default();
    for b in builders.into_iter().filter(|b| !b.indices.is_empty()) {
        let mesh = parts.meshes.len();
        let normals = finish_normals(&b);
        parts.meshes.push(CadMesh {
            vertices: b.verts.iter().map(|v| v.0).collect(),
            normals,
            indices: b.indices,
            material_index: b.material,
            transform: Mat4::IDENTITY,
        });
        parts.nodes.push(CadNode {
            name: b.name,
            parent: None,
            children: Vec::new(),
            meshes: vec![mesh],
        });
    }
    Ok(parts)
}

fn find_or_create(builders: &mut Vec<Builder>, group: &str, material: usize) -> usize {
    if let Some(i) = builders
        .iter()
        .position(|b| b.name == group && b.material == material)
    {
        return i;
    }
    builders.push(Builder {
        name: group.to_string(),
        material,
        verts: Vec::new(),
        dedup: HashMap::new(),
        indices: Vec::new(),
    });
    builders.len() - 1
}

/// Uses the file's normals when every vertex has one; otherwise averages face normals.
fn finish_normals(b: &Builder) -> Vec<Vec3> {
    if b.verts.iter().all(|v| v.1.is_some()) {
        return b.verts.iter().map(|v| v.1.unwrap()).collect();
    }
    let mut acc = vec![Vec3::ZERO; b.verts.len()];
    for tri in b.indices.as_chunks::<3>().0 {
        let p = |i: u32| b.verts[i as usize].0;
        let n = (p(tri[1]) - p(tri[0])).cross(p(tri[2]) - p(tri[0]));
        for &i in tri {
            acc[i as usize] += n;
        }
    }
    acc.into_iter()
        .map(|n| {
            if n.length_squared() > 0.0 {
                n.normalize()
            } else {
                Vec3::Z
            }
        })
        .collect()
}

fn parse_vec3<'a>(tok: &mut impl Iterator<Item = &'a str>, line: &str) -> VizResult<DVec3> {
    let mut v = [0.0f64; 3];
    for c in v.iter_mut() {
        *c = tok
            .next()
            .and_then(|s| s.parse::<f64>().ok())
            .ok_or_else(|| VizError::Format(format!("bad vector: {line:?}")))?;
    }
    Ok(DVec3::from_array(v))
}

/// Resolves a 1-based (or negative, relative) OBJ index into a 0-based index.
fn resolve(idx: &str, count: usize, line: &str) -> VizResult<usize> {
    let i: i64 = idx
        .parse()
        .map_err(|_| VizError::Format(format!("bad index {idx:?} in {line:?}")))?;
    let resolved = if i < 0 { count as i64 + i } else { i - 1 };
    if resolved < 0 || resolved as usize >= count {
        return Err(VizError::Format(format!(
            "index {i} out of range in {line:?}"
        )));
    }
    Ok(resolved as usize)
}

fn parse_face_corner(
    tok: &str,
    vcount: usize,
    ncount: usize,
    line: &str,
) -> VizResult<(usize, Option<usize>)> {
    let mut parts = tok.split('/');
    let v = resolve(parts.next().unwrap_or(""), vcount, line)?;
    let _texcoord = parts.next();
    let n = match parts.next() {
        Some(s) if !s.is_empty() => Some(resolve(s, ncount, line)?),
        _ => None,
    };
    Ok((v, n))
}

/// Parses the subset of MTL used by viewers: `newmtl`, `Kd`, `Ks`, `Ns`.
pub fn parse_mtl(text: &str) -> Vec<CadMaterial> {
    let mut out: Vec<CadMaterial> = Vec::new();
    for raw in text.lines() {
        let mut tok = raw.split_whitespace();
        let Some(kind) = tok.next() else { continue };
        let nums: Vec<f32> = tok.clone().filter_map(|s| s.parse().ok()).collect();
        match kind {
            "newmtl" => out.push(CadMaterial {
                name: raw.trim()["newmtl".len()..].trim().to_string(),
                ..CadMaterial::default_material()
            }),
            "Kd" => {
                if let (Some(m), [r, g, b, ..]) = (out.last_mut(), nums.as_slice()) {
                    m.diffuse = tpt_nova_viz_core::Color::rgb(*r, *g, *b);
                }
            }
            "Ks" => {
                if let (Some(m), [r, g, b, ..]) = (out.last_mut(), nums.as_slice()) {
                    m.specular = tpt_nova_viz_core::Color::rgb(*r, *g, *b);
                }
            }
            "Ns" => {
                // Blinn-Phong exponent to a roughness estimate: r = sqrt(2 / (Ns + 2)).
                if let (Some(m), [ns, ..]) = (out.last_mut(), nums.as_slice()) {
                    m.roughness = (2.0 / (ns.max(0.0) + 2.0)).sqrt().clamp(0.0, 1.0);
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_library_problems_are_warnings_and_escapes_are_errors() {
        let dir = std::env::temp_dir().join("tpt-nova-viz-obj-mtl-test");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("good.mtl"), "newmtl steel\nKd 0.5 0.5 0.6\n").unwrap();
        let triangle = "v 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl steel\nf 1 2 3\n";

        let ok = parse_obj(&format!("mtllib good.mtl\n{triangle}"), Some(&dir)).unwrap();
        assert!(ok.metadata.warnings.is_empty());
        assert!(ok.materials.iter().any(|m| m.name == "steel"));

        let missing = parse_obj(&format!("mtllib nowhere.mtl\n{triangle}"), Some(&dir)).unwrap();
        assert!(missing
            .metadata
            .warnings
            .iter()
            .any(|w| w.contains("nowhere.mtl")));
        // The faces still load, with the default material.
        assert!(!missing.meshes.is_empty());

        let no_folder = parse_obj(&format!("mtllib a.mtl\n{triangle}"), None).unwrap();
        assert!(no_folder
            .metadata
            .warnings
            .iter()
            .any(|w| w.contains("a.mtl")));

        assert!(parse_obj(&format!("mtllib ../x.mtl\n{triangle}"), Some(&dir)).is_err());
        assert!(parse_obj(&format!("mtllib %2e%2e/x.mtl\n{triangle}"), Some(&dir)).is_err());
    }

    #[test]
    fn negative_indices_and_normals() {
        let text = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvn 0 0 1\nf -3//-1 -2//-1 -1//-1\n";
        let parts = parse_obj(text, None).unwrap();
        assert_eq!(parts.meshes.len(), 1);
        assert_eq!(parts.meshes[0].indices, vec![0, 1, 2]);
        assert_eq!(parts.meshes[0].normals[0], Vec3::Z);
    }

    #[test]
    fn computed_normals_when_missing() {
        let text = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        let parts = parse_obj(text, None).unwrap();
        for n in &parts.meshes[0].normals {
            assert!((n.z - 1.0).abs() < 1e-6 || (n.z + 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn bad_index_is_an_error() {
        assert!(parse_obj("v 0 0 0\nf 1 2 3\n", None).is_err());
    }

    #[test]
    fn mtl_parsing() {
        let m = parse_mtl("newmtl steel\nKd 0.5 0.5 0.6\nKs 1 1 1\nNs 100\n");
        assert_eq!(m[0].name, "steel");
        assert!((m[0].diffuse.r - 0.5).abs() < 1e-6);
        assert!(m[0].roughness < 0.2);
    }
}
