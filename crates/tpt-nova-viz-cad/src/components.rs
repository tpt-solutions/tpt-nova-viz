// SPDX-License-Identifier: MIT OR Apache-2.0
use std::collections::HashMap;
use std::path::PathBuf;
use tpt_nova_ecs::Component;
use tpt_nova_viz_core::{widen, Aabb, Color, Mat4, Vec3};

/// Where a model came from.
#[derive(Debug, Clone, PartialEq)]
pub enum CadSource {
    Step {
        path: PathBuf,
    },
    Ifc {
        path: PathBuf,
    },
    Obj {
        path: PathBuf,
    },
    Gltf {
        path: PathBuf,
    },
    Stl {
        path: PathBuf,
    },
    /// A file read by a parser added with [`crate::CadParserRegistry::register`]. `format` is the
    /// parser's name.
    Custom {
        format: &'static str,
        path: PathBuf,
    },
}

/// Triangle mesh in its local space, placed in the model by `transform`.
#[derive(Debug, Clone, PartialEq)]
pub struct CadMesh {
    pub vertices: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub indices: Vec<u32>,
    pub material_index: usize,
    pub transform: Mat4,
}

impl CadMesh {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// World-space bounds (transform applied in double precision).
    pub fn world_bounds(&self) -> Aabb {
        let m = widen(self.transform);
        Aabb::from_points(
            self.vertices
                .iter()
                .map(|v| m.transform_point3(v.as_dvec3())),
        )
    }
}

/// Surface appearance. `roughness` and `metallic` are in `0..=1`.
#[derive(Debug, Clone, PartialEq)]
pub struct CadMaterial {
    pub name: String,
    pub diffuse: Color,
    pub specular: Color,
    pub roughness: f32,
    pub metallic: f32,
    /// Lights both faces of a surface alike, so a face the light does not reach is not left
    /// at ambient only. Used for surfaces that are open to the light from either side, such as
    /// a section cap. Off for ordinary materials.
    pub double_lit: bool,
}

impl CadMaterial {
    pub fn default_material() -> Self {
        Self {
            name: "default".into(),
            diffuse: Color::rgb(0.8, 0.8, 0.8),
            specular: Color::rgb(0.04, 0.04, 0.04),
            roughness: 0.5,
            metallic: 0.0,
            double_lit: false,
        }
    }
}

/// Length unit a model is authored in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CadUnits {
    Millimeters,
    Centimeters,
    #[default]
    Meters,
    Inches,
    Feet,
}

impl CadUnits {
    /// Size of one unit in metres.
    pub fn meters_per_unit(self) -> f64 {
        match self {
            CadUnits::Millimeters => 0.001,
            CadUnits::Centimeters => 0.01,
            CadUnits::Meters => 1.0,
            CadUnits::Inches => 0.0254,
            CadUnits::Feet => 0.3048,
        }
    }

    /// Parses common spellings (`mm`, `millimeters`, `in`, ...). Case-insensitive.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => {
                Some(CadUnits::Millimeters)
            }
            "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => {
                Some(CadUnits::Centimeters)
            }
            "m" | "meter" | "meters" | "metre" | "metres" => Some(CadUnits::Meters),
            "in" | "inch" | "inches" => Some(CadUnits::Inches),
            "ft" | "foot" | "feet" => Some(CadUnits::Feet),
            _ => None,
        }
    }

    /// Converts `value` from `self` to `to`.
    pub fn convert(self, value: f64, to: CadUnits) -> f64 {
        value * self.meters_per_unit() / to.meters_per_unit()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CadMetadata {
    pub author: Option<String>,
    pub created: Option<time::OffsetDateTime>,
    pub units: CadUnits,
    pub properties: HashMap<String, String>,
    /// Problems that did not stop the load, such as a material library that is not on disk.
    pub warnings: Vec<String>,
}

/// One assembly node: a part (with meshes) or a sub-assembly (with children).
#[derive(Debug, Clone, PartialEq)]
pub struct CadNode {
    pub name: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// Indices into [`CadModel::meshes`] that belong to this node.
    pub meshes: Vec<usize>,
}

/// Parsed content before it is attached to an entity.
#[derive(Debug, Clone, Default)]
pub struct CadParts {
    pub meshes: Vec<CadMesh>,
    pub materials: Vec<CadMaterial>,
    pub nodes: Vec<CadNode>,
    pub metadata: CadMetadata,
}

/// A loaded CAD model component.
#[derive(Debug, Clone)]
pub struct CadModel {
    pub source: CadSource,
    pub meshes: Vec<CadMesh>,
    pub materials: Vec<CadMaterial>,
    pub metadata: CadMetadata,
    pub bounds: Aabb,
    pub nodes: Vec<CadNode>,
}

impl Component for CadModel {}

impl CadModel {
    pub fn from_parts(source: CadSource, parts: CadParts) -> Self {
        let bounds = parts
            .meshes
            .iter()
            .fold(Aabb::EMPTY, |acc, m| acc.union(&m.world_bounds()));
        Self {
            source,
            meshes: parts.meshes,
            materials: parts.materials,
            metadata: parts.metadata,
            bounds,
            nodes: parts.nodes,
        }
    }

    /// Nodes without a parent.
    pub fn root_nodes(&self) -> impl Iterator<Item = usize> + '_ {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.parent.is_none())
            .map(|(i, _)| i)
    }

    /// Node index owning each mesh, or `None` for meshes not referenced by any node.
    pub fn mesh_owners(&self) -> Vec<Option<usize>> {
        let mut owners = vec![None; self.meshes.len()];
        for (i, node) in self.nodes.iter().enumerate() {
            for &m in &node.meshes {
                if let Some(slot) = owners.get_mut(m) {
                    *slot = Some(i);
                }
            }
        }
        owners
    }

    pub fn triangle_count(&self) -> usize {
        self.meshes.iter().map(CadMesh::triangle_count).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_conversion() {
        assert!((CadUnits::Inches.convert(1.0, CadUnits::Millimeters) - 25.4).abs() < 1e-12);
        assert!((CadUnits::Millimeters.convert(2500.0, CadUnits::Meters) - 2.5).abs() < 1e-12);
        assert_eq!(CadUnits::parse("MM"), Some(CadUnits::Millimeters));
        assert_eq!(CadUnits::parse("furlong"), None);
    }
}
