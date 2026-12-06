// SPDX-License-Identifier: MIT OR Apache-2.0
//! Mesh-level STEP (ISO 10303-21) reader.
//!
//! Reads the exchange-structure text, builds the entity table, and extracts tessellated
//! geometry: `TRIANGULATED_FACE` and `TRIANGULATED_SURFACE_SET` entities that reference a
//! `COORDINATES_LIST`. Units come from `SI_UNIT` (millimetre, centimetre or metre).
//!
//! Not supported: B-rep geometry (`ADVANCED_FACE`, `MANIFOLD_SOLID_BREP`, ...), which needs
//! tessellation; non-SI length units; and assembly transforms beyond the node hierarchy of one
//! node per tessellated face. These return `VizError::Unsupported` where they would otherwise
//! produce wrong geometry or silently wrong scale.
//!
//! Index-list heuristic: the triangle list of a tessellated entity is taken as the first
//! argument that is a list of 3-integer lists. This was checked against hand-written fixtures,
//! not against vendor exports, so verify on real files before relying on it.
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
}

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

    /// Body of a complex entity: typed parts separated by whitespace, e.g. `(A() B(1,2))`.
    fn complex_parts(&mut self) -> VizResult<Vec<Param>> {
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
        let mut lx = Lexer { s: bytes, pos: 0 };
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
            let idx = usize::try_from(i - 1)
                .ok()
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
            meshes.push(mesh);
            nodes.push(CadNode {
                name,
                parent: None,
                children: Vec::new(),
                meshes: vec![idx],
            });
        }
    }
    if meshes.is_empty() {
        return Err(VizError::Unsupported(
            if file.has_entity("ADVANCED_FACE")
                || file.has_entity("MANIFOLD_SOLID_BREP")
                || file.has_entity("SHELL_BASED_SURFACE_MODEL")
            {
                "STEP B-rep geometry needs tessellation (v0.2); only tessellated STEP is supported"
                    .into()
            } else {
                "no tessellated geometry found in STEP file".into()
            },
        ));
    }

    let metadata = header_metadata(&file, units);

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
    fn strings_with_doubled_quotes_are_unescaped() {
        let mut lx = Lexer {
            s: b"('it''s')",
            pos: 0,
        };
        let p = lx.param().unwrap();
        assert_eq!(p, Param::List(vec![Param::Str("it's".into())]));
    }
}
