// SPDX-License-Identifier: MIT OR Apache-2.0
//! A Model Context Protocol server over stdio: newline-delimited JSON-RPC 2.0. It exposes the
//! same operations as the command line, so an agent can inspect, measure, convert and render
//! files and get back text or the path of a written image.
use crate::commands::{self, parse_axis, parse_point, parse_units, RenderOptions};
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
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "tpt-nova-viz",
                    "version": env!("CARGO_PKG_VERSION"),
                },
            }),
        ),
        "ping" => ok(id, json!({})),
        "tools/list" => ok(id, json!({ "tools": tool_list() })),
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
                    "level": { "type": "number", "default": 0.5 }
                },
                "required": ["input", "output"]
            }
        }
    ])
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing string argument {key:?}"))
}

fn call_tool(name: &str, args: &Value) -> Result<String, String> {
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
        "render" => {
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
            commands::render(&path_arg(args, "input")?, &path_arg(args, "output")?, &opts)
        }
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
        assert_eq!(names, ["info", "measure", "convert", "diff", "render"]);
    }

    #[test]
    fn a_failing_tool_call_is_reported_in_the_result_not_as_a_protocol_error() {
        let reply = call("tools/call", json!({ "name": "info", "arguments": {} }));
        assert!(reply.get("error").is_none());
        assert_eq!(reply["result"]["isError"], true);
    }

    #[test]
    fn measure_distance_over_the_wire_uses_the_given_units() {
        let dir = std::env::temp_dir().join("tpt-nova-viz-cli-test");
        std::fs::create_dir_all(&dir).unwrap();
        set_roots(vec![std::env::temp_dir()]);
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
