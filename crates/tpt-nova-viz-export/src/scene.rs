// SPDX-License-Identifier: MIT OR Apache-2.0
//! Scene export: OBJ (text), STL (binary) and glTF 2.0 (JSON with an external `.bin`).
use std::fmt::Write as _;
use std::path::Path;
use tpt_nova_viz_cad::CadModel;
use tpt_nova_viz_core::{Vec3, VizResult};

/// Scene export driver (`export_scene_driver`).
pub trait SceneExporter: Send + Sync {
    fn name(&self) -> &'static str;
    fn export(&self, model: &CadModel, path: &Path) -> VizResult<()>;
}

/// World-space positions of every mesh, in double-precision transforms rounded to `f32`.
fn world_vertices(model: &CadModel) -> Vec<Vec<Vec3>> {
    model
        .meshes
        .iter()
        .map(|m| {
            let t = tpt_nova_viz_core::widen(m.transform);
            m.vertices
                .iter()
                .map(|v| t.transform_point3(v.as_dvec3()).as_vec3())
                .collect()
        })
        .collect()
}

/// Wavefront OBJ with world-space positions, one group per mesh.
pub fn write_obj(model: &CadModel) -> String {
    let mut out = String::from("# exported by tpt-nova-viz\n");
    let mut base = 1usize;
    for (mi, (mesh, verts)) in model.meshes.iter().zip(world_vertices(model)).enumerate() {
        let _ = writeln!(out, "g mesh{mi}");
        for v in &verts {
            let _ = writeln!(out, "v {} {} {}", v.x, v.y, v.z);
        }
        for tri in mesh.indices.as_chunks::<3>().0 {
            let _ = writeln!(
                out,
                "f {} {} {}",
                tri[0] as usize + base,
                tri[1] as usize + base,
                tri[2] as usize + base
            );
        }
        base += verts.len();
    }
    out
}

/// Binary STL with one facet per triangle, facet normals computed from the geometry.
pub fn write_stl_binary(model: &CadModel) -> Vec<u8> {
    let mut facets: Vec<([f32; 3], [[f32; 3]; 3])> = Vec::new();
    for (mesh, verts) in model.meshes.iter().zip(world_vertices(model)) {
        for tri in mesh.indices.as_chunks::<3>().0 {
            let v = [
                verts[tri[0] as usize],
                verts[tri[1] as usize],
                verts[tri[2] as usize],
            ];
            let n = (v[1] - v[0])
                .cross(v[2] - v[0])
                .try_normalize()
                .unwrap_or(Vec3::Z);
            facets.push((
                n.to_array(),
                [v[0].to_array(), v[1].to_array(), v[2].to_array()],
            ));
        }
    }
    let mut out = vec![0u8; 80];
    let header = b"tpt-nova-viz binary STL";
    out[..header.len()].copy_from_slice(header);
    out.extend_from_slice(&(facets.len() as u32).to_le_bytes());
    for (n, v) in facets {
        for f in n.iter().chain(v.iter().flatten()) {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.extend_from_slice(&[0, 0]);
    }
    out
}

/// glTF 2.0: writes `<stem>.gltf` and `<stem>.bin` next to each other in the same directory.
pub fn write_gltf(model: &CadModel, path: &Path) -> VizResult<()> {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("model");
    let bin_name = format!("{stem}.bin");
    let mut bin: Vec<u8> = Vec::new();
    let mut accessors = Vec::new();
    let mut buffer_views = Vec::new();
    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    let mut add_view = |bin: &mut Vec<u8>, bytes: &[u8], target: u32| -> usize {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let offset = bin.len();
        bin.extend_from_slice(bytes);
        buffer_views.push(serde_json::json!({"buffer": 0, "byteOffset": offset, "byteLength": bytes.len(), "target": target}));
        buffer_views.len() - 1
    };
    for (mi, mesh) in model.meshes.iter().enumerate() {
        // Positions stay in the mesh's local space; the mesh transform goes on the node.
        let local: &[Vec3] = &mesh.vertices;
        let pos_bytes: Vec<u8> = local
            .iter()
            .flat_map(|v| v.to_array())
            .flat_map(|f| f.to_le_bytes())
            .collect();
        let norm_bytes: Vec<u8> = mesh
            .normals
            .iter()
            .flat_map(|v| v.to_array())
            .flat_map(|f| f.to_le_bytes())
            .collect();
        let idx_bytes: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for v in local {
            for k in 0..3 {
                min[k] = min[k].min(v[k]);
                max[k] = max[k].max(v[k]);
            }
        }
        let pv = add_view(&mut bin, &pos_bytes, 34962);
        accessors.push(serde_json::json!({"bufferView": pv, "componentType": 5126, "count": local.len(), "type": "VEC3", "min": min, "max": max}));
        let pa = accessors.len() - 1;
        let nv = add_view(&mut bin, &norm_bytes, 34962);
        accessors.push(serde_json::json!({"bufferView": nv, "componentType": 5126, "count": mesh.normals.len(), "type": "VEC3"}));
        let na = accessors.len() - 1;
        let iv = add_view(&mut bin, &idx_bytes, 34963);
        accessors.push(serde_json::json!({"bufferView": iv, "componentType": 5125, "count": mesh.indices.len(), "type": "SCALAR"}));
        let ia = accessors.len() - 1;
        meshes.push(serde_json::json!({"primitives": [{"attributes": {"POSITION": pa, "NORMAL": na}, "indices": ia, "material": mesh.material_index}]}));
        let m = tpt_nova_viz_core::widen(mesh.transform).to_cols_array();
        nodes.push(serde_json::json!({"mesh": mi, "matrix": m}));
    }
    let materials: Vec<serde_json::Value> = model
        .materials
        .iter()
        .map(|m| {
            serde_json::json!({
                "name": m.name,
                "pbrMetallicRoughness": {
                    "baseColorFactor": [m.diffuse.r, m.diffuse.g, m.diffuse.b, m.diffuse.a],
                    "metallicFactor": m.metallic,
                    "roughnessFactor": m.roughness
                }
            })
        })
        .collect();
    let doc = serde_json::json!({
        "asset": {"version": "2.0", "generator": "tpt-nova-viz"},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{"byteLength": bin.len(), "uri": bin_name}],
    });
    std::fs::write(
        path,
        serde_json::to_vec_pretty(&doc)
            .map_err(|e| tpt_nova_viz_core::VizError::Format(e.to_string()))?,
    )?;
    std::fs::write(path.with_file_name(bin_name), bin)?;
    Ok(())
}

/// OBJ exporter driver.
pub struct ObjExporter;
/// Binary STL exporter driver.
pub struct StlExporter;
/// glTF exporter driver.
pub struct GltfExporter;

impl SceneExporter for ObjExporter {
    fn name(&self) -> &'static str {
        "obj"
    }
    fn export(&self, model: &CadModel, path: &Path) -> VizResult<()> {
        std::fs::write(path, write_obj(model))?;
        Ok(())
    }
}

impl SceneExporter for StlExporter {
    fn name(&self) -> &'static str {
        "stl"
    }
    fn export(&self, model: &CadModel, path: &Path) -> VizResult<()> {
        std::fs::write(path, write_stl_binary(model))?;
        Ok(())
    }
}

impl SceneExporter for GltfExporter {
    fn name(&self) -> &'static str {
        "gltf"
    }
    fn export(&self, model: &CadModel, path: &Path) -> VizResult<()> {
        write_gltf(model, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tpt_nova_viz_cad::{load_cad, CadMaterial, CadMesh, CadNode, CadParts, CadSource};
    use tpt_nova_viz_core::Mat4;

    fn triangle_model() -> CadModel {
        let mesh = CadMesh {
            vertices: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            normals: vec![Vec3::Z; 3],
            indices: vec![0, 1, 2],
            material_index: 0,
            transform: Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0)),
        };
        CadModel::from_parts(
            CadSource::Obj {
                path: "t.obj".into(),
            },
            CadParts {
                meshes: vec![mesh],
                materials: vec![CadMaterial::default_material()],
                nodes: vec![CadNode {
                    name: "t".into(),
                    parent: None,
                    children: vec![],
                    meshes: vec![0],
                }],
                metadata: Default::default(),
            },
        )
    }

    #[test]
    fn obj_applies_world_transform_and_stl_has_right_size() {
        let m = triangle_model();
        let obj = write_obj(&m);
        assert!(obj.contains("v 10 0 0"));
        assert!(obj.contains("f 1 2 3"));
        let stl = write_stl_binary(&m);
        assert_eq!(stl.len(), 84 + 50);
        assert_eq!(u32::from_le_bytes([stl[80], stl[81], stl[82], stl[83]]), 1);
    }

    #[test]
    fn gltf_round_trips_through_the_reader() {
        let m = triangle_model();
        let dir = std::env::temp_dir().join("tpt-nova-viz-gltf-export");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tri.gltf");
        write_gltf(&m, &path).unwrap();
        let back = load_cad(&path).unwrap();
        assert_eq!(back.triangle_count(), 1);
        let world_v = back.meshes[0].world_bounds();
        assert!((world_v.min.x - 10.0).abs() < 1e-5);
    }
}
