// SPDX-License-Identifier: MIT OR Apache-2.0
//! STL reader (binary and ASCII). Each facet becomes three unshared vertices so that
//! normals stay flat, as STL specifies.
use crate::{CadMaterial, CadMesh, CadNode, CadParts};
use tpt_nova_viz_core::{Mat4, Vec3, VizError, VizResult};

struct Facet {
    normal: Vec3,
    verts: [Vec3; 3],
}

/// Parses an STL file, detecting binary by its length (`84 + 50 * n` bytes) before
/// falling back to ASCII.
pub fn parse_stl(bytes: &[u8]) -> VizResult<CadParts> {
    let facets = if is_binary(bytes) {
        parse_binary(bytes)?
    } else {
        parse_ascii(bytes)?
    };
    Ok(build(facets))
}

fn is_binary(b: &[u8]) -> bool {
    if b.len() < 84 {
        return false;
    }
    // Computed in u64: `84 + 50 * n` overflows a 32-bit usize (wasm32) for large `n`.
    let n = u32::from_le_bytes([b[80], b[81], b[82], b[83]]) as u64;
    b.len() as u64 == 84 + 50 * n
}

fn read_vec(b: &[u8], at: usize) -> Vec3 {
    let f = |i: usize| f32::from_le_bytes(b[at + 4 * i..at + 4 * i + 4].try_into().unwrap());
    Vec3::new(f(0), f(1), f(2))
}

fn parse_binary(b: &[u8]) -> VizResult<Vec<Facet>> {
    let n = u32::from_le_bytes([b[80], b[81], b[82], b[83]]) as usize;
    Ok((0..n)
        .map(|i| {
            let base = 84 + 50 * i;
            Facet {
                normal: read_vec(b, base),
                verts: [
                    read_vec(b, base + 12),
                    read_vec(b, base + 24),
                    read_vec(b, base + 36),
                ],
            }
        })
        .collect())
}

fn parse_ascii(b: &[u8]) -> VizResult<Vec<Facet>> {
    let text = std::str::from_utf8(b)
        .map_err(|_| VizError::Format("STL is neither valid binary nor UTF-8 text".into()))?;
    let mut facets = Vec::new();
    let mut normal = Vec3::ZERO;
    let mut verts: Vec<Vec3> = Vec::with_capacity(3);
    for line in text.lines() {
        let mut tok = line.split_whitespace();
        match tok.next() {
            Some("facet") => {
                // "facet normal nx ny nz"
                tok.next();
                normal = parse_three(tok, line)?;
                verts.clear();
            }
            Some("vertex") => {
                verts.push(parse_three(tok, line)?);
            }
            Some("endfacet") => {
                if verts.len() != 3 {
                    return Err(VizError::Format("facet does not have 3 vertices".into()));
                }
                facets.push(Facet {
                    normal,
                    verts: [verts[0], verts[1], verts[2]],
                });
            }
            _ => {}
        }
    }
    if facets.is_empty() {
        return Err(VizError::Format("no facets found in ASCII STL".into()));
    }
    Ok(facets)
}

fn parse_three<'a>(mut tok: impl Iterator<Item = &'a str>, line: &str) -> VizResult<Vec3> {
    let mut v = [0.0f32; 3];
    for c in v.iter_mut() {
        *c = tok
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| VizError::Format(format!("bad STL line: {line:?}")))?;
    }
    Ok(Vec3::from_array(v))
}

fn build(facets: Vec<Facet>) -> CadParts {
    let mut vertices = Vec::with_capacity(facets.len() * 3);
    let mut normals = Vec::with_capacity(facets.len() * 3);
    let mut indices = Vec::with_capacity(facets.len() * 3);
    for f in &facets {
        // Recompute the normal when the file's value is zero or missing.
        let n = if f.normal.length_squared() > 0.0 {
            f.normal.normalize()
        } else {
            (f.verts[1] - f.verts[0])
                .cross(f.verts[2] - f.verts[0])
                .try_normalize()
                .unwrap_or(Vec3::Z)
        };
        for v in f.verts {
            indices.push(vertices.len() as u32);
            vertices.push(v);
            normals.push(n);
        }
    }
    CadParts {
        meshes: vec![CadMesh {
            vertices,
            normals,
            indices,
            material_index: 0,
            transform: Mat4::IDENTITY,
        }],
        materials: vec![CadMaterial::default_material()],
        nodes: vec![CadNode {
            name: "stl".into(),
            parent: None,
            children: Vec::new(),
            meshes: vec![0],
        }],
        metadata: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_and_binary_agree() {
        let ascii = b"solid t\n facet normal 0 0 1\n  outer loop\n   vertex 0 0 0\n   vertex 1 0 0\n   vertex 0 1 0\n  endloop\n endfacet\nendsolid t\n";
        let a = parse_stl(ascii).unwrap();
        assert_eq!(a.meshes[0].triangle_count(), 1);

        let mut bin = vec![0u8; 84];
        bin[80..84].copy_from_slice(&1u32.to_le_bytes());
        let mut rec = Vec::new();
        for f in [
            0.0f32, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0,
        ] {
            rec.extend_from_slice(&f.to_le_bytes());
        }
        rec.extend_from_slice(&[0, 0]);
        bin.extend_from_slice(&rec);
        let b = parse_stl(&bin).unwrap();
        assert_eq!(a.meshes[0].vertices, b.meshes[0].vertices);
        assert_eq!(b.meshes[0].normals[0], Vec3::Z);
    }

    #[test]
    fn empty_ascii_is_rejected() {
        assert!(parse_stl(b"solid nothing\nendsolid nothing\n").is_err());
    }

    #[test]
    fn huge_facet_count_with_short_body_is_not_binary() {
        // The header claims u32::MAX facets but the body is empty. Before the fix the
        // expected length overflowed a 32-bit usize on wasm32; it must now just be
        // "not binary", without a panic or an out-of-bounds read.
        let mut b = vec![0u8; 84];
        b[80..84].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(!is_binary(&b));
        assert!(parse_stl(&b).is_err());
    }
}
