// SPDX-License-Identifier: MIT OR Apache-2.0
//! Mesh-level STEP (ISO 10303-21) reader.
//!
//! Reads the exchange-structure text, builds the entity table, and extracts tessellated
//! geometry: `TRIANGULATED_FACE` and `TRIANGULATED_SURFACE_SET` entities that reference a
//! `COORDINATES_LIST`. Units come from `SI_UNIT` (millimetre, centimetre or metre).
//!
//! B-rep faces (`ADVANCED_FACE`) on a plane or a cylinder, with no holes, are tessellated (see
//! `brep`). Other B-rep geometry (`MANIFOLD_SOLID_BREP`, cones, spheres, B-splines, ...) is skipped
//! and counted in the `skipped_faces` metadata property; non-SI length units; and assembly transforms beyond the node hierarchy of one
//! node per tessellated face. These return `VizError::Unsupported` where they would otherwise
//! produce wrong geometry or silently wrong scale.
//!
//! Index-list heuristic: the triangle list of a tessellated entity is taken as the first
//! argument that is a list of 3-integer lists. This was checked against hand-written fixtures,
//! not against vendor exports, so verify on real files before relying on it.
use crate::assembly::assemble;
use crate::brep::{brep_faces, EarClipTessellator};
use crate::components::{CadMaterial, CadMesh, CadMetadata, CadNode, CadParts, CadUnits};
use std::collections::HashMap;
use tpt_nova_viz_core::{Color, DVec3, Mat4, Vec3, VizError, VizResult};

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Param {
    Null,
    Ref(u32),
    Int(i64),
    Num(f64),
    Str(String),
    Enum(String),
    List(Vec<Param>),
    /// Typed parameter `NAME(args)`, as found inside complex entities.
    Typed(String, Vec<Param>),
}

impl Param {
    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self {
            Param::Int(i) => Some(*i as f64),
            Param::Num(v) => Some(*v),
            _ => None,
        }
    }

    pub(crate) fn as_list(&self) -> Option<&[Param]> {
        match self {
            Param::List(items) => Some(items),
            _ => None,
        }
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Param::Str(s) => Some(s),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Entity {
    pub(crate) name: String,
    pub(crate) args: Vec<Param>,
}

struct Lexer<'a> {
    s: &'a [u8],
    pos: usize,
    /// Current `(` nesting. Bounded by `MAX_NEST_DEPTH` so a hostile file cannot overflow the stack.
    depth: usize,
}

/// Deepest parenthesis nesting accepted. Real STEP files nest a few levels at most.
const MAX_NEST_DEPTH: usize = 128;

pub(crate) fn perr(msg: impl Into<String>) -> VizError {
    VizError::Format(format!("STEP: {}", msg.into()))
}

impl<'a> Lexer<'a> {
    fn skip_ws(&mut self) {
        loop {
            while self.pos < self.s.len() && self.s[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            if self.s[self.pos..].starts_with(b"/*") {
                match find(&self.s[self.pos + 2..], b"*/") {
                    Some(i) => self.pos += 2 + i + 2,
                    None => self.pos = self.s.len(),
                }
                continue;
            }
            break;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.s.get(self.pos).copied()
    }

    fn at_keyword(&mut self, kw: &[u8]) -> bool {
        self.skip_ws();
        self.s[self.pos..].starts_with(kw)
    }

    fn keyword(&mut self, kw: &[u8]) -> VizResult<()> {
        if self.at_keyword(kw) {
            self.pos += kw.len();
            Ok(())
        } else {
            Err(perr(format!(
                "expected {} at byte {}",
                String::from_utf8_lossy(kw),
                self.pos
            )))
        }
    }

    fn expect(&mut self, b: u8) -> VizResult<()> {
        if self.peek() == Some(b) {
            self.pos += 1;
            Ok(())
        } else {
            Err(perr(format!(
                "expected '{}' at byte {}",
                b as char, self.pos
            )))
        }
    }

    fn ident(&mut self) -> VizResult<String> {
        self.skip_ws();
        let start = self.pos;
        while self.pos < self.s.len()
            && (self.s[self.pos].is_ascii_alphanumeric()
                || self.s[self.pos] == b'_'
                || self.s[self.pos] == b'-')
        {
            self.pos += 1;
        }
        if start == self.pos {
            return Err(perr(format!("expected a name at byte {start}")));
        }
        Ok(String::from_utf8_lossy(&self.s[start..self.pos]).into_owned())
    }

    fn param(&mut self) -> VizResult<Param> {
        let c = self.peek().ok_or_else(|| perr("unexpected end of file"))?;
        match c {
            b'(' => Ok(Param::List(self.list()?)),
            b'$' | b'*' => {
                self.pos += 1;
                Ok(Param::Null)
            }
            b'#' => {
                self.pos += 1;
                let start = self.pos;
                while self.pos < self.s.len() && self.s[self.pos].is_ascii_digit() {
                    self.pos += 1;
                }
                let text = std::str::from_utf8(&self.s[start..self.pos]).unwrap_or("");
                text.parse::<u32>()
                    .map(Param::Ref)
                    .map_err(|_| perr("bad entity reference"))
            }
            b'\'' => {
                self.pos += 1;
                let mut out = Vec::new();
                loop {
                    let b = *self
                        .s
                        .get(self.pos)
                        .ok_or_else(|| perr("unterminated string"))?;
                    self.pos += 1;
                    if b == b'\'' {
                        if self.s.get(self.pos) == Some(&b'\'') {
                            out.push(b'\'');
                            self.pos += 1;
                        } else {
                            break;
                        }
                    } else {
                        out.push(b);
                    }
                }
                Ok(Param::Str(String::from_utf8_lossy(&out).into_owned()))
            }
            b'.' => {
                self.pos += 1;
                let start = self.pos;
                while self.pos < self.s.len() && self.s[self.pos] != b'.' {
                    self.pos += 1;
                }
                let name = String::from_utf8_lossy(&self.s[start..self.pos]).into_owned();
                self.expect(b'.')?;
                Ok(Param::Enum(name))
            }
            b'+' | b'-' | b'0'..=b'9' => {
                let start = self.pos;
                while self.pos < self.s.len()
                    && matches!(
                        self.s[self.pos],
                        b'0'..=b'9' | b'+' | b'-' | b'.' | b'E' | b'e'
                    )
                {
                    self.pos += 1;
                }
                let text = std::str::from_utf8(&self.s[start..self.pos]).unwrap_or("");
                if text.contains(['.', 'E', 'e']) {
                    text.parse::<f64>()
                        .map(Param::Num)
                        .map_err(|_| perr(format!("bad number {text}")))
                } else {
                    text.parse::<i64>()
                        .map(Param::Int)
                        .map_err(|_| perr(format!("bad integer {text}")))
                }
            }
            c if c.is_ascii_alphabetic() => {
                let name = self.ident()?;
                let args = self.list()?;
                Ok(Param::Typed(name, args))
            }
            other => Err(perr(format!(
                "unexpected '{}' at byte {}",
                other as char, self.pos
            ))),
        }
    }

    /// Runs a nested-list parser, refusing nesting deeper than `MAX_NEST_DEPTH`.
    fn nested<T>(&mut self, body: fn(&mut Self) -> VizResult<T>) -> VizResult<T> {
        if self.depth >= MAX_NEST_DEPTH {
            return Err(perr(format!("nesting deeper than {MAX_NEST_DEPTH}")));
        }
        self.depth += 1;
        let r = body(self);
        self.depth -= 1;
        r
    }

    /// Body of a complex entity: typed parts separated by whitespace, e.g. `(A() B(1,2))`.
    fn complex_parts(&mut self) -> VizResult<Vec<Param>> {
        self.nested(Self::complex_parts_body)
    }

    fn complex_parts_body(&mut self) -> VizResult<Vec<Param>> {
        self.expect(b'(')?;
        let mut parts = Vec::new();
        loop {
            match self.peek() {
                Some(b')') => {
                    self.pos += 1;
                    return Ok(parts);
                }
                Some(b',') => self.pos += 1,
                Some(_) => parts.push(self.param()?),
                None => return Err(perr("unterminated complex entity")),
            }
        }
    }

    fn list(&mut self) -> VizResult<Vec<Param>> {
        self.nested(Self::list_body)
    }

    fn list_body(&mut self) -> VizResult<Vec<Param>> {
        self.expect(b'(')?;
        let mut items = Vec::new();
        if self.peek() == Some(b')') {
            self.pos += 1;
            return Ok(items);
        }
        loop {
            items.push(self.param()?);
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b')') => {
                    self.pos += 1;
                    return Ok(items);
                }
                _ => return Err(perr(format!("expected ',' or ')' at byte {}", self.pos))),
            }
        }
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Parsed exchange structure: header entries and the data entity table.
pub(crate) struct StepFile {
    header: Vec<(String, Vec<Param>)>,
    pub(crate) entities: HashMap<u32, Entity>,
    /// Entities in file order, for lookups by name.
    pub(crate) order: Vec<u32>,
}

impl StepFile {
    pub(crate) fn parse(bytes: &[u8]) -> VizResult<Self> {
        let mut lx = Lexer {
            s: bytes,
            pos: 0,
            depth: 0,
        };
        lx.keyword(b"ISO-10303-21")?;
        lx.expect(b';')?;

        lx.keyword(b"HEADER")?;
        lx.expect(b';')?;
        let mut header = Vec::new();
        while !lx.at_keyword(b"ENDSEC") {
            let name = lx.ident()?;
            let args = lx.list()?;
            lx.expect(b';')?;
            header.push((name, args));
        }
        lx.keyword(b"ENDSEC")?;
        lx.expect(b';')?;

        lx.keyword(b"DATA")?;
        if lx.peek() == Some(b'(') {
            lx.list()?; // section anchors are not used
        }
        lx.expect(b';')?;
        let mut entities = HashMap::new();
        let mut order = Vec::new();
        while !lx.at_keyword(b"ENDSEC") {
            lx.expect(b'#')?;
            let id = {
                let start = lx.pos;
                while lx.pos < lx.s.len() && lx.s[lx.pos].is_ascii_digit() {
                    lx.pos += 1;
                }
                std::str::from_utf8(&lx.s[start..lx.pos])
                    .ok()
                    .and_then(|t| t.parse::<u32>().ok())
                    .ok_or_else(|| perr("bad entity id"))?
            };
            lx.expect(b'=')?;
            let entity = if lx.peek() == Some(b'(') {
                // Complex entity: a list of typed parts, kept under an empty name.
                let parts = lx.complex_parts()?;
                Entity {
                    name: String::new(),
                    args: parts,
                }
            } else {
                let name = lx.ident()?;
                let args = lx.list()?;
                Entity { name, args }
            };
            lx.expect(b';')?;
            order.push(id);
            entities.insert(id, entity);
        }
        Ok(Self {
            header,
            entities,
            order,
        })
    }

    pub(crate) fn entity(&self, id: u32) -> Option<&Entity> {
        self.entities.get(&id)
    }

    /// Argument lists of every entity named `name`, including typed parts of complex entities.
    pub(crate) fn find_all(&self, name: &str) -> Vec<&[Param]> {
        let mut out = Vec::new();
        for id in &self.order {
            let e = &self.entities[id];
            if e.name == name {
                out.push(e.args.as_slice());
            } else if e.name.is_empty() {
                for part in &e.args {
                    if let Param::Typed(n, args) = part {
                        if n == name {
                            out.push(args.as_slice());
                        }
                    }
                }
            }
        }
        out
    }

    /// Like [`find_all`], but each argument list comes with the id of its top-level entity.
    pub(crate) fn find_all_with_ids(&self, name: &str) -> Vec<(u32, &[Param])> {
        self.order
            .iter()
            .filter_map(|id| {
                let e = &self.entities[id];
                (e.name == name).then_some((*id, e.args.as_slice()))
            })
            .collect()
    }

    /// Every entity in file order, as (id, arguments).
    pub(crate) fn all_entities(&self) -> impl Iterator<Item = (u32, &[Param])> {
        self.order
            .iter()
            .map(|id| (*id, self.entities[id].args.as_slice()))
    }

    pub(crate) fn has_entity(&self, name: &str) -> bool {
        self.order.iter().any(|id| {
            let e = &self.entities[id];
            e.name == name
                || (e.name.is_empty()
                    && e.args
                        .iter()
                        .any(|p| matches!(p, Param::Typed(n, _) if n == name)))
        })
    }

    fn header_args(&self, name: &str) -> Option<&[Param]> {
        self.header
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, a)| a.as_slice())
    }

    /// Length unit from `SI_UNIT(prefix, .METRE.)`. Defaults to millimetres when absent,
    /// which matches most exporters; say so in the metadata if this matters.
    pub(crate) fn length_units(&self) -> VizResult<CadUnits> {
        let mut units = None;
        for args in self.find_all("SI_UNIT") {
            let is_metre = matches!(args.get(1), Some(Param::Enum(n)) if n == "METRE");
            if !is_metre {
                continue;
            }
            let prefix = match args.first() {
                Some(Param::Enum(p)) => p.as_str(),
                _ => "",
            };
            units = Some(match prefix {
                "" => CadUnits::Meters,
                "MILLI" => CadUnits::Millimeters,
                "CENTI" => CadUnits::Centimeters,
                other => {
                    return Err(VizError::Unsupported(format!(
                        "STEP SI prefix .{other}. for length"
                    )))
                }
            });
        }
        if let Some(u) = units {
            return Ok(u);
        }
        if self.has_entity("CONVERSION_BASED_UNIT") {
            return Err(VizError::Unsupported(
                "non-SI STEP length units (CONVERSION_BASED_UNIT)".into(),
            ));
        }
        Ok(CadUnits::Millimeters)
    }
}

/// Points of a coordinate list: the first argument that is a list of 3-number lists.
///
/// With `permissive` false (inline lists, which may be index lists), a triple whose three
/// members are all integers is not taken as a point, so `((1,2,3))` index lists are skipped.
pub(crate) fn point_list(args: &[Param], permissive: bool) -> Option<Vec<DVec3>> {
    args.iter().find_map(|a| {
        let items = a.as_list()?;
        let pts: Option<Vec<DVec3>> = items
            .iter()
            .map(|p| {
                let c = p.as_list()?;
                match c {
                    [x, y, z] => {
                        let all_int = [x, y, z].iter().all(|v| matches!(v, Param::Int(_)));
                        if !permissive && all_int {
                            return None;
                        }
                        Some(DVec3::new(x.as_f64()?, y.as_f64()?, z.as_f64()?))
                    }
                    _ => None,
                }
            })
            .collect();
        pts.filter(|p| !p.is_empty())
    })
}

/// Triangle indices (1-based in the file): the first list of 3-integer lists.
pub(crate) fn triangle_list(args: &[Param]) -> Option<Vec<[i64; 3]>> {
    args.iter().find_map(|a| {
        let items = a.as_list()?;
        let tris: Option<Vec<[i64; 3]>> = items
            .iter()
            .map(|p| match p.as_list()? {
                [Param::Int(a), Param::Int(b), Param::Int(c)] => Some([*a, *b, *c]),
                _ => None,
            })
            .collect();
        tris.filter(|t| !t.is_empty())
    })
}

pub(crate) fn build_mesh(points: &[DVec3], tris: &[[i64; 3]]) -> VizResult<CadMesh> {
    let mut indices = Vec::with_capacity(tris.len() * 3);
    for t in tris {
        for &i in t {
            // `checked_sub`: `i` comes from the file, and `i - 1` panics for `i64::MIN`.
            let idx = i
                .checked_sub(1)
                .and_then(|k| usize::try_from(k).ok())
                .filter(|&k| k < points.len())
                .ok_or_else(|| perr(format!("triangle index {i} is out of range")))?;
            indices.push(idx as u32);
        }
    }
    let vertices: Vec<Vec3> = points.iter().map(|p| p.as_vec3()).collect();
    let mut normals = vec![DVec3::ZERO; points.len()];
    for t in indices.as_chunks::<3>().0.iter() {
        let (a, b, c) = (
            points[t[0] as usize],
            points[t[1] as usize],
            points[t[2] as usize],
        );
        let n = (b - a).cross(c - a);
        for &i in t {
            normals[i as usize] += n;
        }
    }
    Ok(CadMesh {
        vertices,
        normals: normals
            .iter()
            .map(|n| n.normalize_or_zero().as_vec3())
            .collect(),
        indices,
        material_index: 0,
        transform: Mat4::IDENTITY,
    })
}

/// Parses a STEP file into a model: one node per tessellated face or surface set.
/// A colour found on a styled item: its name and RGB.
#[derive(Debug, Clone, PartialEq)]
struct StyleColour {
    name: String,
    rgb: [f32; 3],
}

/// Follows references from a style entity down to a `COLOUR_RGB`. Style chains are short
/// (styled item, presentation style, usage, side style, fill area style, colour), so the search
/// is depth-limited and stops at the first colour it finds.
fn find_colour(file: &StepFile, param: &Param, depth: u8) -> Option<StyleColour> {
    if depth == 0 {
        return None;
    }
    match param {
        Param::Ref(id) => {
            let e = file.entity(*id)?;
            if e.name == "COLOUR_RGB" {
                let name = e
                    .args
                    .first()
                    .and_then(Param::as_str)
                    .unwrap_or("")
                    .to_owned();
                let channel = |i: usize| e.args.get(i).and_then(Param::as_f64).map(|v| v as f32);
                let rgb = [channel(1)?, channel(2)?, channel(3)?];
                return Some(StyleColour { name, rgb });
            }
            e.args.iter().find_map(|a| find_colour(file, a, depth - 1))
        }
        Param::List(items) => items.iter().find_map(|a| find_colour(file, a, depth)),
        _ => None,
    }
}

/// Colours of tessellated items, keyed by the id of the item they style. Each `STYLED_ITEM`
/// is read as (name, styles, item); the first colour found in its styles is used.
fn styled_colours(file: &StepFile) -> HashMap<u32, StyleColour> {
    let mut out = HashMap::new();
    for (_, args) in file.find_all_with_ids("STYLED_ITEM") {
        let (Some(styles), Some(Param::Ref(item))) = (args.get(1), args.get(2)) else {
            continue;
        };
        if let Some(colour) = find_colour(file, styles, 8) {
            out.entry(*item).or_insert(colour);
        }
    }
    out
}

pub fn parse_step(bytes: &[u8]) -> VizResult<CadParts> {
    let file = StepFile::parse(bytes)?;
    let units = file.length_units()?;

    let colours = styled_colours(&file);
    let mut materials = vec![CadMaterial::default_material()];
    let mut material_index: HashMap<(String, [u32; 3]), usize> = HashMap::new();
    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    // Each geometry entity with its mesh index, for linking faces to products.
    let mut geometry: Vec<(u32, usize)> = Vec::new();
    for kind in ["TRIANGULATED_FACE", "TRIANGULATED_SURFACE_SET"] {
        for (id, args) in file.find_all_with_ids(kind) {
            // Coordinates are either inline or behind a reference to a COORDINATES_LIST.
            // A reference to a COORDINATES_LIST is the normal form; inline lists are a fallback.
            // The reference may be bare or wrapped in a list, depending on the exporter.
            let refs = args.iter().flat_map(|a| match a {
                Param::Ref(r) => vec![*r],
                Param::List(items) => items
                    .iter()
                    .filter_map(|p| match p {
                        Param::Ref(r) => Some(*r),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            });
            let mut points = None;
            for r in refs {
                if let Some(e) = file.entity(r) {
                    if e.name == "COORDINATES_LIST" {
                        points = point_list(&e.args, true);
                    }
                }
            }
            if points.is_none() {
                points = point_list(args, false);
            }
            let points = points.ok_or_else(|| perr(format!("{kind} without a coordinate list")))?;
            let tris = triangle_list(args)
                .ok_or_else(|| perr(format!("{kind} without a triangle list")))?;
            let name = args
                .first()
                .and_then(Param::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{kind} {}", meshes.len() + 1));
            let idx = meshes.len();
            let mut mesh = build_mesh(&points, &tris)?;
            if let Some(colour) = colours.get(&id) {
                let key = (colour.name.clone(), colour.rgb.map(f32::to_bits));
                mesh.material_index = *material_index.entry(key).or_insert_with(|| {
                    let [r, g, b] = colour.rgb;
                    materials.push(CadMaterial {
                        name: colour.name.clone(),
                        diffuse: Color::rgb(r, g, b),
                        ..CadMaterial::default_material()
                    });
                    materials.len() - 1
                });
            }
            geometry.push((id, idx));
            meshes.push(mesh);
            nodes.push(CadNode {
                name,
                parent: None,
                children: Vec::new(),
                meshes: vec![idx],
            });
        }
    }
    // Planar B-rep faces are tessellated with the default tessellator. Other faces are skipped.
    let brep = brep_faces(&file, &EarClipTessellator);
    let skipped = brep.skipped;
    for face in brep.faces {
        let idx = meshes.len();
        let mut mesh = build_mesh(&face.points, &face.tris)?;
        if let Some(colour) = colours.get(&face.id) {
            let key = (colour.name.clone(), colour.rgb.map(f32::to_bits));
            mesh.material_index = *material_index.entry(key).or_insert_with(|| {
                let [r, g, b] = colour.rgb;
                materials.push(CadMaterial {
                    name: colour.name.clone(),
                    diffuse: Color::rgb(r, g, b),
                    ..CadMaterial::default_material()
                });
                materials.len() - 1
            });
        }
        let name = if face.name.is_empty() {
            format!("ADVANCED_FACE {}", idx + 1)
        } else {
            face.name
        };
        geometry.push((face.id, idx));
        meshes.push(mesh);
        nodes.push(CadNode {
            name,
            parent: None,
            children: Vec::new(),
            meshes: vec![idx],
        });
    }
    if meshes.is_empty() {
        return Err(VizError::Unsupported(if skipped > 0 {
            format!(
                    "B-rep tessellation supports planar faces with holes, and cylindrical or conical faces with straight or circular edges; {skipped} face(s) skipped"
                )
        } else if file.has_entity("ADVANCED_FACE")
            || file.has_entity("MANIFOLD_SOLID_BREP")
            || file.has_entity("SHELL_BASED_SURFACE_MODEL")
        {
            "STEP B-rep geometry needs tessellation (v0.2); only tessellated STEP is supported"
                .into()
        } else {
            "no tessellated geometry found in STEP file".into()
        }));
    }

    // With product structure in the file, the nodes and placed meshes come from the product
    // tree. Otherwise the flat faces stand.
    let (meshes, nodes) = assemble(&file, meshes, &geometry, nodes);

    let mut metadata = header_metadata(&file, units);
    if skipped > 0 {
        metadata
            .properties
            .insert("skipped_faces".into(), skipped.to_string());
    }

    Ok(CadParts {
        meshes,
        materials,
        nodes,
        metadata,
    })
}

/// Metadata from the STEP/IFC header: author, time stamp, schema and description.
pub(crate) fn header_metadata(file: &StepFile, units: CadUnits) -> CadMetadata {
    let mut metadata = CadMetadata {
        units,
        ..Default::default()
    };
    if let Some(name_args) = file.header_args("FILE_NAME") {
        if let Some(stamp) = name_args.get(1).and_then(Param::as_str) {
            metadata.created = parse_step_time(stamp);
        }
        metadata.author = name_args
            .get(2)
            .and_then(Param::as_list)
            .and_then(|l| l.iter().find_map(Param::as_str))
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
    }
    if let Some(schema) = file.header_args("FILE_SCHEMA") {
        if let Some(s) = schema
            .first()
            .and_then(Param::as_list)
            .and_then(|l| l.iter().find_map(Param::as_str))
        {
            metadata.properties.insert("schema".into(), s.to_owned());
        }
    }
    if let Some(desc) = file.header_args("FILE_DESCRIPTION") {
        if let Some(s) = desc
            .first()
            .and_then(Param::as_list)
            .and_then(|l| l.iter().find_map(Param::as_str))
        {
            metadata
                .properties
                .insert("description".into(), s.to_owned());
        }
    }

    metadata
}

/// STEP time stamps look like `2026-01-02T03:04:05`, with no zone, so they are read as UTC.
fn parse_step_time(s: &str) -> Option<time::OffsetDateTime> {
    let format = time::format_description::parse_borrowed::<2>(
        "[year]-[month]-[day]T[hour]:[minute]:[second]",
    )
    .ok()?;
    time::PrimitiveDateTime::parse(s, &format)
        .ok()
        .map(|t| t.assume_utc())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unit square split into two triangles, plus a second single-triangle surface.
    const SQUARE: &str = "ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('tessellated test'),'2;1');
FILE_NAME('square.stp','2026-01-02T03:04:05',('Test Author'),('TPT'),'','','');
FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF'));
ENDSEC;
DATA;
#1=LENGTH_UNIT();
#2=NAMED_UNIT(*);
#3=SI_UNIT(.MILLI.,.METRE.);
#4=COORDINATES_LIST('',4,((0.,0.,0.),(1000.,0.,0.),(1000.,1000.,0.),(0.,1000.,0.)));
#5=TRIANGULATED_FACE('top',#4,$,$,$,((1,2,3),(1,3,4)),$);
#6=TRIANGULATED_SURFACE_SET('',$,$,(#4),((1,2,4)));
ENDSEC;
END-ISO-10303-21;
";

    #[test]
    fn tessellated_faces_become_nodes_with_units_and_metadata() {
        let parts = parse_step(SQUARE.as_bytes()).unwrap();
        assert_eq!(parts.meshes.len(), 2);
        assert_eq!(parts.nodes[0].name, "top");
        assert_eq!(parts.meshes[0].indices.len(), 6);
        assert_eq!(parts.meshes[0].vertices[2], Vec3::new(1000.0, 1000.0, 0.0));
        assert_eq!(parts.metadata.units, CadUnits::Millimeters);
        assert_eq!(parts.metadata.author.as_deref(), Some("Test Author"));
        assert_eq!(
            parts.metadata.properties.get("schema").map(String::as_str),
            Some("AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF")
        );
        assert_eq!(
            parts.metadata.created.unwrap().unix_timestamp(),
            1_767_323_045
        );
    }

    #[test]
    fn normals_point_along_the_face_winding() {
        let parts = parse_step(SQUARE.as_bytes()).unwrap();
        for n in &parts.meshes[0].normals {
            assert!((n.z - 1.0).abs() < 1e-6, "{n:?}");
        }
    }

    #[test]
    fn styled_faces_take_their_colour_and_the_rest_keep_the_default() {
        let styled = SQUARE.replace(
            "#6=TRIANGULATED_SURFACE_SET('',$,$,(#4),((1,2,4)));
",
            "#6=TRIANGULATED_SURFACE_SET('',$,$,(#4),((1,2,4)));
#30=COLOUR_RGB('red',1.,0.,0.);
#31=FILL_AREA_STYLE_COLOUR('',#30);
#32=FILL_AREA_STYLE('',(#31));
#33=SURFACE_STYLE_FILL_AREA(#32);
#34=SURFACE_SIDE_STYLE('',(#33));
#35=SURFACE_STYLE_USAGE(.BOTH.,#34);
#36=PRESENTATION_STYLE_ASSIGNMENT((#35));
#37=STYLED_ITEM('',(#36),#5);
",
        );
        let parts = parse_step(styled.as_bytes()).unwrap();
        assert_eq!(parts.meshes.len(), 2);
        let styled_index = parts.meshes[0].material_index;
        assert_ne!(styled_index, 0, "the styled face must not use the default");
        let material = &parts.materials[styled_index];
        assert_eq!(material.name, "red");
        assert_eq!(material.diffuse, Color::rgb(1.0, 0.0, 0.0));
        assert_eq!(parts.meshes[1].material_index, 0);
    }

    #[test]
    fn styles_without_a_colour_or_with_a_missing_item_are_ignored() {
        let text = SQUARE.replace(
            "#6=TRIANGULATED_SURFACE_SET('',$,$,(#4),((1,2,4)));
",
            "#6=TRIANGULATED_SURFACE_SET('',$,$,(#4),((1,2,4)));
#36=PRESENTATION_STYLE_ASSIGNMENT(());
#37=STYLED_ITEM('',(#36),#5);
#38=STYLED_ITEM('',(#36),#999);
#39=COLOUR_RGB('partial',1.,0.);
#40=FILL_AREA_STYLE_COLOUR('',#39);
#41=STYLED_ITEM('',(#40),#6);
",
        );
        let parts = parse_step(text.as_bytes()).unwrap();
        assert_eq!(parts.materials.len(), 1);
        assert!(parts.meshes.iter().all(|m| m.material_index == 0));
    }

    #[test]
    fn b_rep_only_files_are_reported_as_unsupported() {
        let brep = "ISO-10303-21;
HEADER;
FILE_NAME('b.stp','',(''),(''),'','','');
ENDSEC;
DATA;
#1=MANIFOLD_SOLID_BREP('',#2);
ENDSEC;
END-ISO-10303-21;
";
        assert!(matches!(
            parse_step(brep.as_bytes()),
            Err(VizError::Unsupported(m)) if m.contains("tessellation")
        ));
    }

    #[test]
    fn metre_units_and_complex_entities_are_read() {
        let text = SQUARE.replace(
            "#3=SI_UNIT(.MILLI.,.METRE.);",
            "#3=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT($,.METRE.));",
        );
        let parts = parse_step(text.as_bytes()).unwrap();
        assert_eq!(parts.metadata.units, CadUnits::Meters);
    }

    #[test]
    fn non_si_units_are_rejected() {
        let text = SQUARE.replace(
            "#3=SI_UNIT(.MILLI.,.METRE.);",
            "#3=CONVERSION_BASED_UNIT('INCH',#9);",
        );
        assert!(matches!(
            parse_step(text.as_bytes()),
            Err(VizError::Unsupported(_))
        ));
    }

    #[test]
    fn out_of_range_indices_are_rejected() {
        let text = SQUARE.replace("((1,2,3),(1,3,4))", "((1,2,9))");
        assert!(matches!(
            parse_step(text.as_bytes()),
            Err(VizError::Format(_))
        ));
    }

    #[test]
    fn malformed_files_are_rejected() {
        assert!(parse_step(b"not a step file").is_err());
        assert!(parse_step(b"ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n").is_err());
        assert!(parse_step(
            b"ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n#1=('unterminated\nENDSEC;\n"
        )
        .is_err());
    }

    #[test]
    fn deeply_nested_parameters_are_an_error_not_a_stack_overflow() {
        let mut deep = vec![b'('; 10_000];
        deep.extend(std::iter::repeat_n(b')', 10_000));
        let mut lx = Lexer {
            s: &deep,
            pos: 0,
            depth: 0,
        };
        assert!(lx.param().is_err());
        // Nesting within the limit still parses.
        let shallow = b"((((1))))";
        let mut lx = Lexer {
            s: shallow,
            pos: 0,
            depth: 0,
        };
        assert!(lx.param().is_ok());
    }

    #[test]
    fn extreme_triangle_index_is_an_error_not_a_panic() {
        let points = [DVec3::ZERO, DVec3::X, DVec3::Y];
        assert!(build_mesh(&points, &[[i64::MIN, 2, 3]]).is_err());
        assert!(build_mesh(&points, &[[i64::MAX, 2, 3]]).is_err());
        assert!(build_mesh(&points, &[[1, 2, 3]]).is_ok());
    }

    #[test]
    fn strings_with_doubled_quotes_are_unescaped() {
        let mut lx = Lexer {
            s: b"('it''s')",
            pos: 0,
            depth: 0,
        };
        let p = lx.param().unwrap();
        assert_eq!(p, Param::List(vec![Param::Str("it's".into())]));
    }

    #[derive(Clone, Copy)]
    enum FaceKind {
        Planar,
        Cylinder,
        Holed,
    }

    /// One closed loop of straight edges through `corners` at height `z`, using entity ids from
    /// `base` to `base + 80`. The `EDGE_LOOP` is `base + 80`.
    fn loop_entities(base: u32, corners: &[(f64, f64)], z: f64) -> String {
        let mut out = String::new();
        let n = corners.len() as u32;
        for (i, (x, y)) in corners.iter().enumerate() {
            let i = i as u32;
            out += &format!("#{}=CARTESIAN_POINT('',({x}.,{y}.,{z}.));\n", base + 10 + i);
            out += &format!("#{}=VERTEX_POINT('',#{});\n", base + 20 + i, base + 10 + i);
        }
        for i in 0..n {
            let next = (i + 1) % n;
            out += &format!("#{}=DIRECTION('',(1.,0.,0.));\n", base + 30 + i);
            out += &format!("#{}=VECTOR('',#{},1.);\n", base + 40 + i, base + 30 + i);
            out += &format!(
                "#{}=LINE('',#{},#{});\n",
                base + 50 + i,
                base + 10 + i,
                base + 40 + i
            );
            out += &format!(
                "#{}=EDGE_CURVE('',#{},#{},#{},.T.);\n",
                base + 60 + i,
                base + 20 + i,
                base + 20 + next,
                base + 50 + i
            );
            out += &format!(
                "#{}=ORIENTED_EDGE('',*,*,#{},.T.);\n",
                base + 70 + i,
                base + 60 + i
            );
        }
        let oriented: Vec<String> = (0..n).map(|i| format!("#{}", base + 70 + i)).collect();
        out += &format!("#{}=EDGE_LOOP('',({}));\n", base + 80, oriented.join(","));
        out
    }

    /// The STEP entities of one B-rep face whose entity ids start at `b`. The outline is a
    /// 1000 mm square at height `z`, and its edges are straight `LINE`s.
    fn brep_face(b: u32, name: &str, z: f64, kind: FaceKind, same_sense: bool) -> String {
        let corners = [(0.0, 0.0), (1000.0, 0.0), (1000.0, 1000.0), (0.0, 1000.0)];
        let mut out = String::new();
        let surface = match kind {
            FaceKind::Cylinder => format!(
                "#{s}=CYLINDRICAL_SURFACE('',#{a},1.);
",
                s = b,
                a = b + 1
            ),
            _ => format!(
                "#{s}=PLANE('',#{a});
",
                s = b,
                a = b + 1
            ),
        };
        out += &surface;
        out += &format!(
            "#{}=AXIS2_PLACEMENT_3D('',#{},$,$);
",
            b + 1,
            b + 2
        );
        out += &format!(
            "#{}=CARTESIAN_POINT('',(0.,0.,{z}));
",
            b + 2
        );
        for (i, (x, y)) in corners.iter().enumerate() {
            let i = i as u32;
            out += &format!(
                "#{}=CARTESIAN_POINT('',({x}.,{y}.,{z}.));
",
                b + 10 + i
            );
            out += &format!(
                "#{}=VERTEX_POINT('',#{});
",
                b + 20 + i,
                b + 10 + i
            );
        }
        for i in 0..4u32 {
            let next = (i + 1) % 4;
            out += &format!(
                "#{}=DIRECTION('',(1.,0.,0.));
",
                b + 30 + i
            );
            out += &format!(
                "#{}=VECTOR('',#{},1.);
",
                b + 40 + i,
                b + 30 + i
            );
            out += &format!(
                "#{}=LINE('',#{},#{});
",
                b + 50 + i,
                b + 10 + i,
                b + 40 + i
            );
            out += &format!(
                "#{}=EDGE_CURVE('',#{},#{},#{},.T.);
",
                b + 60 + i,
                b + 20 + i,
                b + 20 + next,
                b + 50 + i
            );
            out += &format!(
                "#{}=ORIENTED_EDGE('',*,*,#{},.T.);
",
                b + 70 + i,
                b + 60 + i
            );
        }
        out += &format!(
            "#{}=EDGE_LOOP('',(#{},#{},#{},#{}));
",
            b + 80,
            b + 70,
            b + 71,
            b + 72,
            b + 73
        );
        out += &format!(
            "#{}=FACE_OUTER_BOUND('',#{},.T.);
",
            b + 81,
            b + 80
        );
        let mut bounds = format!("#{}", b + 81);
        if matches!(kind, FaceKind::Holed) {
            // A 400 mm square hole, well inside the 1000 mm outline.
            out += &loop_entities(
                b + 1000,
                &[
                    (300.0, 300.0),
                    (700.0, 300.0),
                    (700.0, 700.0),
                    (300.0, 700.0),
                ],
                z,
            );
            out += &format!("#{}=FACE_BOUND('',#{},.T.);\n", b + 1083, b + 1080);
            bounds.push_str(&format!(",#{}", b + 1083));
        }
        let sense = if same_sense { ".T." } else { ".F." };
        out += &format!(
            "#{}=ADVANCED_FACE('{name}',({bounds}),#{},{sense});
",
            b + 82,
            b
        );
        out
    }

    fn brep_file(faces: &str) -> String {
        format!(
            "ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('b-rep test'),'2;1');
FILE_NAME('brep.stp','2026-01-02T03:04:05',('A'),('TPT'),'','','');
FILE_SCHEMA(('AP214'));
ENDSEC;
DATA;
#1=LENGTH_UNIT();
#2=NAMED_UNIT(*);
#3=SI_UNIT(.MILLI.,.METRE.);
{faces}ENDSEC;
END-ISO-10303-21;
"
        )
    }

    #[test]
    fn planar_b_rep_faces_are_tessellated_and_the_rest_are_counted() {
        let faces = [
            brep_face(100, "planar", 0.0, FaceKind::Planar, true),
            brep_face(200, "reversed", 0.0, FaceKind::Planar, false),
            brep_face(300, "cylinder", 0.0, FaceKind::Cylinder, true),
            brep_face(400, "holed", 0.0, FaceKind::Holed, true),
        ]
        .concat();
        let parts = parse_step(brep_file(&faces).as_bytes()).unwrap();

        assert_eq!(
            parts.meshes.len(),
            3,
            "the two planar faces and the holed face are meshed"
        );
        assert_eq!(parts.nodes[0].name, "planar");
        assert_eq!(parts.nodes[1].name, "reversed");
        assert_eq!(parts.nodes[2].name, "holed");
        assert_eq!(
            parts
                .metadata
                .properties
                .get("skipped_faces")
                .map(String::as_str),
            Some("1"),
            "only the cylinder is skipped"
        );
        assert_eq!(parts.metadata.units, CadUnits::Millimeters);
        assert!(parts.meshes[0]
            .vertices
            .contains(&Vec3::new(1000.0, 1000.0, 0.0)));
        // The planar face faces +Z; the reversed one faces -Z.
        for n in &parts.meshes[0].normals {
            assert!((n.z - 1.0).abs() < 1e-6, "{n:?}");
        }
        for n in &parts.meshes[1].normals {
            assert!((n.z + 1.0).abs() < 1e-6, "{n:?}");
        }
        // The holed face is the 1000 mm square less its 400 mm square hole, facing +Z.
        let holed = &parts.meshes[2];
        for n in &holed.normals {
            assert!((n.z - 1.0).abs() < 1e-6, "{n:?}");
        }
        let area: f64 = holed
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let (a, b, c) = (
                    holed.vertices[t[0] as usize].as_dvec3(),
                    holed.vertices[t[1] as usize].as_dvec3(),
                    holed.vertices[t[2] as usize].as_dvec3(),
                );
                (b - a).cross(c - a).length() / 2.0
            })
            .sum();
        assert!((area - 840_000.0).abs() < 1e-3, "area {area}");
    }

    #[test]
    fn b_rep_with_only_unsupported_faces_is_rejected_with_a_reason() {
        let faces = brep_face(100, "cylinder", 0.0, FaceKind::Cylinder, true);
        match parse_step(brep_file(&faces).as_bytes()) {
            Err(VizError::Unsupported(m)) => {
                assert!(m.contains("tessellation") && m.contains("1 face"), "{m}");
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
    }

    #[test]
    fn product_structure_becomes_the_node_hierarchy() {
        let assembly = SQUARE.replace(
            "#6=TRIANGULATED_SURFACE_SET('',$,$,(#4),((1,2,4)));
",
            "#6=TRIANGULATED_SURFACE_SET('',$,$,(#4),((1,2,4)));
#20=PRODUCT('asm','Assembly','',$);
#21=PRODUCT('part','Part','',$);
#22=PRODUCT_DEFINITION_FORMATION('','',#20);
#23=PRODUCT_DEFINITION_FORMATION('','',#21);
#24=PRODUCT_DEFINITION('design','',#22,$);
#25=PRODUCT_DEFINITION('design','',#23,$);
#26=PRODUCT_DEFINITION_SHAPE('','',#24);
#27=PRODUCT_DEFINITION_SHAPE('','',#25);
#28=SHAPE_REPRESENTATION('',(#5),$);
#29=SHAPE_DEFINITION_REPRESENTATION(#27,#28);
#30=NEXT_ASSEMBLY_USAGE_OCCURRENCE('1','','',#24,#25,$);
",
        );
        let parts = parse_step(assembly.as_bytes()).unwrap();
        let names: Vec<&str> = parts.nodes.iter().map(|n| n.name.as_str()).collect();
        // Product nodes first, then the face that no product links to.
        assert_eq!(names[0], "Assembly", "{names:?}");
        assert_eq!(names[1], "Part", "{names:?}");
        assert_eq!(parts.nodes[0].children, vec![1]);
        assert_eq!(parts.nodes[1].parent, Some(0));
        assert_eq!(parts.nodes[1].meshes, vec![0]);
        assert!(parts.nodes[0].meshes.is_empty());
        assert_eq!(parts.nodes.len(), 3);
        assert_eq!(parts.nodes[2].meshes, vec![1]);
        assert_eq!(parts.nodes[2].parent, None);
    }

    #[test]
    fn placed_occurrences_are_instanced_with_their_transforms() {
        let text = SQUARE.replace(
            "#6=TRIANGULATED_SURFACE_SET('',$,$,(#4),((1,2,4)));
",
            "#6=TRIANGULATED_SURFACE_SET('',$,$,(#4),((1,2,4)));
#20=PRODUCT('asm','Assembly','',$);
#21=PRODUCT('part','Part','',$);
#22=PRODUCT_DEFINITION_FORMATION('','',#20);
#23=PRODUCT_DEFINITION_FORMATION('','',#21);
#24=PRODUCT_DEFINITION('design','',#22,$);
#25=PRODUCT_DEFINITION('design','',#23,$);
#26=PRODUCT_DEFINITION_SHAPE('','',#24);
#27=PRODUCT_DEFINITION_SHAPE('','',#25);
#28=SHAPE_REPRESENTATION('',(#5),$);
#29=SHAPE_DEFINITION_REPRESENTATION(#27,#28);
#30=NEXT_ASSEMBLY_USAGE_OCCURRENCE('1','','',#24,#25,$);
#31=NEXT_ASSEMBLY_USAGE_OCCURRENCE('2','','',#24,#25,$);
#32=PRODUCT_DEFINITION_SHAPE('','',#30);
#33=PRODUCT_DEFINITION_SHAPE('','',#31);
#40=CARTESIAN_POINT('',(0.,0.,0.));
#41=DIRECTION('',(0.,0.,1.));
#42=DIRECTION('',(1.,0.,0.));
#43=AXIS2_PLACEMENT_3D('',#40,#41,#42);
#44=CARTESIAN_POINT('',(100.,0.,0.));
#45=AXIS2_PLACEMENT_3D('',#44,#41,#42);
#46=CARTESIAN_POINT('',(0.,200.,0.));
#47=AXIS2_PLACEMENT_3D('',#46,#41,#42);
#51=ITEM_DEFINED_TRANSFORMATION('','',#45,#43);
#53=ITEM_DEFINED_TRANSFORMATION('','',#47,#43);
#50=(REPRESENTATION_RELATIONSHIP('','',#28,#28) REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#51) SHAPE_REPRESENTATION_RELATIONSHIP());
#52=(REPRESENTATION_RELATIONSHIP('','',#28,#28) REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#53) SHAPE_REPRESENTATION_RELATIONSHIP());
#54=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#50,#32);
#55=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#52,#33);
",
        );
        let parts = parse_step(text.as_bytes()).unwrap();
        let assembly = parts
            .nodes
            .iter()
            .position(|n| n.name == "Assembly")
            .unwrap();
        let kids = &parts.nodes[assembly].children;
        assert_eq!(kids.len(), 2, "the part is used twice");
        let world_origin = |node: usize| {
            let mesh = &parts.meshes[parts.nodes[node].meshes[0]];
            mesh.transform.transform_point3(Vec3::ZERO)
        };
        assert!((world_origin(kids[0]) - Vec3::new(100.0, 0.0, 0.0)).length() < 1e-4);
        assert!((world_origin(kids[1]) - Vec3::new(0.0, 200.0, 0.0)).length() < 1e-4);
        for &k in kids {
            assert_eq!(parts.nodes[k].parent, Some(assembly));
        }
    }

    /// A closed cylindrical band, radius 1000 mm and height 2000 mm, with two circle edges and a
    /// seam line. `same_sense` sets the face's sense relative to its surface.
    fn cylinder_band(same_sense: bool) -> String {
        let sense = if same_sense { ".T." } else { ".F." };
        format!(
            "ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('cylinder test'),'2;1');
FILE_NAME('cyl.stp','2026-01-02T03:04:05',('A'),('TPT'),'','','');
FILE_SCHEMA(('AP214'));
ENDSEC;
DATA;
#1=LENGTH_UNIT();
#2=NAMED_UNIT(*);
#3=SI_UNIT(.MILLI.,.METRE.);
#10=CARTESIAN_POINT('',(0.,0.,0.));
#11=DIRECTION('',(0.,0.,1.));
#12=DIRECTION('',(1.,0.,0.));
#13=AXIS2_PLACEMENT_3D('',#10,#11,#12);
#14=CYLINDRICAL_SURFACE('',#13,1000.);
#21=CIRCLE('',#13,1000.);
#22=CARTESIAN_POINT('',(0.,0.,2000.));
#23=AXIS2_PLACEMENT_3D('',#22,#11,#12);
#24=CIRCLE('',#23,1000.);
#30=CARTESIAN_POINT('',(1000.,0.,0.));
#31=VERTEX_POINT('',#30);
#32=CARTESIAN_POINT('',(1000.,0.,2000.));
#33=VERTEX_POINT('',#32);
#34=VECTOR('',#11,1.);
#36=LINE('',#30,#34);
#40=EDGE_CURVE('',#31,#31,#21,.T.);
#41=EDGE_CURVE('',#33,#33,#24,.T.);
#42=EDGE_CURVE('',#31,#33,#36,.T.);
#50=ORIENTED_EDGE('',*,*,#40,.T.);
#51=ORIENTED_EDGE('',*,*,#42,.T.);
#52=ORIENTED_EDGE('',*,*,#41,.F.);
#53=ORIENTED_EDGE('',*,*,#42,.F.);
#60=EDGE_LOOP('',(#50,#51,#52,#53));
#61=FACE_OUTER_BOUND('',#60,.T.);
#70=ADVANCED_FACE('band',(#61),#14,{sense});
ENDSEC;
END-ISO-10303-21;
"
        )
    }

    #[test]
    fn cylindrical_band_is_tessellated_outward_with_its_area() {
        let parts = parse_step(cylinder_band(true).as_bytes()).unwrap();
        assert_eq!(parts.meshes.len(), 1);
        assert_eq!(parts.nodes[0].name, "band");
        let mesh = &parts.meshes[0];
        // Every vertex normal points away from the axis.
        for (v, n) in mesh.vertices.iter().zip(&mesh.normals) {
            let radial = DVec3::new(v.x as f64, v.y as f64, 0.0).normalize();
            assert!(n.as_dvec3().dot(radial) > 0.9, "{v:?} {n:?}");
        }
        // The band's area is 2 pi r h (about 12.566 m^2 here, in mm^2). The chords between the
        // sampled points cut a little off the curve, so allow 1%.
        let area: f64 = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let (a, b, c) = (
                    mesh.vertices[t[0] as usize].as_dvec3(),
                    mesh.vertices[t[1] as usize].as_dvec3(),
                    mesh.vertices[t[2] as usize].as_dvec3(),
                );
                (b - a).cross(c - a).length() / 2.0
            })
            .sum();
        let expected = std::f64::consts::TAU * 1000.0 * 2000.0;
        assert!(
            (area - expected).abs() / expected < 0.01,
            "area {area} vs {expected}"
        );
    }

    #[test]
    fn reversed_cylindrical_face_points_inward() {
        let parts = parse_step(cylinder_band(false).as_bytes()).unwrap();
        let mesh = &parts.meshes[0];
        for (v, n) in mesh.vertices.iter().zip(&mesh.normals) {
            let radial = DVec3::new(v.x as f64, v.y as f64, 0.0).normalize();
            assert!(n.as_dvec3().dot(radial) < -0.9, "{v:?} {n:?}");
        }
    }

    #[test]
    fn conical_frustum_is_tessellated_with_its_lateral_area() {
        // A frustum from radius 1000 mm at z = 0 to radius 500 mm at z = 2000 mm.
        let text = cylinder_band(true)
            .replace(
                "CYLINDRICAL_SURFACE('',#13,1000.)",
                "CONICAL_SURFACE('',#13,0.2,1000.)",
            )
            .replace("#24=CIRCLE('',#23,1000.);", "#24=CIRCLE('',#23,500.);")
            .replace(
                "#32=CARTESIAN_POINT('',(1000.,0.,2000.));",
                "#32=CARTESIAN_POINT('',(500.,0.,2000.));",
            );
        let parts = parse_step(text.as_bytes()).unwrap();
        let mesh = &parts.meshes[0];
        let area: f64 = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let (a, b, c) = (
                    mesh.vertices[t[0] as usize].as_dvec3(),
                    mesh.vertices[t[1] as usize].as_dvec3(),
                    mesh.vertices[t[2] as usize].as_dvec3(),
                );
                (b - a).cross(c - a).length() / 2.0
            })
            .sum();
        let slant = (2000.0f64.powi(2) + 500.0f64.powi(2)).sqrt();
        let expected = std::f64::consts::PI * (1000.0 + 500.0) * slant;
        assert!(
            (area - expected).abs() / expected < 0.01,
            "area {area} vs {expected}"
        );
        for (v, n) in mesh.vertices.iter().zip(&mesh.normals) {
            let radial = DVec3::new(v.x as f64, v.y as f64, 0.0).normalize();
            assert!(n.as_dvec3().dot(radial) > 0.9, "{v:?} {n:?}");
        }
    }

    #[test]
    fn cone_that_ends_at_its_apex_is_a_fan_with_its_lateral_area() {
        // A cone of radius 500 mm at z = 0, with its apex on the axis at z = 500 mm. Its loop is
        // the base circle and two lines that meet at the apex.
        let face = "\
#500=CONICAL_SURFACE('',#501,500.,0.785398);
#501=AXIS2_PLACEMENT_3D('',#502,$,$);
#502=CARTESIAN_POINT('',(0.,0.,0.));
#510=CARTESIAN_POINT('',(0.,0.,500.));
#511=VERTEX_POINT('',#510);
#512=CARTESIAN_POINT('',(500.,0.,0.));
#513=VERTEX_POINT('',#512);
#520=DIRECTION('',(1.,0.,0.));
#521=VECTOR('',#520,1.);
#522=LINE('',#510,#521);
#523=EDGE_CURVE('',#511,#513,#522,.T.);
#524=CIRCLE('',#525,500.);
#525=AXIS2_PLACEMENT_3D('',#502,$,$);
#526=EDGE_CURVE('',#513,#513,#524,.T.);
#527=LINE('',#512,#521);
#528=EDGE_CURVE('',#513,#511,#527,.T.);
#530=ORIENTED_EDGE('',*,*,#523,.T.);
#531=ORIENTED_EDGE('',*,*,#526,.T.);
#532=ORIENTED_EDGE('',*,*,#528,.T.);
#533=EDGE_LOOP('',(#530,#531,#532));
#534=FACE_OUTER_BOUND('',#533,.T.);
#535=ADVANCED_FACE('apex',(#534),#500,.T.);
";
        let parts = parse_step(brep_file(face).as_bytes()).unwrap();
        assert_eq!(parts.meshes.len(), 1);
        assert_eq!(parts.nodes[0].name, "apex");
        let mesh = &parts.meshes[0];
        let (mut area, mut outward) = (0.0, true);
        for t in mesh.indices.as_chunks::<3>().0 {
            let (a, b, c) = (
                mesh.vertices[t[0] as usize].as_dvec3(),
                mesh.vertices[t[1] as usize].as_dvec3(),
                mesh.vertices[t[2] as usize].as_dvec3(),
            );
            let normal = (b - a).cross(c - a);
            area += normal.length() / 2.0;
            // Every triangle faces away from the axis, as the sides of the cone do.
            let centre = (a + b + c) / 3.0;
            let radial = DVec3::new(centre.x, centre.y, 0.0);
            outward &= normal.dot(radial) > 0.0;
        }
        assert!(outward, "a triangle faces inward");
        let slant = (500.0f64.powi(2) + 500.0f64.powi(2)).sqrt();
        let expected = std::f64::consts::PI * 500.0 * slant;
        assert!(
            (area - expected).abs() / expected < 0.01,
            "area {area} vs {expected}"
        );
    }

    #[test]
    fn spherical_zone_between_two_circles_has_archimedes_area() {
        // A zone of a 1000 mm sphere, between the equator (z = 0) and z = 600 mm. Its area is
        // 2 pi R h, whatever the zone's position.
        let face = "\
#600=SPHERICAL_SURFACE('',#601,1000.);
#601=AXIS2_PLACEMENT_3D('',#602,$,$);
#602=CARTESIAN_POINT('',(0.,0.,0.));
#610=CARTESIAN_POINT('',(1000.,0.,0.));
#611=VERTEX_POINT('',#610);
#612=CIRCLE('',#601,1000.);
#613=EDGE_CURVE('',#611,#611,#612,.T.);
#620=CARTESIAN_POINT('',(800.,0.,600.));
#621=VERTEX_POINT('',#620);
#623=CARTESIAN_POINT('',(0.,0.,600.));
#622=AXIS2_PLACEMENT_3D('',#623,$,$);
#624=CIRCLE('',#622,800.);
#625=EDGE_CURVE('',#621,#621,#624,.T.);
#630=DIRECTION('',(0.,0.,1.));
#631=VECTOR('',#630,600.);
#632=LINE('',#610,#631);
#633=EDGE_CURVE('',#611,#621,#632,.T.);
#634=LINE('',#620,#631);
#635=EDGE_CURVE('',#621,#611,#634,.T.);
#640=ORIENTED_EDGE('',*,*,#613,.T.);
#641=ORIENTED_EDGE('',*,*,#633,.T.);
#642=ORIENTED_EDGE('',*,*,#625,.T.);
#643=ORIENTED_EDGE('',*,*,#635,.T.);
#644=EDGE_LOOP('',(#640,#641,#642,#643));
#645=FACE_OUTER_BOUND('',#644,.T.);
#646=ADVANCED_FACE('zone',(#645),#600,.T.);
";
        let parts = parse_step(brep_file(face).as_bytes()).unwrap();
        assert_eq!(parts.meshes.len(), 1);
        assert_eq!(parts.nodes[0].name, "zone");
        let mesh = &parts.meshes[0];
        let (mut area, mut outward) = (0.0, true);
        for t in mesh.indices.as_chunks::<3>().0 {
            let (a, b, c) = (
                mesh.vertices[t[0] as usize].as_dvec3(),
                mesh.vertices[t[1] as usize].as_dvec3(),
                mesh.vertices[t[2] as usize].as_dvec3(),
            );
            let normal = (b - a).cross(c - a);
            area += normal.length() / 2.0;
            // The sphere is centred on the origin, so the outward direction is the centroid.
            outward &= normal.dot((a + b + c) / 3.0) > 0.0;
        }
        assert!(outward, "a triangle faces inward");
        let expected = 2.0 * std::f64::consts::PI * 1000.0 * 600.0;
        assert!(
            (area - expected).abs() / expected < 0.01,
            "area {area} vs {expected}"
        );
    }
    /// The entities of one circle of a torus, in the tube section at angle `phi`: a closed loop
    /// `major + minor cos(phi)` from the axis, at height `minor sin(phi)`. Ids run from `k` to
    /// `k + 5`, and the edge is `k + 5`.
    fn torus_ring(k: u32, rho: f64, h: f64) -> String {
        format!(
            "#{k}=CARTESIAN_POINT('',({rho:.6},0.,{h:.6}));\n\
#{v}=VERTEX_POINT('',#{k});\n\
#{c}=CARTESIAN_POINT('',(0.,0.,{h:.6}));\n\
#{a}=AXIS2_PLACEMENT_3D('',#{c},$,$);\n\
#{ci}=CIRCLE('',#{a},{rho:.6});\n\
#{e}=EDGE_CURVE('',#{v},#{v},#{ci},.T.);\n",
            v = k + 1,
            c = k + 2,
            a = k + 3,
            ci = k + 4,
            e = k + 5
        )
    }

    /// A zone of a torus between tube angles `phi1` and `phi2`, with a 1000 mm major and 200 mm
    /// minor radius, as a face on a `TOROIDAL_SURFACE`.
    fn torus_face(phi1: f64, phi2: f64) -> String {
        let (major, minor) = (1000.0, 200.0);
        let ring = |phi: f64| (major + minor * phi.cos(), minor * phi.sin());
        let (rho_a, h_a) = ring(phi1);
        let (rho_b, h_b) = ring(phi2);
        format!(
            "#800=TOROIDAL_SURFACE('',#801,{major:.6},{minor:.6});\n\
#801=AXIS2_PLACEMENT_3D('',#802,$,$);\n\
#802=CARTESIAN_POINT('',(0.,0.,0.));\n\
{ring_a}{ring_b}\
#830=DIRECTION('',(0.,0.,1.));\n\
#831=VECTOR('',#830,1.);\n\
#832=LINE('',#810,#831);\n\
#833=EDGE_CURVE('',#811,#821,#832,.T.);\n\
#834=LINE('',#820,#831);\n\
#835=EDGE_CURVE('',#821,#811,#834,.T.);\n\
#840=ORIENTED_EDGE('',*,*,#815,.T.);\n\
#841=ORIENTED_EDGE('',*,*,#833,.T.);\n\
#842=ORIENTED_EDGE('',*,*,#825,.T.);\n\
#843=ORIENTED_EDGE('',*,*,#835,.T.);\n\
#844=EDGE_LOOP('',(#840,#841,#842,#843));\n\
#845=FACE_OUTER_BOUND('',#844,.T.);\n\
#846=ADVANCED_FACE('torus',(#845),#800,.T.);\n",
            ring_a = torus_ring(810, rho_a, h_a),
            ring_b = torus_ring(820, rho_b, h_b),
        )
    }

    /// Tessellates a torus zone and checks its area against `2 pi r (R dphi + r dsin)` and that
    /// every triangle faces away from the tube's centre circle.
    fn check_torus_zone(phi1: f64, phi2: f64) {
        let (major, minor) = (1000.0f64, 200.0f64);
        let parts = parse_step(brep_file(&torus_face(phi1, phi2)).as_bytes()).unwrap();
        assert_eq!(parts.meshes.len(), 1);
        let mesh = &parts.meshes[0];
        let (mut area, mut outward) = (0.0, true);
        for t in mesh.indices.as_chunks::<3>().0 {
            let (a, b, c) = (
                mesh.vertices[t[0] as usize].as_dvec3(),
                mesh.vertices[t[1] as usize].as_dvec3(),
                mesh.vertices[t[2] as usize].as_dvec3(),
            );
            let normal = (b - a).cross(c - a);
            area += normal.length() / 2.0;
            let centre = (a + b + c) / 3.0;
            let tube_centre = DVec3::new(centre.x, centre.y, 0.0).normalize() * major;
            outward &= normal.dot(centre - tube_centre) > 0.0;
        }
        assert!(outward, "a triangle faces the tube's centre");
        let expected = std::f64::consts::TAU
            * minor
            * (major * (phi2 - phi1) + minor * (phi2.sin() - phi1.sin()));
        assert!(
            (area - expected).abs() / expected.abs() < 0.01,
            "area {area} vs {expected}"
        );
    }

    #[test]
    fn outer_torus_zone_has_its_analytic_area_and_faces_outward() {
        check_torus_zone(0.0, std::f64::consts::FRAC_PI_2);
    }

    #[test]
    fn inner_torus_zone_has_its_analytic_area_and_faces_outward() {
        // The inside of the ring, where the surface faces the axis.
        check_torus_zone(std::f64::consts::FRAC_PI_2, std::f64::consts::PI);
    }
    #[test]
    fn sphere_cap_through_its_pole_has_archimedes_area() {
        // The cap of a 1000 mm sphere above z = 600 mm, with the pole at z = 1000 mm. Its loop is
        // the base circle and two lines that meet at the pole. Its area is 2 pi R h.
        let face = "\
#900=SPHERICAL_SURFACE('',#901,1000.);
#901=AXIS2_PLACEMENT_3D('',#902,$,$);
#902=CARTESIAN_POINT('',(0.,0.,0.));
#910=CARTESIAN_POINT('',(800.,0.,600.));
#911=VERTEX_POINT('',#910);
#912=CARTESIAN_POINT('',(0.,0.,600.));
#913=AXIS2_PLACEMENT_3D('',#912,$,$);
#914=CIRCLE('',#913,800.);
#915=EDGE_CURVE('',#911,#911,#914,.T.);
#920=CARTESIAN_POINT('',(0.,0.,1000.));
#921=VERTEX_POINT('',#920);
#930=DIRECTION('',(0.,0.,1.));
#931=VECTOR('',#930,1.);
#932=LINE('',#910,#931);
#933=EDGE_CURVE('',#911,#921,#932,.T.);
#934=LINE('',#920,#931);
#935=EDGE_CURVE('',#921,#911,#934,.T.);
#940=ORIENTED_EDGE('',*,*,#915,.T.);
#941=ORIENTED_EDGE('',*,*,#933,.T.);
#942=ORIENTED_EDGE('',*,*,#935,.T.);
#943=EDGE_LOOP('',(#940,#941,#942));
#944=FACE_OUTER_BOUND('',#943,.T.);
#945=ADVANCED_FACE('cap',(#944),#900,.T.);
";
        let parts = parse_step(brep_file(face).as_bytes()).unwrap();
        assert_eq!(parts.meshes.len(), 1);
        assert_eq!(parts.nodes[0].name, "cap");
        let mesh = &parts.meshes[0];
        let (mut area, mut outward) = (0.0, true);
        for t in mesh.indices.as_chunks::<3>().0 {
            let (a, b, c) = (
                mesh.vertices[t[0] as usize].as_dvec3(),
                mesh.vertices[t[1] as usize].as_dvec3(),
                mesh.vertices[t[2] as usize].as_dvec3(),
            );
            let normal = (b - a).cross(c - a);
            area += normal.length() / 2.0;
            outward &= normal.dot((a + b + c) / 3.0) > 0.0;
        }
        assert!(outward, "a triangle faces inward");
        let expected = 2.0 * std::f64::consts::PI * 1000.0 * 400.0;
        assert!(
            (area - expected).abs() / expected < 0.01,
            "area {area} vs {expected}"
        );
    }
    /// An untrimmed B-spline patch in the plane z = 0. Its control points are `(xs[i], ys[j], 0)`,
    /// with knots `0` and `1` repeated `n` times, so the patch is degree `n - 1` in each direction.
    /// Its outer loop runs through `corners`.
    fn bspline_face(
        b: u32,
        name: &str,
        xs: &[f64],
        ys: &[f64],
        corners: [(f64, f64); 4],
        same_sense: bool,
    ) -> String {
        let n = xs.len();
        let d = n - 1;
        let pid = |i: usize, j: usize| b + 100 + (i * n + j) as u32;
        let mut out = String::new();
        for (i, x) in xs.iter().enumerate() {
            for (j, y) in ys.iter().enumerate() {
                out += &format!(
                    "#{}=CARTESIAN_POINT('',({:.6},{:.6},0.));
",
                    pid(i, j),
                    x,
                    y
                );
            }
        }
        let rows = (0..n)
            .map(|i| {
                let row = (0..n)
                    .map(|j| format!("#{}", pid(i, j)))
                    .collect::<Vec<_>>()
                    .join(",");
                format!("({row})")
            })
            .collect::<Vec<_>>()
            .join(",");
        out += &format!(
            "#{b}=B_SPLINE_SURFACE_WITH_KNOTS('',{d},{d},({rows}),.UNSPECIFIED.,.F.,.F.,.F.,({n},{n}),({n},{n}),(0.,1.),(0.,1.),.UNSPECIFIED.);\n"
        );
        out += &loop_entities(b + 1000, &corners, 0.0);
        out += &format!("#{}=FACE_OUTER_BOUND('',#{},.T.);\n", b + 1081, b + 1080);
        let sense = if same_sense { ".T." } else { ".F." };
        out += &format!(
            "#{}=ADVANCED_FACE('{name}',(#{}),#{b},{sense});\n",
            b + 1082,
            b + 1081
        );
        out
    }

    /// The area of a mesh's triangles and whether each non-degenerate one faces +Z.
    fn planar_mesh_area_and_up(mesh: &CadMesh) -> (f64, bool) {
        let mut area = 0.0;
        let mut up = true;
        for t in mesh.indices.as_chunks::<3>().0 {
            let (a, b, c) = (
                mesh.vertices[t[0] as usize].as_dvec3(),
                mesh.vertices[t[1] as usize].as_dvec3(),
                mesh.vertices[t[2] as usize].as_dvec3(),
            );
            let normal = (b - a).cross(c - a);
            // A triangle collapsed to a point, as at a sector's apex, has no direction to check.
            if normal.length() < 1e-9 {
                continue;
            }
            area += normal.length() / 2.0;
            up &= normal.z > 0.0;
        }
        (area, up)
    }

    #[test]
    fn bilinear_b_spline_square_is_tessellated_with_its_area() {
        let corners = [(0.0, 0.0), (1000.0, 0.0), (1000.0, 1000.0), (0.0, 1000.0)];
        let face = bspline_face(600, "patch", &[0.0, 1000.0], &[0.0, 1000.0], corners, true);
        let parts = parse_step(brep_file(&face).as_bytes()).unwrap();
        assert_eq!(parts.meshes.len(), 1);
        assert_eq!(parts.nodes[0].name, "patch");
        let (area, up) = planar_mesh_area_and_up(&parts.meshes[0]);
        assert!((area - 1.0e6).abs() / 1.0e6 < 1e-9, "area {area}");
        assert!(up, "a triangle faces down");
    }

    #[test]
    fn quadratic_b_spline_patch_with_uneven_parameters_keeps_its_area() {
        // The x parameter is a quadratic that is not evenly spaced (x = 1200 u - 200 u^2), so the
        // grid is uneven in space. The patch still covers the 1000 mm square exactly.
        let corners = [(0.0, 0.0), (1000.0, 0.0), (1000.0, 1000.0), (0.0, 1000.0)];
        let face = bspline_face(
            700,
            "warped",
            &[0.0, 600.0, 1000.0],
            &[0.0, 500.0, 1000.0],
            corners,
            true,
        );
        let parts = parse_step(brep_file(&face).as_bytes()).unwrap();
        assert_eq!(parts.meshes.len(), 1);
        let (area, up) = planar_mesh_area_and_up(&parts.meshes[0]);
        assert!((area - 1.0e6).abs() / 1.0e6 < 1e-9, "area {area}");
        assert!(up, "a triangle faces down");
    }

    #[test]
    fn trimmed_b_spline_patch_covers_only_its_loop() {
        // The loop covers only the lower-left quarter of the flat 1000 mm patch.
        let corners = [(0.0, 0.0), (500.0, 0.0), (500.0, 500.0), (0.0, 500.0)];
        let face = bspline_face(
            800,
            "trimmed",
            &[0.0, 1000.0],
            &[0.0, 1000.0],
            corners,
            true,
        );
        let parts = parse_step(brep_file(&face).as_bytes()).unwrap();
        assert_eq!(parts.meshes.len(), 1);
        let (area, up) = planar_mesh_area_and_up(&parts.meshes[0]);
        assert!((area - 250_000.0).abs() / 250_000.0 < 1e-9, "area {area}");
        assert!(up, "a triangle faces down");
    }

    #[test]
    fn trimmed_warped_patch_maps_its_loop_through_the_nonlinear_parameters() {
        // x = 1200 u - 200 u^2 and y = 1000 v, so the loop u in [0, 0.5], v in [0, 0.5] is the
        // rectangle x in [0, 550], y in [0, 500]: area 275 000 mm^2. Finding the (u, v) of each
        // loop point needs the inverse of the nonlinear x parameter.
        let corners = [(0.0, 0.0), (550.0, 0.0), (550.0, 500.0), (0.0, 500.0)];
        let face = bspline_face(
            950,
            "warped trim",
            &[0.0, 600.0, 1000.0],
            &[0.0, 500.0, 1000.0],
            corners,
            true,
        );
        let parts = parse_step(brep_file(&face).as_bytes()).unwrap();
        assert_eq!(parts.meshes.len(), 1);
        let (area, up) = planar_mesh_area_and_up(&parts.meshes[0]);
        assert!((area - 275_000.0).abs() / 275_000.0 < 0.01, "area {area}");
        assert!(up, "a triangle faces down");
    }

    #[test]
    fn trimmed_b_spline_patch_with_a_hole_loses_the_hole() {
        // The outer loop is the whole domain. A 500 mm square hole sits in its middle.
        let outer = [(0.0, 0.0), (1000.0, 0.0), (1000.0, 1000.0), (0.0, 1000.0)];
        let hole = [
            (250.0, 250.0),
            (750.0, 250.0),
            (750.0, 750.0),
            (250.0, 750.0),
        ];
        let b = 900;
        let mut face = bspline_face(b, "holed", &[0.0, 1000.0], &[0.0, 1000.0], outer, true);
        // Add a FACE_BOUND for the hole, with its own loop at the same base offset used by the
        // helper, and list it in the face's bounds.
        face = face.replace(
            &format!("(#{})", b + 1081),
            &format!("(#{},#{})", b + 1081, b + 2081),
        );
        face += &loop_entities(b + 2000, &hole, 0.0);
        face += &format!("#{}=FACE_BOUND('',#{},.T.);\n", b + 2081, b + 2080);
        let parts = parse_step(brep_file(&face).as_bytes()).unwrap();
        assert_eq!(parts.meshes.len(), 1);
        let (area, up) = planar_mesh_area_and_up(&parts.meshes[0]);
        assert!((area - 750_000.0).abs() / 750_000.0 < 1e-9, "area {area}");
        assert!(up, "a triangle faces down");
    }
    /// A rational quarter-disc of radius 1000 mm in the plane z = 0, written as a complex entity.
    /// Its u direction is a quadratic rational arc from (1000, 0) to (0, 1000), and its v direction
    /// runs from the arc to the centre, so the patch is the sector.
    fn rational_sector_face(b: u32) -> String {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let arc = [(1000.0, 0.0), (1000.0, 1000.0), (0.0, 1000.0)];
        let weights = [1.0, w, 1.0];
        let on_arc = |i: usize| b + 100 + 2 * i as u32;
        let at_centre = |i: usize| b + 101 + 2 * i as u32;
        let mut out = String::new();
        for (i, (x, y)) in arc.iter().enumerate() {
            out += &format!("#{}=CARTESIAN_POINT('',({x:.6},{y:.6},0.));\n", on_arc(i));
            out += &format!("#{}=CARTESIAN_POINT('',(0.,0.,0.));\n", at_centre(i));
        }
        let rows = (0..3)
            .map(|i| format!("(#{},#{})", on_arc(i), at_centre(i)))
            .collect::<Vec<_>>()
            .join(",");
        let wrows = weights
            .iter()
            .map(|w| format!("({w:.9},{w:.9})"))
            .collect::<Vec<_>>()
            .join(",");
        out += &format!(
            "#{b}=(BOUNDED_SURFACE() B_SPLINE_SURFACE('',2,1,({rows}),.UNSPECIFIED.,.F.,.F.,.F.) B_SPLINE_SURFACE_WITH_KNOTS((3,3),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.) GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_SURFACE(({wrows})) REPRESENTATION_ITEM('') SURFACE());\n"
        );
        out += &loop_entities(
            b + 1000,
            &[(1000.0, 0.0), (0.0, 1000.0), (0.0, 0.0), (0.0, 0.0)],
            0.0,
        );
        out += &format!("#{}=FACE_OUTER_BOUND('',#{},.T.);\n", b + 1081, b + 1080);
        out += &format!(
            "#{}=ADVANCED_FACE('sector',(#{}),#{b},.T.);\n",
            b + 1082,
            b + 1081
        );
        out
    }

    #[test]
    fn rational_sector_patch_has_the_area_of_its_quarter_disc() {
        let parts = parse_step(brep_file(&rational_sector_face(900)).as_bytes()).unwrap();
        assert_eq!(parts.meshes.len(), 1);
        assert_eq!(parts.nodes[0].name, "sector");
        let (area, up) = planar_mesh_area_and_up(&parts.meshes[0]);
        let expected = std::f64::consts::FRAC_PI_4 * 1000.0 * 1000.0;
        // The 24 cells of the grid cut a little off each arc, so allow half a per cent.
        assert!(
            (area - expected).abs() / expected < 5e-3,
            "area {area} vs {expected}"
        );
        assert!(up, "a triangle faces down");
    }
}
