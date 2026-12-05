// SPDX-License-Identifier: MIT OR Apache-2.0
use std::path::Path;
use std::time::{Duration, Instant};
use tpt_nova_ecs::World;
use tpt_nova_viz_cad::*;
use tpt_nova_viz_core::{Aabb, Color, DVec3, FrameTime, Vec3};

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn golden_obj_cube_with_mtl_and_metadata() {
    let model = load_cad(&fixture("cube.obj")).unwrap();
    assert_eq!(model.triangle_count(), 12);
    assert_eq!(model.bounds, Aabb::new(DVec3::ZERO, DVec3::ONE));
    let steel = model.materials.iter().find(|m| m.name == "steel").unwrap();
    assert!((steel.diffuse.r - 0.6).abs() < 1e-6);
    assert_eq!(
        model.metadata.properties.get("author").map(String::as_str),
        Some("TPT Test")
    );
    assert_eq!(model.metadata.units, CadUnits::Meters);
    assert!(matches!(model.source, CadSource::Obj { .. }));
}

#[test]
fn gltf_hierarchy_transforms_and_metadata() {
    let model = load_cad(&fixture("plate.gltf")).unwrap();
    assert_eq!(model.nodes.len(), 2);
    let root = model.root_nodes().next().unwrap();
    assert_eq!(model.nodes[root].name, "assembly");
    let child = model.nodes[root].children[0];
    assert_eq!(model.nodes[child].name, "plate");
    // Translation of parent (10,0,0) composed with child (0,0,5).
    let b = model.meshes[model.nodes[child].meshes[0]].world_bounds();
    assert!(
        (b.min - DVec3::new(10.0, 0.0, 5.0)).length() < 1e-6,
        "{:?}",
        b
    );
    assert_eq!(model.metadata.units, CadUnits::Millimeters);
    assert_eq!(model.metadata.author.as_deref(), Some("Test Author"));
    let created = model.metadata.created.unwrap();
    assert_eq!(created.unix_timestamp(), 1_767_323_045); // 2026-01-02T03:04:05Z
    assert_eq!(
        model.metadata.properties.get("project").map(String::as_str),
        Some("bridge-7")
    );
    assert_eq!(model.materials[0].name, "steel");
    assert!((model.materials[0].metallic - 1.0).abs() < 1e-6);
}

#[test]
fn glb_container_round_trip() {
    // Build a GLB from the fixture's JSON and binary buffer.
    let json_text = std::fs::read_to_string(fixture("plate.gltf")).unwrap();
    let mut json: serde_json_value::Value = serde_json_value::from_str(&json_text);
    json.strip_uri();
    let json_bytes = json.to_bytes_padded();
    let bin: Vec<u8> = {
        let mut v = Vec::new();
        for f in [0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            v.extend_from_slice(&f.to_le_bytes());
        }
        for i in [0u16, 1, 2] {
            v.extend_from_slice(&i.to_le_bytes());
        }
        v.extend_from_slice(&[0, 0]);
        v
    };
    let mut glb = Vec::new();
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);
    let parts = parse_gltf(&glb, None).unwrap();
    assert_eq!(parts.meshes[0].triangle_count(), 1);
    assert_eq!(parts.meshes[0].vertices[1], Vec3::new(1.0, 0.0, 0.0));
}

/// Tiny helper to rewrite the fixture's data URI into a GLB-internal buffer.
mod serde_json_value {
    pub struct Value(pub serde_json::Value);
    pub fn from_str(s: &str) -> Value {
        Value(serde_json::from_str(s).unwrap())
    }
    impl Value {
        pub fn strip_uri(&mut self) {
            self.0["buffers"][0].as_object_mut().unwrap().remove("uri");
        }
        pub fn to_bytes_padded(&self) -> Vec<u8> {
            let mut b = serde_json::to_vec(&self.0).unwrap();
            while !b.len().is_multiple_of(4) {
                b.push(b' ');
            }
            b
        }
    }
}

#[test]
fn stl_binary_and_ascii_load_through_registry() {
    let dir = std::env::temp_dir().join("tpt-cad-stl-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tri.stl");
    std::fs::write(&path, b"solid t\nfacet normal 0 0 1\nvertex 0 0 0\nvertex 2 0 0\nvertex 0 2 0\nendfacet\nendsolid t\n").unwrap();
    let model = load_cad(&path).unwrap();
    assert_eq!(model.triangle_count(), 1);
    assert_eq!(model.bounds.size(), DVec3::new(2.0, 2.0, 0.0));
}

#[test]
fn picking_finds_the_nearest_face() {
    let model = load_cad(&fixture("cube.obj")).unwrap();
    // Looking down -Z at the top face (z = 1) from above.
    let hit = pick(&model, DVec3::new(0.5, 0.5, 5.0), DVec3::NEG_Z).unwrap();
    assert!((hit.distance - 4.0).abs() < 1e-9);
    assert_eq!(hit.node, 0);
    assert!(pick(&model, DVec3::new(5.0, 5.0, 5.0), DVec3::NEG_Z).is_none());
}

#[test]
fn explode_moves_parts_outward_and_isolation_hides_others() {
    // Two parts at opposite ends of the model: each should move away from the centre.
    let part = |x: f32| CadMesh {
        vertices: vec![
            Vec3::new(x, 0.0, 0.0),
            Vec3::new(x + 1.0, 0.0, 0.0),
            Vec3::new(x, 1.0, 0.0),
        ],
        normals: vec![Vec3::Z; 3],
        indices: vec![0, 1, 2],
        material_index: 0,
        transform: tpt_nova_viz_core::Mat4::IDENTITY,
    };
    let node = |name: &str, mesh: usize| CadNode {
        name: name.into(),
        parent: None,
        children: vec![],
        meshes: vec![mesh],
    };
    let model = CadModel::from_parts(
        CadSource::Obj {
            path: "two.obj".into(),
        },
        CadParts {
            meshes: vec![part(0.0), part(10.0)],
            materials: vec![CadMaterial::default_material()],
            nodes: vec![node("left", 0), node("right", 1)],
            metadata: Default::default(),
        },
    );
    let offsets = explode_offsets(&model, 0.0);
    assert!(offsets.iter().all(|o| *o == Vec3::ZERO));
    let offsets = explode_offsets(&model, 1.0);
    assert!(offsets[0].x < 0.0 && offsets[1].x > 0.0, "{offsets:?}");
    assert!(offsets[0].y.abs() < 1e-6 && offsets[1].y.abs() < 1e-6);

    let mut sel = CadSelection::default();
    sel.select(1, false);
    sel.isolate();
    assert_eq!(sel.visible_meshes(&model), vec![false, true]);
    assert!(!sel.is_node_visible(0));
    let plate = load_cad(&fixture("plate.gltf")).unwrap();
    assert!(
        explode_offsets(&plate, 1.0)
            .iter()
            .all(|o| *o == Vec3::ZERO),
        "a single part cannot explode"
    );
}

#[test]
fn section_clip_and_segments() {
    let model = load_cad(&fixture("cube.obj")).unwrap();
    let plane = SectionPlane::new(DVec3::new(0.5, 0.0, 0.0), DVec3::X).unwrap();
    let clipped = clip_model(&model, &plane);
    assert!(!clipped.is_empty());
    assert!(clipped.iter().flatten().all(|p| p.x >= 0.5 - 1e-9));
    let segs = plane_segments(&model, &plane);
    assert!(!segs.is_empty());
    assert!(segs
        .iter()
        .all(|(a, b)| (a.x - 0.5).abs() < 1e-9 && (b.x - 0.5).abs() < 1e-9));
}

#[test]
fn async_parse_attaches_model_through_ecs_system() {
    let mut world = World::new();
    let entity = world.spawn();
    request_cad_load(&mut world, entity, fixture("cube.obj"));
    world.add_resource(FrameTime { seconds: 0.016 });
    let deadline = Instant::now() + Duration::from_secs(10);
    while world.get_component::<CadModel>(entity).is_none() {
        cad_parse_system(&mut world);
        assert!(Instant::now() < deadline, "parse did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        world
            .get_component::<CadModel>(entity)
            .unwrap()
            .triangle_count(),
        12
    );
    assert_eq!(
        world.resource::<CadParseQueue>().unwrap().pending_count(),
        0
    );
}

#[test]
fn failed_async_parse_is_recorded() {
    let mut world = World::new();
    let entity = world.spawn();
    request_cad_load(&mut world, entity, fixture("missing.obj"));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cad_parse_system(&mut world);
        if !world
            .resource::<CadParseQueue>()
            .unwrap()
            .failures
            .is_empty()
        {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(world.get_component::<CadModel>(entity).is_none());
}

#[test]
fn material_models_are_selectable_and_colour_output_is_valid() {
    let model = load_cad(&fixture("cube.obj")).unwrap();
    let m = &model.materials[1];
    for name in ["phong", "pbr"] {
        let shader = material_model(name).unwrap();
        let c: Color = shader.shade(m, DVec3::Z, DVec3::Z, DVec3::Z);
        assert!(
            (0.0..=1.0).contains(&c.r) && (0.0..=1.0).contains(&c.g) && (0.0..=1.0).contains(&c.b)
        );
    }
}

#[test]
fn step_tessellated_cube_golden() {
    let model = load_cad(&fixture("cube_tessellated.stp")).unwrap();
    assert!(matches!(model.source, CadSource::Step { .. }));
    assert_eq!(model.triangle_count(), 12);
    assert_eq!(model.metadata.units, CadUnits::Millimeters);
    assert_eq!(model.metadata.author.as_deref(), Some("TPT Test"));
    assert_eq!(model.nodes[0].name, "cube");
    // Geometry stays in file units (millimetres); the 1000 mm cube spans 1000 units.
    assert!((model.bounds.size() - DVec3::splat(1000.0)).length() < 1e-6);
    // Outward winding: the enclosed volume is positive and equals 1000^3 mm^3.
    let vol: f64 = model
        .meshes
        .iter()
        .flat_map(|m| {
            m.indices.as_chunks::<3>().0.iter().map(move |t| {
                let a = m.vertices[t[0] as usize].as_dvec3();
                let b = m.vertices[t[1] as usize].as_dvec3();
                let c = m.vertices[t[2] as usize].as_dvec3();
                a.dot(b.cross(c)) / 6.0
            })
        })
        .sum();
    assert!((vol - 1.0e9).abs() < 1.0, "volume {vol}");
}
