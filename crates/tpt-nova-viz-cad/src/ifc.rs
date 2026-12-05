// SPDX-License-Identifier: MIT OR Apache-2.0
//! Mesh-level IFC4 reader (BIM).
//!
//! IFC files use the STEP exchange syntax, so this module reuses the STEP reader. It supports:
//!
//! - `IfcTriangulatedFaceSet` geometry, read from its `IfcCartesianPointList3D`;
//! - product placement through `IfcLocalPlacement` chains of `IfcAxis2Placement3D`, which are
//!   applied to the vertices so every product sits at its world position;
//! - length units from `IfcSIUNIT` (defaults to metres when none is given, as IFC does).
//!
//! Other representations (extrusions, swept solids, B-rep, mapped items) are not read. Each
//! one is counted in the `skipped_representations` metadata property instead of being dropped
//! silently, and a file with no readable geometry is `VizError::Unsupported`.
use crate::components::{CadMaterial, CadMesh, CadNode, CadParts, CadUnits};
use crate::step::{
    build_mesh, header_metadata, perr, point_list, triangle_list, Entity, Param, StepFile,
};
use std::collections::HashMap;
use tpt_nova_viz_core::{DMat4, DVec3, VizError, VizResult};

/// Guard against cyclic or absurdly deep placement chains.
const MAX_PLACEMENT_DEPTH: usize = 64;

fn refs_in(p: Option<&Param>) -> Vec<u32> {
    match p {
        Some(Param::Ref(r)) => vec![*r],
        Some(Param::List(items)) => items
            .iter()
            .filter_map(|i| match i {
                Param::Ref(r) => Some(*r),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// A list of 2 or 3 reals as a vector (z = 0 for 2D data).
fn real_vector(p: Option<&Param>) -> Option<DVec3> {
    let items = p?.as_list()?;
    let v: Option<Vec<f64>> = items.iter().map(Param::as_f64).collect();
    match v?.as_slice() {
        [x, y] => Some(DVec3::new(*x, *y, 0.0)),
        [x, y, z] => Some(DVec3::new(*x, *y, *z)),
        _ => None,
    }
}

fn typed<'a>(file: &'a StepFile, id: u32, name: &str) -> VizResult<&'a Entity> {
    file.entity(id)
        .filter(|e| e.name == name)
        .ok_or_else(|| perr(format!("expected {name} at #{id}")))
}

fn cartesian_point(file: &StepFile, id: u32) -> VizResult<DVec3> {
    let e = typed(file, id, "IFCCARTESIANPOINT")?;
    real_vector(e.args.first()).ok_or_else(|| perr(format!("bad IFCCARTESIANPOINT #{id}")))
}

fn direction(file: &StepFile, id: u32) -> VizResult<DVec3> {
    let e = typed(file, id, "IFCDIRECTION")?;
    real_vector(e.args.first()).ok_or_else(|| perr(format!("bad IFCDIRECTION #{id}")))
}

/// Matrix of an `IfcAxis2Placement3D`: columns are the x, y, z axes and the origin.
fn axis2_matrix(file: &StepFile, id: u32) -> VizResult<DMat4> {
    let e = file
        .entity(id)
        .filter(|e| e.name == "IFCAXIS2PLACEMENT3D")
        .ok_or_else(|| {
            VizError::Unsupported("only 3D placements (IFCAXIS2PLACEMENT3D) are supported".into())
        })?;
    let origin = match e.args.first() {
        Some(Param::Ref(r)) => cartesian_point(file, *r)?,
        _ => DVec3::ZERO,
    };
    let axis = match e.args.get(1) {
        Some(Param::Ref(r)) => direction(file, *r)?,
        _ => DVec3::Z,
    };
    let ref_dir = match e.args.get(2) {
        Some(Param::Ref(r)) => direction(file, *r)?,
        _ => DVec3::X,
    };
    let z = axis
        .try_normalize()
        .ok_or_else(|| perr(format!("zero axis in #{id}")))?;
    // Gram–Schmidt: the reference direction is made orthogonal to z.
    let x = (ref_dir - z * ref_dir.dot(z))
        .try_normalize()
        .ok_or_else(|| perr(format!("degenerate reference direction in #{id}")))?;
    let y = z.cross(x);
    Ok(DMat4::from_cols(
        x.extend(0.0),
        y.extend(0.0),
        z.extend(0.0),
        origin.extend(1.0),
    ))
}

/// World matrix of an `IfcLocalPlacement`, composed up its `PlacementRelTo` chain.
fn placement_matrix(file: &StepFile, id: u32, depth: usize) -> VizResult<DMat4> {
    if depth > MAX_PLACEMENT_DEPTH {
        return Err(perr("placement chain is too deep or cyclic"));
    }
    let e = typed(file, id, "IFCLOCALPLACEMENT")?;
    let parent = match e.args.first() {
        Some(Param::Ref(p)) => placement_matrix(file, *p, depth + 1)?,
        _ => DMat4::IDENTITY,
    };
    let local = match e.args.get(1) {
        Some(Param::Ref(r)) => axis2_matrix(file, *r)?,
        _ => DMat4::IDENTITY,
    };
    Ok(parent * local)
}

/// Length unit from `IfcSIUNIT(*, .LENGTHUNIT., prefix, .METRE.)`.
fn ifc_length_units(file: &StepFile) -> VizResult<CadUnits> {
    let mut units = None;
    for args in file.find_all("IFCSIUNIT") {
        let is_length = matches!(args.get(1), Some(Param::Enum(n)) if n == "LENGTHUNIT");
        let is_metre = matches!(args.get(3), Some(Param::Enum(n)) if n == "METRE");
        if !(is_length && is_metre) {
            continue;
        }
        units = Some(match args.get(2) {
            Some(Param::Enum(p)) => match p.as_str() {
                "MILLI" => CadUnits::Millimeters,
                "CENTI" => CadUnits::Centimeters,
                other => {
                    return Err(VizError::Unsupported(format!(
                        "IFC SI prefix .{other}. for length"
                    )))
                }
            },
            _ => CadUnits::Meters,
        });
    }
    if let Some(u) = units {
        return Ok(u);
    }
    if file.has_entity("IFCCONVERSIONBASEDUNIT") {
        return Err(VizError::Unsupported(
            "non-SI IFC length units (IfcConversionBasedUnit)".into(),
        ));
    }
    Ok(CadUnits::Meters)
}

/// Reads one `IfcTriangulatedFaceSet` and places its vertices with `world`.
fn triangulated_face_set(file: &StepFile, id: u32, world: DMat4) -> VizResult<CadMesh> {
    let e = typed(file, id, "IFCTRIANGULATEDFACESET")?;
    let coords_id = match e.args.first() {
        Some(Param::Ref(r)) => *r,
        _ => {
            return Err(perr(format!(
                "IFCTRIANGULATEDFACESET #{id} has no coordinates"
            )))
        }
    };
    let coords = typed(file, coords_id, "IFCCARTESIANPOINTLIST3D")?;
    let local = point_list(&coords.args, true)
        .ok_or_else(|| perr(format!("bad point list at #{coords_id}")))?;
    let tris = triangle_list(&e.args)
        .ok_or_else(|| perr(format!("IFCTRIANGULATEDFACESET #{id} has no index list")))?;
    let placed: Vec<DVec3> = local.iter().map(|p| world.transform_point3(*p)).collect();
    build_mesh(&placed, &tris)
}

/// Parses an IFC file into a model: one node per product with readable geometry.
pub fn parse_ifc(bytes: &[u8]) -> VizResult<CadParts> {
    let file = StepFile::parse(bytes)?;
    let units = ifc_length_units(&file)?;

    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    let mut skipped = 0usize;
    let mut cache: HashMap<u32, DMat4> = HashMap::new();

    for &id in &file.order {
        let e = &file.entities[&id];
        // IfcProduct: ObjectPlacement is attribute 5 and Representation is attribute 6.
        if e.name.is_empty() || e.args.len() < 7 {
            continue;
        }
        let (Some(Param::Ref(place)), Some(Param::Ref(shape))) = (e.args.get(5), e.args.get(6))
        else {
            continue;
        };
        let is_placement = file
            .entity(*place)
            .is_some_and(|p| p.name == "IFCLOCALPLACEMENT");
        let is_shape = file
            .entity(*shape)
            .is_some_and(|s| s.name == "IFCPRODUCTDEFINITIONSHAPE");
        if !(is_placement && is_shape) {
            continue;
        }
        let world = match cache.get(place) {
            Some(m) => *m,
            None => {
                let m = placement_matrix(&file, *place, 0)?;
                cache.insert(*place, m);
                m
            }
        };
        let name = e
            .args
            .get(2)
            .and_then(Param::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{} {id}", e.name));

        let mut product_meshes = Vec::new();
        let shape_entity = &file.entities[shape];
        for rep_id in refs_in(shape_entity.args.get(2)) {
            let Some(rep) = file
                .entity(rep_id)
                .filter(|r| r.name == "IFCSHAPEREPRESENTATION")
            else {
                skipped += 1;
                continue;
            };
            for item_id in refs_in(rep.args.get(3)) {
                match file.entity(item_id) {
                    Some(item) if item.name == "IFCTRIANGULATEDFACESET" => {
                        product_meshes.push(meshes.len());
                        meshes.push(triangulated_face_set(&file, item_id, world)?);
                    }
                    _ => skipped += 1,
                }
            }
        }
        if !product_meshes.is_empty() {
            nodes.push(CadNode {
                name,
                parent: None,
                children: Vec::new(),
                meshes: product_meshes,
            });
        }
    }

    if meshes.is_empty() {
        return Err(VizError::Unsupported(
            if file.has_entity("IFCEXTRUDEDAREASOLID")
                || file.has_entity("IFCFACETEDBREP")
                || file.has_entity("IFCADVANCEDBREP")
            {
                "IFC geometry other than IfcTriangulatedFaceSet (extrusions, B-rep) is not supported"
                .into()
            } else {
                "no IfcTriangulatedFaceSet geometry found in IFC file".into()
            },
        ));
    }

    let mut metadata = header_metadata(&file, units);
    metadata
        .properties
        .insert("skipped_representations".into(), skipped.to_string());
    Ok(CadParts {
        meshes,
        materials: vec![CadMaterial::default_material()],
        nodes,
        metadata,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wall at the origin + 1000 mm in x, and a nested child placed 500 mm further in y. The
    /// proxy has an extrusion, which is counted as skipped.
    const IFC: &str = "ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('ViewDefinition [CoordinationView]'),'2;1');
FILE_NAME('building.ifc','2026-01-02T03:04:05',('TPT Test'),('TPT'),'','','');
FILE_SCHEMA(('IFC4'));
ENDSEC;
DATA;
#1=IFCSIUNIT(*,.LENGTHUNIT.,.MILLI.,.METRE.);
#2=IFCUNITASSIGNMENT((#1));
#3=IFCCARTESIANPOINT((0.,0.,0.));
#4=IFCDIRECTION((0.,0.,1.));
#5=IFCDIRECTION((1.,0.,0.));
#6=IFCAXIS2PLACEMENT3D(#3,#4,#5);
#7=IFCLOCALPLACEMENT($,#6);
#8=IFCCARTESIANPOINT((1000.,0.,0.));
#9=IFCAXIS2PLACEMENT3D(#8,$,$);
#10=IFCLOCALPLACEMENT(#7,#9);
#11=IFCCARTESIANPOINT((0.,500.,0.));
#12=IFCAXIS2PLACEMENT3D(#11,$,$);
#13=IFCLOCALPLACEMENT(#10,#12);
#20=IFCCARTESIANPOINTLIST3D(((0.,0.,0.),(1000.,0.,0.),(1000.,1000.,0.),(0.,1000.,0.)));
#21=IFCTRIANGULATEDFACESET(#20,$,.T.,((1,2,3),(1,3,4)),$);
#30=IFCPRODUCTDEFINITIONSHAPE($,$,(#31));
#31=IFCSHAPEREPRESENTATION($,'Body','Tessellation',(#21));
#40=IFCWALL('guid-wall',$,'Wall A',$,$,#10,#30,$,$);
#41=IFCWALL('guid-child',$,'Child B',$,$,#13,#30,$,$);
#50=IFCEXTRUDEDAREASOLID(#3,$,#4,100.);
#51=IFCSHAPEREPRESENTATION($,'Body','SweptSolid',(#50));
#52=IFCPRODUCTDEFINITIONSHAPE($,$,(#51));
#53=IFCBUILDINGELEMENTPROXY('guid-proxy',$,'Proxy',$,$,#7,#52,$,$);
ENDSEC;
END-ISO-10303-21;
";

    #[test]
    fn products_are_placed_through_their_placement_chain() {
        let parts = parse_ifc(IFC.as_bytes()).unwrap();
        assert_eq!(parts.nodes.len(), 2, "proxy has no readable geometry");
        assert_eq!(parts.nodes[0].name, "Wall A");
        assert_eq!(parts.nodes[1].name, "Child B");

        // Wall: x shifted by 1000 mm.
        let wall = &parts.meshes[parts.nodes[0].meshes[0]];
        let min_x = wall.vertices.iter().map(|v| v.x).fold(f32::MAX, f32::min);
        let max_x = wall.vertices.iter().map(|v| v.x).fold(f32::MIN, f32::max);
        assert!((min_x - 1000.0).abs() < 1e-3 && (max_x - 2000.0).abs() < 1e-3);

        // Child: wall placement plus a 500 mm offset in y.
        let child = &parts.meshes[parts.nodes[1].meshes[0]];
        let min_y = child.vertices.iter().map(|v| v.y).fold(f32::MAX, f32::min);
        assert!((min_y - 500.0).abs() < 1e-3, "min_y {min_y}");
    }

    #[test]
    fn units_metadata_and_skipped_count() {
        let parts = parse_ifc(IFC.as_bytes()).unwrap();
        assert_eq!(parts.metadata.units, CadUnits::Millimeters);
        assert_eq!(parts.metadata.author.as_deref(), Some("TPT Test"));
        assert_eq!(
            parts
                .metadata
                .properties
                .get("skipped_representations")
                .map(String::as_str),
            Some("1")
        );
        assert_eq!(
            parts.metadata.properties.get("schema").map(String::as_str),
            Some("IFC4")
        );
    }

    #[test]
    fn rotated_placements_orient_the_geometry() {
        // Swapping the axis and reference direction rotates both placements. Local z maps to
        // world x and local x maps to world z, so the wall's offset of 1000 along the parent's
        // local x lands on world z, and the wall's own x extent lands on world z as well.
        let text = IFC
            .replace(
                "#4=IFCDIRECTION((0.,0.,1.));",
                "#4=IFCDIRECTION((1.,0.,0.));",
            )
            .replace(
                "#5=IFCDIRECTION((1.,0.,0.));",
                "#5=IFCDIRECTION((0.,0.,1.));",
            );
        let parts = parse_ifc(text.as_bytes()).unwrap();
        let wall = &parts.meshes[parts.nodes[0].meshes[0]];
        for v in &wall.vertices {
            assert!(
                v.x.abs() < 1e-3,
                "wall should lie in the world x = 0 plane: {v:?}"
            );
            assert!(v.z >= 999.9 && v.z <= 2000.1, "z out of range: {v:?}");
        }
        assert!(wall.vertices.iter().any(|v| v.z > 1500.0));
    }

    #[test]
    fn files_without_triangulated_geometry_are_unsupported() {
        let text = IFC.replace(
            "IFCTRIANGULATEDFACESET(#20,$,.T.,((1,2,3),(1,3,4)),$)",
            "IFCDUMMY()",
        );
        assert!(matches!(
            parse_ifc(text.as_bytes()),
            Err(VizError::Unsupported(_))
        ));
    }

    #[test]
    fn placement_cycles_are_rejected() {
        let text = IFC.replace(
            "#7=IFCLOCALPLACEMENT($,#6);",
            "#7=IFCLOCALPLACEMENT(#13,#6);",
        );
        assert!(parse_ifc(text.as_bytes()).is_err());
    }
}
