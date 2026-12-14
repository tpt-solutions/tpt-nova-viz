// SPDX-License-Identifier: MIT OR Apache-2.0
//! A Model Context Protocol server over stdio: newline-delimited JSON-RPC 2.0. It exposes the
//! same operations as the command line, so an agent can inspect, measure, convert and render
//! files and get back text or the path of a written image. It also takes job files, adds notes
//! to a model, and lists the bundled sample data as resources.
use crate::app;
use crate::commands::{self, parse_axis, parse_point, parse_units, RenderOptions};
use crate::job;
use crate::notes;
use crate::view;
use serde_json::{json, Value};
use std::io::{self, BufRead, Read, Write};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// Protocol revision this server speaks.
const PROTOCOL_VERSION: &str = "2024-11-05";

/// Largest request line accepted (4 MiB). A longer line gets an error reply and is discarded.
const MAX_REQUEST_BYTES: usize = 4 << 20;

/// Folders that tool calls may read and write. `None` means only the current folder.
static ROOTS: RwLock<Option<Vec<PathBuf>>> = RwLock::new(None);

/// Sets the folders the tools may read and write. Call before `serve`; a path outside them is
/// refused with a tool error.
pub fn set_roots(roots: Vec<PathBuf>) {
    *ROOTS.write().unwrap_or_else(|e| e.into_inner()) = Some(roots);
}

fn current_roots() -> Result<Vec<PathBuf>, String> {
    let guard = ROOTS.read().unwrap_or_else(|e| e.into_inner());
    match &*guard {
        Some(roots) => Ok(roots.clone()),
        None => std::env::current_dir()
            .map(|dir| vec![dir])
            .map_err(|e| format!("current folder: {e}")),
    }
}

/// Resolves `path` and checks that it lies inside one of `roots`. A file that does not exist yet
/// (an output) is checked through its parent folder. Links are resolved first, so a link that
/// leads out of a root is refused.
pub fn confine(path: &str, roots: &[PathBuf]) -> Result<PathBuf, String> {
    let p = Path::new(path);
    let resolved = if p.symlink_metadata().is_ok() {
        p.canonicalize().map_err(|e| format!("{path}: {e}"))?
    } else {
        let name = p
            .file_name()
            .ok_or_else(|| format!("{path}: no file name"))?;
        let parent = match p.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir,
            _ => Path::new("."),
        };
        parent
            .canonicalize()
            .map_err(|e| format!("{path}: {e}"))?
            .join(name)
    };
    for root in roots {
        let root = root
            .canonicalize()
            .map_err(|e| format!("root {}: {e}", root.display()))?;
        if resolved.starts_with(&root) {
            return Ok(resolved);
        }
    }
    Err(format!("{path} is outside the folders this server may use"))
}

fn path_arg(args: &Value, key: &str) -> Result<PathBuf, String> {
    let raw = str_arg(args, key)?;
    confine(raw, &current_roots()?)
}

/// Reads one request line into `line`, at most `MAX_REQUEST_BYTES` long. Returns `Ok(None)` at
/// end of input, and `Ok(Some(false))` when the line was too long and has been discarded.
fn read_request(input: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<Option<bool>> {
    line.clear();
    let n = (&mut *input)
        .take(MAX_REQUEST_BYTES as u64 + 1)
        .read_until(b'\n', line)?;
    if n == 0 {
        return Ok(None);
    }
    if n > MAX_REQUEST_BYTES {
        // Throw away the rest of the line without storing it.
        loop {
            let available = input.fill_buf()?;
            if available.is_empty() {
                break;
            }
            match available.iter().position(|&b| b == b'\n') {
                Some(at) => {
                    input.consume(at + 1);
                    break;
                }
                None => {
                    let len = available.len();
                    input.consume(len);
                }
            }
        }
        return Ok(Some(false));
    }
    Ok(Some(true))
}

/// Reads requests from `input` and writes replies to `output` until input ends.
pub fn serve(mut input: impl BufRead, mut output: impl Write) -> io::Result<()> {
    let mut raw = Vec::new();
    while let Some(complete) = read_request(&mut input, &mut raw)? {
        let reply = if !complete {
            Some(error(
                Value::Null,
                -32600,
                &format!("request longer than {MAX_REQUEST_BYTES} bytes"),
            ))
        } else {
            match std::str::from_utf8(&raw) {
                Err(_) => Some(error(
                    Value::Null,
                    -32700,
                    "parse error: request is not UTF-8",
                )),
                Ok(text) if text.trim().is_empty() => None,
                Ok(text) => match serde_json::from_str::<Value>(text) {
                    Ok(msg) => handle(&msg),
                    Err(e) => Some(error(Value::Null, -32700, &format!("parse error: {e}"))),
                },
            }
        };
        if let Some(reply) = reply {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
    Ok(())
}

/// The reply to one message, or `None` for notifications and client replies.
pub fn handle(msg: &Value) -> Option<Value> {
    let method = msg.get("method")?.as_str()?;
    // A message without an id is a notification and gets no reply.
    let id = msg.get("id")?.clone();
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    Some(match method {
        "initialize" => ok(
            id,
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {}, "resources": {} },
                "serverInfo": {
                    "name": "tpt-nova-viz",
                    "version": env!("CARGO_PKG_VERSION"),
                },
            }),
        ),
        "ping" => ok(id, json!({})),
        "tools/list" => ok(id, json!({ "tools": tool_list() })),
        "resources/list" => ok(id, json!({ "resources": resource_list() })),
        "resources/read" => {
            let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
            match read_resource(uri) {
                Ok(result) => ok(id, result),
                Err(message) => error(id, -32602, &message),
            }
        }
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            // A loader that panics on a malformed file must not end the server: report it as a
            // failed tool call, and keep serving.
            let outcome = panic::catch_unwind(AssertUnwindSafe(|| call_tool(name, &args)))
                .unwrap_or_else(|_| Err("internal error: the tool failed on this input".into()));
            let (text, is_error) = match outcome {
                Ok(text) => (text, false),
                Err(text) => (text, true),
            };
            ok(
                id,
                json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }),
            )
        }
        other => error(id, -32601, &format!("method not found: {other}")),
    })
}

fn ok(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn tool_list() -> Value {
    json!([
        {
            "name": "info",
            "description": "Describe a point cloud (LAS, PTS, XYZ, E57), CAD model (OBJ, STL, glTF, GLB, STEP, IFC), volume (NRRD) or DICOM folder: counts, bounds, spacing.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string", "description": "File or DICOM folder." } },
                "required": ["path"]
            }
        },
        {
            "name": "measure",
            "description": "Measure a CAD file. kind 'distance' takes two points; 'area' and 'volume' take none. Points are x,y,z in the given units.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "kind": { "type": "string", "enum": ["distance", "area", "volume"] },
                    "points": { "type": "array", "items": { "type": "string" }, "description": "Two 'x,y,z' strings for distance." },
                    "units": { "type": "string", "enum": ["mm", "cm", "m", "in", "ft"], "default": "mm" }
                },
                "required": ["path", "kind"]
            }
        },
        {
            "name": "convert",
            "description": "Convert a CAD file to OBJ, binary STL, glTF or GLB, chosen by the output extension.",
            "inputSchema": {
                "type": "object",
                "properties": { "input": { "type": "string" }, "output": { "type": "string" } },
                "required": ["input", "output"]
            }
        },
        {
            "name": "diff",
            "description": "Compare two revisions of a CAD file: parts added, removed, changed, and unchanged, matched by assembly path.",
            "inputSchema": {
                "type": "object",
                "properties": { "old": { "type": "string" }, "new": { "type": "string" } },
                "required": ["old", "new"]
            }
        },
        {
            "name": "render",
            "description": "Render one slice of a volume (NRRD or DICOM folder) to a PNG or JPEG file. Window and level are fractions of the value range.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "input": { "type": "string" },
                    "output": { "type": "string" },
                    "axis": { "type": "string", "enum": ["axial", "coronal", "sagittal"], "default": "axial" },
                    "index": { "type": "integer", "minimum": 0 },
                    "window": { "type": "number", "default": 1.0 },
                    "level": { "type": "number", "default": 0.5 },
                    "view": { "type": "string", "enum": ["front", "top", "iso"], "default": "iso", "description": "For CAD models and point clouds." },
                    "size": { "type": "string", "description": "WxH in pixels, for CAD models and point clouds.", "default": "800x600" }
                },
                "required": ["input", "output"]
            }
        },
        {
            "name": "screenshot",
            "description": "Snapshot a CAD model or point cloud to a PNG or JPEG, as the viewer frames it: standard front, top or iso view. This is a headless render of the file, not a capture of a live window.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "input": { "type": "string" },
                    "output": { "type": "string" },
                    "view": { "type": "string", "enum": ["front", "top", "iso"], "default": "iso" },
                    "size": { "type": "string", "description": "WxH in pixels, such as 800x600.", "default": "800x600" }
                },
                "required": ["input", "output"]
            }
        },
        {
            "name": "annotate",
            "description": "Add a note at a point of a CAD model. Notes go to a JSON sidecar file; the model file is not changed. Positions are in the model's own units.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "The CAD model." },
                    "point": { "type": "string", "description": "x,y,z in the model's units." },
                    "text": { "type": "string", "maxLength": 500 },
                    "annotations": { "type": "string", "description": "The JSON sidecar to add the note to. Created if it does not exist." }
                },
                "required": ["path", "point", "text", "annotations"]
            }
        },
        {
            "name": "run_job",
            "description": "Run a job file (TOML with [[step]] tables, the same as tpt-nova-viz run). Every file a step names must be inside the allowed folders. Steps run in order; the first failure stops the job and the steps that finished are still reported.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string", "description": "The job file." } },
                "required": ["path"]
            }
        }
    ])
}

/// Sample data bundled with the source tree, listed as resources. Only text formats are listed,
/// so every resource can be sent as text.
const SAMPLE_URI: &str = "tpt-nova-viz://samples/";
const SAMPLE_EXTENSIONS: &[&str] = &[
    "obj", "mtl", "pts", "xyz", "stp", "step", "gltf", "toml", "md", "txt", "json",
];

/// The sample folder: in the source tree when built from it, otherwise `samples` in the current
/// folder. `None` when neither exists, in which case no resources are listed.
fn sample_dir() -> Option<PathBuf> {
    [
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples"),
        PathBuf::from("samples"),
    ]
    .into_iter()
    .find(|p| p.is_dir())
}

fn sample_names() -> Vec<String> {
    let Some(dir) = sample_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| {
            Path::new(name)
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| SAMPLE_EXTENSIONS.contains(&x.to_ascii_lowercase().as_str()))
        })
        .collect();
    names.sort();
    names
}

fn resource_list() -> Value {
    let items: Vec<Value> = sample_names()
        .into_iter()
        .map(|name| {
            json!({
                "uri": format!("{SAMPLE_URI}{name}"),
                "name": name,
                "description": "Bundled sample data",
                "mimeType": "text/plain",
            })
        })
        .collect();
    json!(items)
}

/// Reads one sample. The name must match a listed file exactly, so a request cannot reach
/// outside the sample folder.
fn read_resource(uri: &str) -> Result<Value, String> {
    let name = uri
        .strip_prefix(SAMPLE_URI)
        .ok_or_else(|| format!("unknown resource {uri:?}"))?;
    if !sample_names().iter().any(|n| n == name) {
        return Err(format!("no sample named {name:?}"));
    }
    let dir = sample_dir().ok_or("the sample folder is not available")?;
    let text = std::fs::read_to_string(dir.join(name)).map_err(|e| e.to_string())?;
    Ok(json!({
        "contents": [{ "uri": uri, "mimeType": "text/plain", "text": text }]
    }))
}

/// Shared by `render` and `screenshot`: the same options as the command line.
fn render_tool(args: &Value) -> Result<String, String> {
    let mut opts = RenderOptions::default();
    if let Some(axis) = args.get("axis").and_then(Value::as_str) {
        opts.axis = parse_axis(axis)?;
    }
    if let Some(index) = args.get("index").and_then(Value::as_u64) {
        opts.index = Some(index as usize);
    }
    if let Some(w) = args.get("window").and_then(Value::as_f64) {
        opts.window = w as f32;
    }
    if let Some(l) = args.get("level").and_then(Value::as_f64) {
        opts.level = l as f32;
    }
    if let Some(v) = args.get("view").and_then(Value::as_str) {
        opts.view = view::parse_view(v)?;
    }
    if let Some(s) = args.get("size").and_then(Value::as_str) {
        let (w, h) = view::parse_size(s)?;
        opts.width = w;
        opts.height = h;
    }
    commands::render(&path_arg(args, "input")?, &path_arg(args, "output")?, &opts)
}

/// Runs a job file. Every file a step names is checked against the allowed folders before the
/// first step runs. If a step fails, the output of the steps before it is kept in the error.
fn run_job_tool(args: &Value) -> Result<String, String> {
    let job_path = path_arg(args, "path")?;
    let text =
        std::fs::read_to_string(&job_path).map_err(|e| format!("cannot read the job: {e}"))?;
    let steps = job::plan(&text)?;
    let roots = current_roots()?;
    for step in &steps {
        for path in &step.paths {
            confine(path, &roots).map_err(|e| format!("step {}: {e}", step.number))?;
        }
    }
    let mut lines: Vec<String> = Vec::new();
    match app::run_job(&steps, |line| lines.push(line)) {
        Ok(()) => Ok(lines.join("\n")),
        Err(failure) => {
            let done = lines.join("\n");
            if done.is_empty() {
                Err(failure.to_string())
            } else {
                Err(format!("{done}\n{failure}"))
            }
        }
    }
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing string argument {key:?}"))
}

fn call_tool(name: &str, args: &Value) -> Result<String, String> {
    #[cfg(test)]
    if name == "test_panic" {
        panic!("the test tool panics on purpose");
    }
    match name {
        "info" => commands::info(&path_arg(args, "path")?),
        "measure" => {
            let path = path_arg(args, "path")?;
            let kind = str_arg(args, "kind")?;
            let units = match args.get("units").and_then(Value::as_str) {
                Some(u) => parse_units(u)?,
                None => tpt_nova_viz_cad::CadUnits::Millimeters,
            };
            let points = args
                .get("points")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|p| {
                            p.as_str()
                                .ok_or_else(|| "points must be strings".to_string())
                                .and_then(parse_point)
                        })
                        .collect::<Result<Vec<_>, _>>()
                })
                .transpose()?
                .unwrap_or_default();
            commands::measure(&path, kind, &points, units)
        }
        "convert" => commands::convert(&path_arg(args, "input")?, &path_arg(args, "output")?),
        "diff" => commands::diff(&path_arg(args, "old")?, &path_arg(args, "new")?),
        "render" | "screenshot" => render_tool(args),
        "annotate" => {
            let model = path_arg(args, "path")?;
            let sidecar = path_arg(args, "annotations")?;
            let position = parse_point(str_arg(args, "point")?)?;
            notes::add_note(&model, &sidecar, position, str_arg(args, "text")?)
        }
        "run_job" => run_job_tool(args),
        other => Err(format!("unknown tool {other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(method: &str, params: Value) -> Value {
        handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })).unwrap()
    }

    #[test]
    fn initialize_reports_the_protocol_and_tools_capability() {
        let reply = call("initialize", json!({}));
        assert_eq!(reply["result"]["protocolVersion"], PROTOCOL_VERSION);
        assert!(reply["result"]["capabilities"]["tools"].is_object());
    }

    #[test]
    fn notifications_get_no_reply() {
        let msg = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert!(handle(&msg).is_none());
    }

    #[test]
    fn a_panicking_tool_is_a_failed_call_and_the_server_keeps_serving() {
        // The panic message is printed to stderr by the test harness, as expected.
        let reply = call(
            "tools/call",
            json!({ "name": "test_panic", "arguments": {} }),
        );
        assert_eq!(reply["result"]["isError"], true);
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("internal error"), "got: {text}");
        let again = call("ping", json!({}));
        assert!(
            again["result"].is_object(),
            "the next request is still answered"
        );
    }

    #[test]
    fn unknown_methods_are_errors() {
        let reply = call("nope", json!({}));
        assert_eq!(reply["error"]["code"], -32601);
    }

    #[test]
    fn tools_list_names_every_tool() {
        let reply = call("tools/list", json!({}));
        let names: Vec<&str> = reply["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "info",
                "measure",
                "convert",
                "diff",
                "render",
                "screenshot",
                "annotate",
                "run_job"
            ]
        );
    }

    #[test]
    fn a_failing_tool_call_is_reported_in_the_result_not_as_a_protocol_error() {
        let reply = call("tools/call", json!({ "name": "info", "arguments": {} }));
        assert!(reply.get("error").is_none());
        assert_eq!(reply["result"]["isError"], true);
    }

    #[test]
    fn measure_distance_over_the_wire_uses_the_given_units() {
        let dir = shared_test_root();
        let obj = dir.join("line.obj");
        std::fs::write(&obj, "v 0 0 0\nv 10 0 0\nv 0 10 0\nf 1 2 3\n").unwrap();
        let reply = call(
            "tools/call",
            json!({
                "name": "measure",
                "arguments": {
                    "path": obj.display().to_string(),
                    "kind": "distance",
                    "points": ["0,0,0", "10,0,0"],
                    "units": "cm"
                }
            }),
        );
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(text, "distance: 10.0000 cm");
        assert_eq!(reply["result"]["isError"], false);
    }

    /// The server's allowed folder is process-wide, so every test that depends on it uses this
    /// one folder. Tests that set different roots would race when run in parallel.
    fn shared_test_root() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join("tpt-nova-viz-mcp-root");
        std::fs::create_dir_all(&dir).unwrap();
        set_roots(vec![dir.clone()]);
        dir
    }

    fn tool_text(reply: &Value) -> &str {
        reply["result"]["content"][0]["text"].as_str().unwrap()
    }

    #[test]
    fn run_job_runs_steps_inside_the_roots_and_refuses_the_rest() {
        let root = shared_test_root();
        let model = root.join("job-model.obj");
        std::fs::write(&model, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let job = root.join("good.toml");
        std::fs::write(
            &job,
            format!(
                "[[step]]\ncommand = \"info\"\ninput = {:?}\n\n[[step]]\ncommand = \"measure\"\ninput = {:?}\nkind = \"area\"\n",
                model.display().to_string(),
                model.display().to_string()
            ),
        )
        .unwrap();
        let reply = call(
            "tools/call",
            json!({ "name": "run_job", "arguments": { "path": job.display().to_string() } }),
        );
        assert_eq!(reply["result"]["isError"], false, "{reply}");
        assert!(tool_text(&reply).contains("step 1: CAD model"), "{reply}");
        assert!(
            tool_text(&reply).contains("step 2: surface area"),
            "{reply}"
        );

        // A step that names a file outside the roots stops the job before anything runs.
        let outside = root.parent().unwrap().join("secret-job-input.obj");
        let bad = root.join("bad.toml");
        std::fs::write(
            &bad,
            format!(
                "[[step]]\ncommand = \"info\"\ninput = {:?}\n",
                model.display().to_string()
            ) + &format!(
                "\n[[step]]\ncommand = \"convert\"\ninput = {:?}\noutput = {:?}\n",
                outside.display().to_string(),
                root.join("out.stl").display().to_string()
            ),
        )
        .unwrap();
        let reply = call(
            "tools/call",
            json!({ "name": "run_job", "arguments": { "path": bad.display().to_string() } }),
        );
        assert_eq!(reply["result"]["isError"], true, "{reply}");
        // Every path is checked before the first step runs, so nothing ran.
        assert!(tool_text(&reply).contains("step 2"), "{reply}");
        assert!(tool_text(&reply).contains("outside"), "{reply}");
        assert!(!tool_text(&reply).contains("step 1:"), "{reply}");
        assert!(!root.join("out.stl").exists());
    }

    #[test]
    fn annotate_adds_a_note_to_a_sidecar_inside_the_roots() {
        let root = shared_test_root();
        let model = root.join("annotated.obj");
        std::fs::write(&model, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let sidecar = root.join("annotated.notes.json");
        let _ = std::fs::remove_file(&sidecar);
        let reply = call(
            "tools/call",
            json!({
                "name": "annotate",
                "arguments": {
                    "path": model.display().to_string(),
                    "point": "0.5,0.5,0",
                    "text": "check this edge",
                    "annotations": sidecar.display().to_string()
                }
            }),
        );
        assert_eq!(reply["result"]["isError"], false, "{reply}");
        assert!(tool_text(&reply).starts_with("note 1 added"), "{reply}");
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(&sidecar).unwrap()).unwrap();
        assert_eq!(doc["notes"][0]["text"], "check this edge");

        let outside = root.parent().unwrap().join("elsewhere.json");
        let reply = call(
            "tools/call",
            json!({
                "name": "annotate",
                "arguments": {
                    "path": model.display().to_string(),
                    "point": "0,0,0",
                    "text": "x",
                    "annotations": outside.display().to_string()
                }
            }),
        );
        assert_eq!(reply["result"]["isError"], true, "{reply}");
        assert!(!outside.exists());
    }

    #[test]
    fn bundled_samples_are_listed_and_read_as_resources() {
        let list = call("resources/list", json!({}));
        let uris: Vec<&str> = list["result"]["resources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["uri"].as_str().unwrap())
            .collect();
        assert!(
            uris.contains(&"tpt-nova-viz://samples/bracket.obj"),
            "{list}"
        );
        // Binary samples are not listed, because resources are sent as text.
        assert!(!uris.iter().any(|u| u.ends_with(".las")), "{list}");

        let read = call(
            "resources/read",
            json!({ "uri": "tpt-nova-viz://samples/bracket.obj" }),
        );
        let text = read["result"]["contents"][0]["text"].as_str().unwrap();
        assert!(text.lines().any(|l| l.starts_with("v ")), "{read}");

        // A name that is not a listed sample is refused, including traversal forms.
        for uri in [
            "tpt-nova-viz://samples/../Cargo.toml",
            "tpt-nova-viz://samples/nope.obj",
            "file:///etc/passwd",
        ] {
            let reply = call("resources/read", json!({ "uri": uri }));
            assert_eq!(reply["error"]["code"], -32602, "{uri}: {reply}");
        }
    }

    #[test]
    fn screenshot_and_render_take_view_and_size() {
        let root = shared_test_root();
        let model = root.join("shot.obj");
        std::fs::write(&model, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let out = root.join("shot.png");
        let reply = call(
            "tools/call",
            json!({
                "name": "screenshot",
                "arguments": {
                    "input": model.display().to_string(),
                    "output": out.display().to_string(),
                    "view": "top",
                    "size": "120x90"
                }
            }),
        );
        assert_eq!(reply["result"]["isError"], false, "{reply}");
        assert!(out.exists());
        let bad = call(
            "tools/call",
            json!({
                "name": "render",
                "arguments": {
                    "input": model.display().to_string(),
                    "output": out.display().to_string(),
                    "size": "99999x2"
                }
            }),
        );
        assert_eq!(bad["result"]["isError"], true, "{bad}");
    }

    #[test]
    fn serve_answers_each_line_and_skips_blank_ones() {
        let input = b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\n\n{bad json\n";
        let mut out = Vec::new();
        serve(&input[..], &mut out).unwrap();
        let lines: Vec<&str> = std::str::from_utf8(&out).unwrap().lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("\"id\":7"));
        assert!(lines[1].contains("-32700"));
    }

    #[test]
    fn paths_must_stay_inside_the_roots() {
        let base = std::env::temp_dir().join(format!("tpt-mcp-confine-{}", std::process::id()));
        let root = base.join("allowed");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(base.join("secret.txt"), "x").unwrap();
        std::fs::write(root.join("model.obj"), "v 0 0 0\n").unwrap();
        let roots = [root.clone()];
        assert!(confine(&root.join("model.obj").display().to_string(), &roots).is_ok());
        // An output that does not exist yet is checked through its folder.
        assert!(confine(&root.join("new.png").display().to_string(), &roots).is_ok());
        assert!(confine(&base.join("secret.txt").display().to_string(), &roots).is_err());
        assert!(confine(
            &root.join("..").join("secret.txt").display().to_string(),
            &roots
        )
        .is_err());
        assert!(confine(&base.join("out.png").display().to_string(), &roots).is_err());
        std::fs::remove_dir_all(&base).ok();
    }

    /// Crafted malformed files and arguments, sent over the wire. Each request must get a normal
    /// reply: a result or a failed call. A reply saying "internal error" means a loader panicked
    /// and the guard caught it, which is still a bug in the loader, so it fails the test.
    #[test]
    fn malformed_files_and_arguments_are_failed_calls_and_the_server_keeps_serving() {
        let root = shared_test_root().join("malformed-inputs");
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(&root).unwrap();
        let file = |name: &str, bytes: &[u8]| -> String {
            let path = root.join(name);
            std::fs::write(&path, bytes).unwrap();
            path.display().to_string()
        };
        let mut stl = vec![0u8; 80];
        stl.extend_from_slice(&u32::MAX.to_le_bytes());
        stl.extend_from_slice(&[0xAB; 10]);
        let obj = file("bad.obj", b"v 1 2\nf 1 2 99999999999999999999999\nf\n");
        let empty = file("empty.obj", b"");
        let bin_stl = file("bad.stl", &stl);
        let gltf = file(
            "bad.gltf",
            br#"{"asset":{"version":"2.0"},"nodes":[{"children":[9]}],"scenes":[{"nodes":[0]}],"scene":0}"#,
        );
        let truncated = file("truncated.gltf", br#"{"nodes": ["#);
        let nrrd = file(
            "bad.nrrd",
            b"NRRD0004\ntype: float\ndimension: 3\nsizes: -1 0 99999999999\nencoding: raw\n\n",
        );
        let pts = file("bad.pts", b"1 2\nnan x y z\n");
        let step = file(
            "bad.step",
            b"ISO-10303-21;\nHEADER;\nDATA;\n#1=CARTESIAN_POINT('unterminated\n",
        );
        let ifc = file("bad.ifc", b"ISO-10303-21;\nDATA;\n#1=IFCWALL(\nENDSEC;\n");
        let las = file("bad.las", b"LASF\x00\x01");
        let out = |name: &str| root.join(name).display().to_string();

        let requests = [
            ("info", json!({ "path": obj })),
            ("info", json!({ "path": empty })),
            ("info", json!({ "path": bin_stl })),
            ("info", json!({ "path": gltf })),
            ("info", json!({ "path": truncated })),
            ("info", json!({ "path": nrrd })),
            ("info", json!({ "path": pts })),
            ("info", json!({ "path": step })),
            ("info", json!({ "path": ifc })),
            ("info", json!({ "path": las })),
            (
                "info",
                json!({ "path": root.join("missing.obj").display().to_string() }),
            ),
            (
                "measure",
                json!({ "path": obj, "kind": "distance", "points": ["1,2"] }),
            ),
            (
                "measure",
                json!({ "path": obj, "kind": "distance", "points": ["a,b,c", "0,0,0"] }),
            ),
            (
                "measure",
                json!({ "path": obj, "kind": "distance", "points": [7] }),
            ),
            (
                "measure",
                json!({ "path": obj, "kind": "volume", "units": "furlong" }),
            ),
            ("measure", json!({ "path": bin_stl, "kind": "area" })),
            (
                "convert",
                json!({ "input": bin_stl, "output": out("a.obj") }),
            ),
            ("convert", json!({ "input": gltf, "output": out("a.stl") })),
            ("convert", json!({ "input": step, "output": out("b.glb") })),
            ("diff", json!({ "old": obj, "new": ifc })),
            ("render", json!({ "input": nrrd, "output": out("a.png") })),
            (
                "render",
                json!({ "input": obj, "output": out("b.png"), "size": "0x0" }),
            ),
            (
                "render",
                json!({ "input": pts, "output": out("c.png"), "size": "-3x2" }),
            ),
            (
                "render",
                json!({ "input": las, "output": out("d.jpg"), "view": "sideways" }),
            ),
            (
                "screenshot",
                json!({ "input": empty, "output": out("e.png") }),
            ),
            (
                "annotate",
                json!({ "path": obj, "point": "nan,0,0", "text": "x", "annotations": out("n.json") }),
            ),
            (
                "annotate",
                json!({ "path": obj, "point": "1,2", "text": "x", "annotations": out("n.json") }),
            ),
            ("run_job", json!({ "path": out("missing.toml") })),
        ];
        let mut input = String::new();
        for (name, args) in &requests {
            let call = json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": { "name": name, "arguments": args },
            });
            input.push_str(&call.to_string());
            input.push('\n');
        }
        input.push_str("{\"jsonrpc\":\"2.0\",\"id\":99,\"method\":\"ping\"}\n");

        let mut out_bytes = Vec::new();
        serve(input.as_bytes(), &mut out_bytes).unwrap();
        let lines: Vec<&str> = std::str::from_utf8(&out_bytes).unwrap().lines().collect();
        assert_eq!(lines.len(), requests.len() + 1, "one reply per request");
        for (i, line) in lines[..requests.len()].iter().enumerate() {
            let reply: Value = serde_json::from_str(line).unwrap();
            assert!(
                reply["result"].is_object() || reply["error"].is_object(),
                "request {i} got no result: {line}"
            );
            assert!(
                !line.contains("internal error"),
                "request {i} made a loader panic, which the guard caught: {line}"
            );
        }
        assert!(
            lines[requests.len()].contains("\"id\":99"),
            "the server still answers"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn an_oversized_request_gets_an_error_and_the_server_keeps_going() {
        let mut input = vec![b'x'; MAX_REQUEST_BYTES + 10];
        input.push(b'\n');
        input.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"ping\"}\n");
        let mut out = Vec::new();
        serve(&input[..], &mut out).unwrap();
        let lines: Vec<&str> = std::str::from_utf8(&out).unwrap().lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("-32600"));
        assert!(lines[1].contains("\"id\":9"));
    }
}
