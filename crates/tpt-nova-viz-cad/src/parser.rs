// SPDX-License-Identifier: MIT OR Apache-2.0
//! Format dispatch, background parsing, and the `cad_parse_system`.
use crate::{
    parse_gltf, parse_ifc, parse_obj, parse_step, parse_stl, CadModel, CadParts, CadSource,
};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Mutex;
use tpt_nova_ecs::{Entity, World};
use tpt_nova_viz_core::{VizError, VizResult};

/// A format reader. Implementations are stateless so they can be swapped at runtime
/// (`cad_parser_driver`).
pub trait CadParser: Send + Sync {
    fn name(&self) -> &'static str;
    /// Lower-case file extensions this parser handles, without the dot.
    fn extensions(&self) -> &'static [&'static str];
    fn parse_file(&self, path: &Path) -> VizResult<CadParts>;
}

struct ObjParser;
struct StlParser;
struct GltfParser;
struct StepParser;
struct IfcParser;

fn base_dir(path: &Path) -> Option<&Path> {
    path.parent()
}

impl CadParser for ObjParser {
    fn name(&self) -> &'static str {
        "obj"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["obj"]
    }
    fn parse_file(&self, path: &Path) -> VizResult<CadParts> {
        let text = std::fs::read_to_string(path)?;
        parse_obj(&text, base_dir(path))
    }
}

impl CadParser for StlParser {
    fn name(&self) -> &'static str {
        "stl"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["stl"]
    }
    fn parse_file(&self, path: &Path) -> VizResult<CadParts> {
        parse_stl(&std::fs::read(path)?)
    }
}

impl CadParser for GltfParser {
    fn name(&self) -> &'static str {
        "gltf"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["gltf", "glb"]
    }
    fn parse_file(&self, path: &Path) -> VizResult<CadParts> {
        parse_gltf(&std::fs::read(path)?, base_dir(path))
    }
}

impl CadParser for StepParser {
    fn name(&self) -> &'static str {
        "step"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["step", "stp"]
    }
    fn parse_file(&self, path: &Path) -> VizResult<CadParts> {
        parse_step(&std::fs::read(path)?)
    }
}

impl CadParser for IfcParser {
    fn name(&self) -> &'static str {
        "ifc"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["ifc"]
    }
    fn parse_file(&self, path: &Path) -> VizResult<CadParts> {
        parse_ifc(&std::fs::read(path)?)
    }
}

/// Parser table. Registering a parser for an existing name replaces it.
pub struct CadParserRegistry {
    parsers: Vec<Box<dyn CadParser>>,
}

impl Default for CadParserRegistry {
    fn default() -> Self {
        Self {
            parsers: vec![
                Box::new(ObjParser),
                Box::new(StlParser),
                Box::new(GltfParser),
                Box::new(StepParser),
                Box::new(IfcParser),
            ],
        }
    }
}

impl CadParserRegistry {
    pub fn register(&mut self, parser: Box<dyn CadParser>) {
        self.parsers.retain(|p| p.name() != parser.name());
        self.parsers.push(parser);
    }

    pub fn parser_for(&self, ext: &str) -> Option<&dyn CadParser> {
        let ext = ext.to_ascii_lowercase();
        self.parsers
            .iter()
            .find(|p| p.extensions().contains(&ext.as_str()))
            .map(|b| b.as_ref())
    }

    /// Loads `path` with the parser registered for its extension. A parser registered for a new
    /// extension is used the same way as the built-in ones.
    pub fn load(&self, path: &Path) -> VizResult<CadModel> {
        let ext = path.extension().and_then(|e| e.to_str()).ok_or_else(|| {
            VizError::InvalidArgument(format!("no extension: {}", path.display()))
        })?;
        let lower = ext.to_ascii_lowercase();
        let parser = self
            .parser_for(&lower)
            .ok_or_else(|| VizError::Unsupported(format!("no parser for .{lower}")))?;
        let source = match parser.name() {
            "obj" => CadSource::Obj { path: path.into() },
            "gltf" => CadSource::Gltf { path: path.into() },
            "stl" => CadSource::Stl { path: path.into() },
            "ifc" => CadSource::Ifc { path: path.into() },
            "step" => CadSource::Step { path: path.into() },
            other => CadSource::Custom {
                format: other,
                path: path.into(),
            },
        };
        Ok(CadModel::from_parts(source, parser.parse_file(path)?))
    }
}

/// Loads `path` with the default parser set.
pub fn load_cad(path: &Path) -> VizResult<CadModel> {
    CadParserRegistry::default().load(path)
}

/// Parses `path` on a background thread. The result arrives on the returned channel.
pub fn parse_async(path: PathBuf) -> Receiver<VizResult<CadModel>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(load_cad(&path));
    });
    rx
}

/// Outstanding background parses, polled by [`cad_parse_system`].
#[derive(Default)]
pub struct CadParseQueue {
    pending: Vec<(Entity, Mutex<Receiver<VizResult<CadModel>>>)>,
    pub failures: Vec<CadFailure>,
}

/// A background parse that failed.
#[derive(Debug)]
pub struct CadFailure {
    pub entity: Entity,
    pub error: VizError,
}

impl CadParseQueue {
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }
}

/// Starts parsing `path` for `entity`; the model is attached when ready.
pub fn request_cad_load(world: &mut World, entity: Entity, path: PathBuf) {
    if world.resource::<CadParseQueue>().is_none() {
        world.add_resource(CadParseQueue::default());
    }
    let rx = parse_async(path);
    if let Some(q) = world.resource_mut::<CadParseQueue>() {
        q.pending.push((entity, Mutex::new(rx)));
    }
}

/// Attaches completed parses to their entities and records failures. Never blocks.
pub fn cad_parse_system(world: &mut World) {
    let finished = {
        let Some(queue) = world.resource_mut::<CadParseQueue>() else {
            return;
        };
        let mut done = Vec::new();
        let mut still = Vec::new();
        for (entity, rx) in queue.pending.drain(..) {
            let polled = rx.lock().map(|r| r.try_recv());
            match polled.unwrap_or(Err(std::sync::mpsc::TryRecvError::Disconnected)) {
                Ok(result) => done.push((entity, result)),
                Err(std::sync::mpsc::TryRecvError::Empty) => still.push((entity, rx)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => done.push((
                    entity,
                    Err(VizError::Format(
                        "parser thread exited without a result".into(),
                    )),
                )),
            }
        }
        queue.pending = still;
        done
    };
    for (entity, result) in finished {
        match result {
            Ok(model) => {
                world.add_component(entity, model);
            }
            Err(error) => {
                if let Some(q) = world.resource_mut::<CadParseQueue>() {
                    q.failures.push(CadFailure { entity, error });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_and_unimplemented_formats() {
        let reg = CadParserRegistry::default();
        // STEP is routed to its parser: a missing file is an I/O error, not "unsupported".
        assert!(matches!(
            reg.load(Path::new("definitely-missing.step")),
            Err(VizError::Io(_))
        ));
        assert!(matches!(
            reg.load(Path::new("definitely-missing.ifc")),
            Err(VizError::Io(_))
        ));
        assert!(matches!(
            reg.load(Path::new("a.xyz")),
            Err(VizError::Unsupported(_))
        ));
        assert!(reg.parser_for("OBJ").is_some());
    }
}
