// SPDX-License-Identifier: MIT OR Apache-2.0
//! Isosurface extraction by marching tetrahedra.
//!
//! Each voxel is split into six tetrahedra that share the cell's main diagonal, so neighbouring
//! cells agree on their shared faces and the surface is closed wherever it does not reach the
//! volume boundary. The method needs no lookup tables, at the cost of more triangles than
//! marching cubes would produce.
//!
//! Samples at or above the iso value count as inside. Triangles are oriented so their normals
//! point toward the outside (values below the iso value).
use crate::Volume;
use std::collections::HashMap;
use tpt_nova_viz_core::DVec3;

/// Triangle mesh produced by [`extract_isosurface`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IsoMesh {
    pub vertices: Vec<DVec3>,
    /// Three indices per triangle.
    pub indices: Vec<u32>,
}

impl IsoMesh {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Area-weighted unit vertex normals.
    pub fn vertex_normals(&self) -> Vec<DVec3> {
        let mut normals = vec![DVec3::ZERO; self.vertices.len()];
        for t in self.indices.as_chunks::<3>().0.iter() {
            let (a, b, c) = (
                self.vertices[t[0] as usize],
                self.vertices[t[1] as usize],
                self.vertices[t[2] as usize],
            );
            let n = (b - a).cross(c - a);
            for &i in t {
                normals[i as usize] += n;
            }
        }
        for n in &mut normals {
            *n = n.normalize_or_zero();
        }
        normals
    }

    /// Signed volume enclosed by the mesh (positive when the normals point outward).
    pub fn signed_volume(&self) -> f64 {
        self.indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let a = self.vertices[t[0] as usize];
                let b = self.vertices[t[1] as usize];
                let c = self.vertices[t[2] as usize];
                a.dot(b.cross(c)) / 6.0
            })
            .sum()
    }
}

/// Cube corners as offsets from the cell origin.
const CORNERS: [[usize; 3]; 8] = [
    [0, 0, 0],
    [1, 0, 0],
    [1, 1, 0],
    [0, 1, 0],
    [0, 0, 1],
    [1, 0, 1],
    [1, 1, 1],
    [0, 1, 1],
];

/// Six tetrahedra around the main diagonal (corner 0 to corner 6).
const TETS: [[usize; 4]; 6] = [
    [0, 5, 1, 6],
    [0, 1, 2, 6],
    [0, 2, 3, 6],
    [0, 3, 7, 6],
    [0, 7, 4, 6],
    [0, 4, 5, 6],
];

#[derive(Clone, Copy)]
struct Corner {
    grid: usize,
    pos: DVec3,
    value: f32,
}

struct Builder {
    mesh: IsoMesh,
    /// Edge (lower grid index, higher grid index) to the vertex created on it.
    edges: HashMap<(usize, usize), u32>,
    iso: f32,
}

impl Builder {
    fn edge_vertex(&mut self, a: Corner, b: Corner) -> u32 {
        let (lo, hi) = if a.grid < b.grid { (a, b) } else { (b, a) };
        let key = (lo.grid, hi.grid);
        if let Some(&i) = self.edges.get(&key) {
            return i;
        }
        // Both corners share one formula so the point is identical from either cell.
        let t = (lo.value - self.iso) as f64 / (lo.value - hi.value) as f64;
        let p = lo.pos + (hi.pos - lo.pos) * t;
        let i = self.mesh.vertices.len() as u32;
        self.mesh.vertices.push(p);
        self.edges.insert(key, i);
        i
    }

    fn polygonise(&mut self, tet: [Corner; 4], inside_centroid: DVec3, outside_centroid: DVec3) {
        let inside: Vec<usize> = (0..4).filter(|&i| tet[i].value >= self.iso).collect();
        let outside: Vec<usize> = (0..4).filter(|&i| tet[i].value < self.iso).collect();
        match inside.len() {
            // One corner on its own side: the surface cuts its three edges, one triangle.
            1 | 3 => {
                let lone = if inside.len() == 1 {
                    inside[0]
                } else {
                    outside[0]
                };
                let mut e = [0u32; 3];
                for (k, o) in (0..4).filter(|&i| i != lone).enumerate() {
                    e[k] = self.edge_vertex(tet[lone], tet[o]);
                }
                self.push_triangle(e[0], e[1], e[2], inside_centroid, outside_centroid);
            }
            // Two corners on each side: the surface cuts four edges, forming a quad.
            2 => {
                let (a, b) = (inside[0], inside[1]);
                let (c, d) = (outside[0], outside[1]);
                let ac = self.edge_vertex(tet[a], tet[c]);
                let ad = self.edge_vertex(tet[a], tet[d]);
                let bd = self.edge_vertex(tet[b], tet[d]);
                let bc = self.edge_vertex(tet[b], tet[c]);
                self.push_triangle(ac, ad, bd, inside_centroid, outside_centroid);
                self.push_triangle(ac, bd, bc, inside_centroid, outside_centroid);
            }
            _ => {}
        }
    }

    fn push_triangle(&mut self, a: u32, b: u32, c: u32, inside: DVec3, outside: DVec3) {
        let (pa, pb, pc) = (
            self.mesh.vertices[a as usize],
            self.mesh.vertices[b as usize],
            self.mesh.vertices[c as usize],
        );
        let n = (pb - pa).cross(pc - pa);
        if n.length_squared() == 0.0 {
            return;
        }
        // Orient toward the outside: the side with values below the iso value.
        if n.dot(outside - inside) < 0.0 {
            self.mesh.indices.extend_from_slice(&[a, c, b]);
        } else {
            self.mesh.indices.extend_from_slice(&[a, b, c]);
        }
    }
}

/// Extracts the surface where the volume crosses `iso`.
///
/// Returns an empty mesh when the volume has fewer than two samples along any axis, or when
/// every sample is on the same side of `iso`.
pub fn extract_isosurface(volume: &Volume, iso: f32) -> IsoMesh {
    let [nx, ny, nz] = volume.dims;
    let mut builder = Builder {
        mesh: IsoMesh::default(),
        edges: HashMap::new(),
        iso,
    };
    if nx < 2 || ny < 2 || nz < 2 {
        return builder.mesh;
    }
    let grid = |x: usize, y: usize, z: usize| x + nx * (y + ny * z);
    let s = volume.spacing;
    for z in 0..nz - 1 {
        for y in 0..ny - 1 {
            for x in 0..nx - 1 {
                let mut corners = [Corner {
                    grid: 0,
                    pos: DVec3::ZERO,
                    value: 0.0,
                }; 8];
                for (c, o) in CORNERS.iter().enumerate() {
                    let (cx, cy, cz) = (x + o[0], y + o[1], z + o[2]);
                    corners[c] = Corner {
                        grid: grid(cx, cy, cz),
                        pos: DVec3::new(cx as f64 * s.x, cy as f64 * s.y, cz as f64 * s.z),
                        value: volume.data[grid(cx, cy, cz)],
                    };
                }
                for tet in TETS {
                    let tc = tet.map(|i| corners[i]);
                    let (inside_sum, inside_n, out_sum, out_n) = tc.iter().fold(
                        (DVec3::ZERO, 0usize, DVec3::ZERO, 0usize),
                        |(is, inn, os, outn), c| {
                            if c.value >= iso {
                                (is + c.pos, inn + 1, os, outn)
                            } else {
                                (is, inn, os + c.pos, outn + 1)
                            }
                        },
                    );
                    if inside_n == 0 || out_n == 0 {
                        continue;
                    }
                    let inside_centroid = inside_sum / inside_n as f64;
                    let outside_centroid = out_sum / out_n as f64;
                    builder.polygonise(tc, inside_centroid, outside_centroid);
                }
            }
        }
    }
    builder.mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn sphere_volume(n: usize, centre: f64, radius: f64) -> Volume {
        let mut data = Vec::with_capacity(n * n * n);
        for z in 0..n {
            for y in 0..n {
                for x in 0..n {
                    let p = DVec3::new(x as f64, y as f64, z as f64);
                    data.push((radius - (p - DVec3::splat(centre)).length()) as f32);
                }
            }
        }
        Volume::new([n; 3], DVec3::ONE, data).unwrap()
    }

    #[test]
    fn sphere_surface_is_closed_and_outward() {
        let (centre, radius) = (11.5, 7.0);
        let mesh = extract_isosurface(&sphere_volume(24, centre, radius), 0.0);
        assert!(mesh.triangle_count() > 100);

        // Every vertex lies near the true sphere (linear interpolation error is below one voxel).
        for v in &mesh.vertices {
            let r = (*v - DVec3::splat(centre)).length();
            assert!((r - radius).abs() < 0.9, "vertex at radius {r}");
        }

        // Closed manifold: every undirected edge is shared by exactly two triangles.
        let mut edge_count: HashMap<(u32, u32), u32> = HashMap::new();
        for t in mesh.indices.as_chunks::<3>().0.iter() {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                *edge_count.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        assert!(edge_count.values().all(|&c| c == 2), "mesh is not closed");

        // Outward orientation gives a positive enclosed volume close to 4/3 pi r^3.
        let expected = 4.0 / 3.0 * std::f64::consts::PI * radius.powi(3);
        let vol = mesh.signed_volume();
        assert!(vol > 0.0, "normals point inward");
        assert!(
            (vol - expected).abs() / expected < 0.05,
            "volume {vol} vs {expected}"
        );
    }

    #[test]
    fn plane_lies_exactly_on_interpolated_iso_value() {
        // Values ramp along x, so the iso value 2.5 sits halfway between samples 2 and 3.
        let n = 6;
        let data: Vec<f32> = (0..n * n * n).map(|i| (i % n) as f32).collect();
        let vol = Volume::new([n; 3], DVec3::new(1.0, 2.0, 0.5), data).unwrap();
        let mesh = extract_isosurface(&vol, 2.5);
        assert!(!mesh.vertices.is_empty());
        for v in &mesh.vertices {
            assert!((v.x - 2.5).abs() < 1e-12, "x = {}", v.x);
        }
        // Normals point toward decreasing values, i.e. toward -x.
        for n in mesh.vertex_normals() {
            assert!(n.x < -0.99, "normal {n:?}");
        }
    }

    #[test]
    fn no_surface_when_all_samples_share_a_side() {
        let vol = Volume::new([3, 3, 3], DVec3::ONE, vec![1.0; 27]).unwrap();
        assert_eq!(extract_isosurface(&vol, 5.0).triangle_count(), 0);
        assert_eq!(extract_isosurface(&vol, 0.0).triangle_count(), 0);
    }

    #[test]
    fn degenerate_volumes_return_empty_mesh() {
        let vol = Volume::new([1, 4, 4], DVec3::ONE, [0.0f32, 1.0, 2.0, 3.0].repeat(4)).unwrap();
        assert_eq!(extract_isosurface(&vol, 0.5).triangle_count(), 0);
    }
}
