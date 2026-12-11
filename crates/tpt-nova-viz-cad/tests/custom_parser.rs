//! A worked example of adding a file format. `TriParser` reads a made-up text format, `.tri`, and
//! is registered with [`CadParserRegistry`]. `docs/extending.md` walks through this file.
//!
//! The format: one triangle per line, nine numbers (x y z for each of the three corners).
use std::path::Path;
use tpt_nova_viz_cad::{
    CadMaterial, CadMesh, CadMetadata, CadNode, CadParser, CadParserRegistry, CadParts, CadSource,
};
use tpt_nova_viz_core::{Mat4, Vec3, VizError, VizResult};

struct TriParser;

impl CadParser for TriParser {
    fn name(&self) -> &'static str {
        "tri"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["tri"]
    }

    fn parse_file(&self, path: &Path) -> VizResult<CadParts> {
        let text = std::fs::read_to_string(path)?;
        let mut vertices = Vec::new();
        for (line_no, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let numbers: Vec<f32> = line
                .split_whitespace()
                .map(str::parse)
                .collect::<Result<_, _>>()
                .map_err(|_| VizError::Format(format!("line {}: not numbers", line_no + 1)))?;
            if numbers.len() != 9 {
                return Err(VizError::Format(format!(
                    "line {}: expected 9 numbers, found {}",
                    line_no + 1,
                    numbers.len()
                )));
            }
            for corner in numbers.as_chunks::<3>().0 {
                vertices.push(Vec3::new(corner[0], corner[1], corner[2]));
            }
        }
        if vertices.is_empty() {
            return Err(VizError::Format("no triangles in the file".into()));
        }
        let indices: Vec<u32> = (0..vertices.len() as u32).collect();
        let normals = vec![Vec3::Z; vertices.len()];
        Ok(CadParts {
            meshes: vec![CadMesh {
                vertices,
                normals,
                indices,
                material_index: 0,
                transform: Mat4::IDENTITY,
            }],
            materials: vec![CadMaterial::default_material()],
            nodes: vec![CadNode {
                name: "tri".into(),
                parent: None,
                children: Vec::new(),
                meshes: vec![0],
            }],
            metadata: CadMetadata::default(),
        })
    }
}

#[test]
fn a_registered_parser_loads_its_own_extension() {
    let dir = std::env::temp_dir().join("tpt-nova-viz-custom-parser");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("one.tri");
    std::fs::write(&path, "0 0 0 1 0 0 0 1 0\n").unwrap();

    let mut registry = CadParserRegistry::default();
    registry.register(Box::new(TriParser));
    let model = registry.load(&path).unwrap();
    assert_eq!(model.triangle_count(), 1);
    assert!(matches!(
        model.source,
        CadSource::Custom { format: "tri", .. }
    ));

    // Without the registration the extension is refused, as before.
    assert!(CadParserRegistry::default().load(&path).is_err());

    // Malformed input is an error with a line number, not a panic.
    std::fs::write(&path, "0 0 0 x\n").unwrap();
    let err = registry.load(&path).unwrap_err().to_string();
    assert!(err.contains("line 1"), "{err}");
}
