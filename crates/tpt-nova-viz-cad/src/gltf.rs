// SPDX-License-Identifier: MIT OR Apache-2.0
//! glTF 2.0 and GLB reader: triangle primitives, node hierarchy, PBR metallic-roughness
//! materials, embedded (data URI), external and GLB-binary buffers.
use crate::{CadMaterial, CadMesh, CadMetadata, CadNode, CadParts, CadUnits};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use tpt_nova_viz_core::{Color, Mat4, Quat, Vec3, VizError, VizResult};

const GLB_MAGIC: &[u8; 4] = b"glTF";
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;

/// Decodes standard (RFC 4648) base64, ignoring whitespace and padding.
pub fn base64_decode(input: &str) -> VizResult<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for c in input.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return Err(VizError::Format("invalid base64 character".into())),
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

fn fmt_err(msg: impl Into<String>) -> VizError {
    VizError::Format(msg.into())
}

/// Decodes `%XX` escapes in a URI, so `my%20buffer.bin` names `my buffer.bin`. A malformed
/// escape is kept as written. Decoding happens before the safety checks, so an encoded `..`
/// (`%2e%2e`) or an encoded drive colon (`%3A`) is refused like the plain form.
pub(crate) fn percent_decode(uri: &str) -> String {
    let bytes = uri.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    // Bytes that are not UTF-8 cannot name a file we can match, so keep the text as written.
    String::from_utf8(out).unwrap_or_else(|_| uri.to_string())
}

/// Joins an external file reference (a glTF buffer URI or an OBJ `mtllib` name) to the model's
/// folder. Absolute paths, drive or scheme prefixes and `..` are refused, so a model cannot make
/// the loader read files outside its own folder.
pub(crate) fn join_relative(dir: &Path, uri: &str) -> VizResult<std::path::PathBuf> {
    use std::path::Component;
    let decoded = percent_decode(uri);
    let path = Path::new(&decoded);
    let escapes = decoded.contains(':')
        || path.has_root()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir));
    if escapes {
        return Err(fmt_err(format!(
            "external path {uri:?} must be a relative path inside the model's folder"
        )));
    }
    Ok(dir.join(path))
}

/// Parses a `.gltf` (JSON) or `.glb` (binary) file. `base_dir` resolves external buffers.
pub fn parse_gltf(bytes: &[u8], base_dir: Option<&Path>) -> VizResult<CadParts> {
    let (json_bytes, glb_bin): (&[u8], Option<&[u8]>) = if bytes.starts_with(GLB_MAGIC) {
        split_glb(bytes)?
    } else {
        (bytes, None)
    };
    let doc: Value =
        serde_json::from_slice(json_bytes).map_err(|e| fmt_err(format!("glTF JSON: {e}")))?;
    let buffers = load_buffers(&doc, base_dir, glb_bin)?;

    let mut parts = CadParts {
        metadata: read_metadata(&doc),
        ..Default::default()
    };

    let mut materials = read_materials(&doc);
    let mut default_material: Option<usize> = None;

    // Meshes are built per node instance so that each mesh carries its world transform.
    let gltf_nodes = doc["nodes"].as_array().cloned().unwrap_or_default();
    let mut node_map: HashMap<usize, usize> = HashMap::new();

    let roots: Vec<usize> = match doc["scenes"].as_array() {
        Some(scenes) if !scenes.is_empty() => {
            let s = doc["scene"].as_u64().unwrap_or(0) as usize;
            scenes
                .get(s)
                .and_then(|sc| sc["nodes"].as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_u64())
                        .map(|v| v as usize)
                        .collect()
                })
                .unwrap_or_default()
        }
        _ => {
            let mut is_child = vec![false; gltf_nodes.len()];
            for n in &gltf_nodes {
                for c in n["children"].as_array().into_iter().flatten() {
                    if let Some(i) = c.as_u64() {
                        if let Some(slot) = is_child.get_mut(i as usize) {
                            *slot = true;
                        }
                    }
                }
            }
            (0..gltf_nodes.len()).filter(|&i| !is_child[i]).collect()
        }
    };

    struct Walk<'a> {
        gltf_nodes: &'a [Value],
        doc: &'a Value,
        buffers: &'a [Vec<u8>],
    }
    /// Longest node chain accepted. A cycle or a very deep hierarchy stops here, instead of
    /// overflowing the stack.
    const MAX_NODE_DEPTH: usize = 256;
    /// Most node instances accepted. A DAG shared many times over can expand exponentially.
    const MAX_NODE_INSTANCES: usize = 1_000_000;

    #[allow(clippy::too_many_arguments)]
    fn visit(
        w: &Walk<'_>,
        gi: usize,
        depth: usize,
        parent_world: Mat4,
        parent_cad: Option<usize>,
        parts: &mut CadParts,
        materials: &mut Vec<CadMaterial>,
        default_material: &mut Option<usize>,
        node_map: &mut HashMap<usize, usize>,
    ) -> VizResult<()> {
        if depth > MAX_NODE_DEPTH {
            return Err(fmt_err(format!(
                "node hierarchy deeper than {MAX_NODE_DEPTH} (cycle or nesting too deep)"
            )));
        }
        if parts.nodes.len() >= MAX_NODE_INSTANCES {
            return Err(fmt_err(format!(
                "more than {MAX_NODE_INSTANCES} node instances"
            )));
        }
        let gn = w
            .gltf_nodes
            .get(gi)
            .ok_or_else(|| fmt_err(format!("node index {gi} out of range")))?;
        let local = local_matrix(gn)?;
        let world = parent_world * local;
        let cad_index = parts.nodes.len();
        parts.nodes.push(CadNode {
            name: gn["name"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("node{gi}")),
            parent: parent_cad,
            children: Vec::new(),
            meshes: Vec::new(),
        });
        node_map.insert(gi, cad_index);
        if let Some(p) = parent_cad {
            parts.nodes[p].children.push(cad_index);
        }
        if let Some(mesh_idx) = gn["mesh"].as_u64() {
            let mesh = &w.doc["meshes"][mesh_idx as usize];
            for prim in mesh["primitives"].as_array().into_iter().flatten() {
                let mode = prim["mode"].as_u64().unwrap_or(4);
                if mode != 4 {
                    return Err(VizError::Unsupported(format!("primitive mode {mode}")));
                }
                let attrs = &prim["attributes"];
                let pos_idx = attrs["POSITION"]
                    .as_u64()
                    .ok_or_else(|| fmt_err("primitive without POSITION"))?;
                let vertices = read_vec3(w.doc, w.buffers, pos_idx as usize)?;
                let normals = match attrs["NORMAL"].as_u64() {
                    Some(n) => read_vec3(w.doc, w.buffers, n as usize)?,
                    None => vec![Vec3::Z; vertices.len()],
                };
                // Shading reads one normal per vertex, so the counts must agree.
                if normals.len() != vertices.len() {
                    return Err(fmt_err("NORMAL count differs from POSITION count"));
                }
                let indices = match prim["indices"].as_u64() {
                    Some(i) => read_indices(w.doc, w.buffers, i as usize)?,
                    None => (0..vertices.len() as u32).collect(),
                };
                if indices.len() % 3 != 0 {
                    return Err(fmt_err("index count is not a multiple of 3"));
                }
                if indices.iter().any(|&i| i as usize >= vertices.len()) {
                    return Err(fmt_err("index out of range of POSITION"));
                }
                let material_index = match prim["material"].as_u64() {
                    Some(m) if (m as usize) < materials.len() => m as usize,
                    _ => *default_material.get_or_insert_with(|| {
                        materials.push(CadMaterial::default_material());
                        materials.len() - 1
                    }),
                };
                let mesh_index = parts.meshes.len();
                parts.meshes.push(CadMesh {
                    vertices,
                    normals,
                    indices,
                    material_index,
                    transform: world,
                });
                parts.nodes[cad_index].meshes.push(mesh_index);
            }
        }
        for child in gn["children"].as_array().into_iter().flatten() {
            if let Some(ci) = child.as_u64() {
                visit(
                    w,
                    ci as usize,
                    depth + 1,
                    world,
                    Some(cad_index),
                    parts,
                    materials,
                    default_material,
                    node_map,
                )?;
            }
        }
        Ok(())
    }

    let walk = Walk {
        gltf_nodes: &gltf_nodes,
        doc: &doc,
        buffers: &buffers,
    };
    for root in roots {
        visit(
            &walk,
            root,
            0,
            Mat4::IDENTITY,
            None,
            &mut parts,
            &mut materials,
            &mut default_material,
            &mut node_map,
        )?;
    }
    parts.materials = materials;
    Ok(parts)
}

fn split_glb(b: &[u8]) -> VizResult<(&[u8], Option<&[u8]>)> {
    if b.len() < 12 {
        return Err(fmt_err("GLB header truncated"));
    }
    let total = u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize;
    if total > b.len() {
        return Err(fmt_err("GLB length exceeds file size"));
    }
    let mut at = 12;
    let (mut json, mut bin) = (None, None);
    while at + 8 <= total {
        let len = u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
        let kind = u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap());
        let start = at + 8;
        let end = start
            .checked_add(len)
            .filter(|&e| e <= total)
            .ok_or_else(|| fmt_err("GLB chunk overflow"))?;
        match kind {
            CHUNK_JSON => json = Some(&b[start..end]),
            CHUNK_BIN => bin = Some(&b[start..end]),
            _ => {}
        }
        at = end;
    }
    Ok((json.ok_or_else(|| fmt_err("GLB has no JSON chunk"))?, bin))
}

fn load_buffers(
    doc: &Value,
    base_dir: Option<&Path>,
    glb_bin: Option<&[u8]>,
) -> VizResult<Vec<Vec<u8>>> {
    let mut out = Vec::new();
    for (i, b) in doc["buffers"].as_array().into_iter().flatten().enumerate() {
        let data = match b["uri"].as_str() {
            Some(uri) if uri.starts_with("data:") => {
                let comma = uri.find(',').ok_or_else(|| fmt_err("malformed data URI"))?;
                base64_decode(&uri[comma + 1..])?
            }
            Some(uri) => {
                let dir = base_dir.ok_or_else(|| {
                    VizError::Unsupported(format!(
                        "external buffer {uri:?} without a base directory"
                    ))
                })?;
                std::fs::read(join_relative(dir, uri)?)?
            }
            None if i == 0 => glb_bin
                .ok_or_else(|| fmt_err("buffer without uri and no GLB binary chunk"))?
                .to_vec(),
            None => return Err(fmt_err("buffer without uri")),
        };
        if let Some(len) = b["byteLength"].as_u64() {
            if (data.len() as u64) < len {
                return Err(fmt_err("buffer shorter than byteLength"));
            }
        }
        out.push(data);
    }
    Ok(out)
}

fn read_metadata(doc: &Value) -> CadMetadata {
    let mut m = CadMetadata::default();
    let asset = &doc["asset"];
    if let Some(g) = asset["generator"].as_str() {
        m.properties.insert("generator".into(), g.into());
    }
    if let Some(c) = asset["copyright"].as_str() {
        m.properties.insert("copyright".into(), c.into());
    }
    if let Some(extras) = asset["extras"].as_object() {
        for (k, v) in extras {
            let text = match v {
                Value::String(s) => s.clone(),
                Value::Number(_) | Value::Bool(_) => v.to_string(),
                _ => continue,
            };
            match k.as_str() {
                "author" => m.author = Some(text),
                "units" => {
                    if let Some(u) = CadUnits::parse(&text) {
                        m.units = u;
                    }
                }
                "created" => {
                    m.created = time::OffsetDateTime::parse(
                        &text,
                        &time::format_description::well_known::Rfc3339,
                    )
                    .ok();
                }
                _ => {
                    m.properties.insert(k.clone(), text);
                }
            }
        }
    }
    m
}

fn read_materials(doc: &Value) -> Vec<CadMaterial> {
    doc["materials"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, m)| {
            let pbr = &m["pbrMetallicRoughness"];
            let base = pbr["baseColorFactor"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|v| v.as_f64().unwrap_or(1.0) as f32)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_else(|| vec![0.8, 0.8, 0.8, 1.0]);
            CadMaterial {
                name: m["name"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("material{i}")),
                diffuse: Color::rgba(
                    base.first().copied().unwrap_or(0.8),
                    base.get(1).copied().unwrap_or(0.8),
                    base.get(2).copied().unwrap_or(0.8),
                    base.get(3).copied().unwrap_or(1.0),
                ),
                specular: Color::rgb(0.04, 0.04, 0.04),
                roughness: pbr["roughnessFactor"].as_f64().unwrap_or(1.0) as f32,
                metallic: pbr["metallicFactor"].as_f64().unwrap_or(1.0) as f32,
                double_lit: false,
            }
        })
        .collect()
}

fn local_matrix(n: &Value) -> VizResult<Mat4> {
    if let Some(m) = n["matrix"].as_array() {
        let f: Vec<f32> = m.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect();
        if f.len() != 16 {
            return Err(fmt_err("node matrix must have 16 elements"));
        }
        return Ok(Mat4::from_cols_array(&[
            f[0], f[1], f[2], f[3], f[4], f[5], f[6], f[7], f[8], f[9], f[10], f[11], f[12], f[13],
            f[14], f[15],
        ]));
    }
    let v3 = |key: &str, def: [f32; 3]| -> [f32; 3] {
        n[key]
            .as_array()
            .map(|a| {
                let g = |i: usize| a.get(i).and_then(Value::as_f64).unwrap_or(def[i] as f64) as f32;
                [g(0), g(1), g(2)]
            })
            .unwrap_or(def)
    };
    let t = v3("translation", [0.0; 3]);
    let s = v3("scale", [1.0; 3]);
    let r = n["rotation"]
        .as_array()
        .map(|a| {
            let g = |i: usize| {
                a.get(i)
                    .and_then(Value::as_f64)
                    .unwrap_or(if i == 3 { 1.0 } else { 0.0 }) as f32
            };
            Quat::from_xyzw(g(0), g(1), g(2), g(3)).normalize()
        })
        .unwrap_or(Quat::IDENTITY);
    Ok(Mat4::from_scale_rotation_translation(
        Vec3::from_array(s),
        r,
        Vec3::from_array(t),
    ))
}

struct View<'a> {
    bytes: &'a [u8],
    stride: usize,
    offset: usize,
    count: usize,
}

fn accessor_view<'a>(
    doc: &Value,
    buffers: &'a [Vec<u8>],
    accessor: usize,
    elem_size: usize,
) -> VizResult<View<'a>> {
    let a = &doc["accessors"][accessor];
    if a.is_null() {
        return Err(fmt_err(format!("accessor {accessor} missing")));
    }
    if a.get("sparse").is_some() {
        return Err(VizError::Unsupported("sparse accessors".into()));
    }
    let count = usize::try_from(
        a["count"]
            .as_u64()
            .ok_or_else(|| fmt_err("accessor without count"))?,
    )
    .map_err(|_| fmt_err("accessor count too large"))?;
    let bv_index = a["bufferView"]
        .as_u64()
        .ok_or_else(|| VizError::Unsupported("accessor without bufferView".into()))?
        as usize;
    let bv = &doc["bufferViews"][bv_index];
    let buf = bv["buffer"]
        .as_u64()
        .ok_or_else(|| fmt_err("bufferView without buffer"))? as usize;
    let data = buffers
        .get(buf)
        .ok_or_else(|| fmt_err("buffer index out of range"))?;
    let json_usize = |v: &Value| -> VizResult<usize> {
        usize::try_from(v.as_u64().unwrap_or(0)).map_err(|_| fmt_err("offset too large"))
    };
    let stride = match bv.get("byteStride") {
        Some(s) => json_usize(s)?,
        None => elem_size,
    };
    if stride < elem_size {
        return Err(fmt_err("byteStride smaller than element"));
    }
    let view_start = json_usize(&bv["byteOffset"])?;
    let offset = view_start
        .checked_add(json_usize(&a["byteOffset"])?)
        .ok_or_else(|| fmt_err("accessor offset overflows"))?;
    // Index of the last byte this accessor reads, plus one. Every step is checked, because the
    // header values come from the file.
    let needed = if count == 0 {
        offset
    } else {
        stride
            .checked_mul(count - 1)
            .and_then(|s| s.checked_add(offset))
            .and_then(|s| s.checked_add(elem_size))
            .ok_or_else(|| fmt_err("accessor extent overflows"))?
    };
    if count > 0 {
        if needed > data.len() {
            return Err(fmt_err("accessor exceeds buffer"));
        }
        if let Some(len) = bv["byteLength"].as_u64() {
            let view_end = (view_start as u64).saturating_add(len);
            if needed as u64 > view_end {
                return Err(fmt_err("accessor exceeds its bufferView"));
            }
        }
    }
    Ok(View {
        bytes: data,
        stride,
        offset,
        count,
    })
}

fn read_vec3(doc: &Value, buffers: &[Vec<u8>], accessor: usize) -> VizResult<Vec<Vec3>> {
    if doc["accessors"][accessor]["componentType"].as_u64() != Some(5126)
        || doc["accessors"][accessor]["type"].as_str() != Some("VEC3")
    {
        return Err(VizError::Unsupported(
            "only float VEC3 attributes are supported".into(),
        ));
    }
    let v = accessor_view(doc, buffers, accessor, 12)?;
    Ok((0..v.count)
        .map(|i| {
            let at = v.offset + i * v.stride;
            let f = |k: usize| {
                f32::from_le_bytes(v.bytes[at + 4 * k..at + 4 * k + 4].try_into().unwrap())
            };
            Vec3::new(f(0), f(1), f(2))
        })
        .collect())
}

fn read_indices(doc: &Value, buffers: &[Vec<u8>], accessor: usize) -> VizResult<Vec<u32>> {
    let ct = doc["accessors"][accessor]["componentType"]
        .as_u64()
        .unwrap_or(0);
    let size = match ct {
        5121 => 1,
        5123 => 2,
        5125 => 4,
        _ => return Err(VizError::Unsupported(format!("index component type {ct}"))),
    };
    let v = accessor_view(doc, buffers, accessor, size)?;
    Ok((0..v.count)
        .map(|i| {
            let at = v.offset + i * v.stride;
            match size {
                1 => v.bytes[at] as u32,
                2 => u16::from_le_bytes([v.bytes[at], v.bytes[at + 1]]) as u32,
                _ => u32::from_le_bytes(v.bytes[at..at + 4].try_into().unwrap()),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_references_stay_inside_the_model_folder() {
        let dir = Path::new("models");
        assert!(join_relative(dir, "part.bin").is_ok());
        assert!(join_relative(dir, "sub/part.bin").is_ok());
        assert!(join_relative(dir, "../secret.bin").is_err());
        assert!(join_relative(dir, "sub/../../secret.bin").is_err());
        assert!(join_relative(dir, "/etc/passwd").is_err());
        assert!(join_relative(dir, "C:/Windows/win.ini").is_err());
        assert!(join_relative(dir, "file:///etc/passwd").is_err());
    }

    #[test]
    fn percent_encoded_references_are_decoded_then_checked() {
        let dir = Path::new("models");
        assert_eq!(percent_decode("my%20buffer.bin"), "my buffer.bin");
        // Malformed escapes are kept as written.
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("bad%zz"), "bad%zz");
        assert_eq!(
            join_relative(dir, "my%20buffer.bin").unwrap(),
            dir.join("my buffer.bin")
        );
        // Encoded traversal, root and drive forms are refused like the plain ones.
        assert!(join_relative(dir, "%2e%2e/secret.bin").is_err());
        assert!(join_relative(dir, "%2F%2Fetc%2Fpasswd").is_err());
        assert!(join_relative(dir, "C%3A/Windows/win.ini").is_err());
    }

    /// A one-primitive glTF whose POSITION accessor has `count` VEC3 values, read from a view of
    /// `view_len` bytes of a 12-byte buffer (base64 "AAAA…" is zero bytes).
    fn one_accessor_gltf(count: u64, view_len: u64) -> Vec<u8> {
        format!(
            r#"{{"asset":{{"version":"2.0"}},
            "buffers":[{{"byteLength":12,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAA"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":{view_len}}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":{count},"type":"VEC3"}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
            "nodes":[{{"mesh":0}}],"scenes":[{{"nodes":[0]}}]}}"#
        )
        .into_bytes()
    }

    #[test]
    fn oversized_or_out_of_view_accessors_are_errors() {
        assert!(parse_gltf(&one_accessor_gltf(u32::MAX as u64, 12), None).is_err());
        assert!(parse_gltf(&one_accessor_gltf(u64::MAX, 12), None).is_err());
        // One VEC3 needs 12 bytes, but the view only covers 4.
        assert!(parse_gltf(&one_accessor_gltf(1, 4), None).is_err());
    }

    #[test]
    fn well_formed_accessor_still_loads() {
        // 36 zero bytes as base64 (48 'A's): three vertices and one degenerate triangle.
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},
            "buffers":[{{"byteLength":36,"uri":"data:application/octet-stream;base64,{}"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
            "nodes":[{{"mesh":0}}],"scenes":[{{"nodes":[0]}}]}}"#,
            "A".repeat(48)
        );
        let parts = parse_gltf(json.as_bytes(), None).unwrap();
        assert_eq!(parts.meshes[0].vertices.len(), 3);
    }

    #[test]
    fn self_referencing_node_is_an_error_not_a_stack_overflow() {
        let json =
            br#"{"asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],"nodes":[{"children":[0]}]}"#;
        assert!(parse_gltf(json, None).is_err());
    }

    #[test]
    fn base64_known_vectors() {
        assert_eq!(base64_decode("").unwrap(), b"");
        assert_eq!(base64_decode("Zg==").unwrap(), b"f");
        assert_eq!(base64_decode("Zm9vYmFy").unwrap(), b"foobar");
        assert!(base64_decode("!!").is_err());
    }
}
