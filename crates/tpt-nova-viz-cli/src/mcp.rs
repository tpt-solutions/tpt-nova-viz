// SPDX-License-Identifier: MIT OR Apache-2.0
//! A Model Context Protocol server over stdio: newline-delimited JSON-RPC 2.0. It exposes the
//! same operations as the command line, so an agent can inspect, measure, convert and render
//! files and get back text or the path of a written image.
use crate::commands::{self, parse_axis, parse_point, parse_units, RenderOptions};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::Path;

/// Protocol revision this server speaks.
const PROTOCOL_VERSION: &str = "2024-11-05";

/// Reads requests from `input` and writes replies to `output` until input ends.
pub fn serve(input: impl BufRead, mut output: impl Write) -> io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&msg),
            Err(e) => Some(error(Value::Null, -32700, &format!("parse error: {e}"))),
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
            let (text, is_error) = match call_tool(name, &args) {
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
            "description": "Describe a point cloud (LAS, LAZ, PTS, XYZ, E57), CAD model (OBJ, STL, glTF, GLB, STEP, IFC), volume (NRRD) or DICOM folder: counts, bounds, spacing.",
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
        "info" => commands::info(Path::new(str_arg(args, "path")?)),
        "measure" => {
            let path = str_arg(args, "path")?;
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
            commands::measure(Path::new(path), kind, &points, units)
        }
        "convert" => commands::convert(
            Path::new(str_arg(args, "input")?),
            Path::new(str_arg(args, "output")?),
        ),
        "diff" => commands::diff(
            Path::new(str_arg(args, "old")?),
            Path::new(str_arg(args, "new")?),
        ),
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
            commands::render(
                Path::new(str_arg(args, "input")?),
                Path::new(str_arg(args, "output")?),
                &opts,
            )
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
}
