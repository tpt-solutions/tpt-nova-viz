// SPDX-License-Identifier: MIT OR Apache-2.0
//! Batch jobs: a TOML file with one `[[step]]` table per command. Each step names the
//! command, its positional inputs and its flags as keys, for example:
//!
//! ```toml
//! [[step]]
//! command = "render"
//! input = "samples/ball.nrrd"
//! output = "out/ball.png"
//! axis = "coronal"
//!
//! [[step]]
//! command = "measure"
//! input = "samples/bracket.obj"
//! kind = "volume"
//! units = "mm"
//! ```
//!
//! A step becomes the same argument list the command line would receive, so a job cannot do
//! anything the command line cannot. Paths are relative to the current folder, as on the
//! command line. Steps run in order and the first failure stops the job.
use toml::{Table, Value};

/// One planned step: the command-line arguments it expands to, its position in the file, and
/// the file or folder paths it names. Callers that limit file access (the MCP server) check
/// `paths` before running the step.
#[derive(Debug, PartialEq)]
pub struct Step {
    pub number: usize,
    pub argv: Vec<String>,
    pub paths: Vec<String>,
}

/// Positional keys that name a file or folder, as opposed to a unit, axis or shell name.
fn is_path_key(key: &str) -> bool {
    matches!(key, "input" | "output" | "old" | "new")
}

/// Keys that are positional arguments, in the order the command takes them.
fn positional_keys(command: &str) -> Option<&'static [&'static str]> {
    Some(match command {
        "info" => &["input"],
        "decimate" => &["input", "output"],
        "completions" => &["shell"],
        "measure" => &["input", "kind"],
        "convert" => &["input", "output"],
        "diff" => &["old", "new"],
        "render" => &["input", "output"],
        _ => return None,
    })
}

/// Flags each command accepts. A flag written as `true` is a switch with no value.
fn flag_keys(command: &str) -> &'static [&'static str] {
    match command {
        "info" => &["json"],
        "decimate" => &["every"],
        "measure" => &["units"],
        "render" => &["axis", "index", "window", "level", "view", "size"],
        _ => &[],
    }
}

/// Turns the text of a job file into planned steps. Nothing is run here, so every mistake in
/// the file is reported before the first step touches a file.
pub fn plan(text: &str) -> Result<Vec<Step>, String> {
    let table: Table = toml::from_str(text).map_err(|e| format!("bad job file: {e}"))?;
    for key in table.keys() {
        if key != "step" {
            return Err(format!(
                "unknown top-level key {key:?}; a job holds [[step]] tables"
            ));
        }
    }
    let steps = match table.get("step") {
        None => return Err("job file has no [[step]] tables".into()),
        Some(Value::Array(items)) => items,
        Some(_) => return Err("step must be an array of tables: [[step]]".into()),
    };
    if steps.is_empty() {
        return Err("job file has no [[step]] tables".into());
    }
    steps
        .iter()
        .enumerate()
        .map(|(i, value)| {
            let number = i + 1;
            let step = value
                .as_table()
                .ok_or_else(|| format!("step {number} is not a table"))?;
            plan_step(step)
                .map(|(argv, paths)| Step {
                    number,
                    argv,
                    paths,
                })
                .map_err(|e| format!("step {number}: {e}"))
        })
        .collect()
}

fn plan_step(step: &Table) -> Result<(Vec<String>, Vec<String>), String> {
    let command = step
        .get("command")
        .and_then(Value::as_str)
        .ok_or("missing `command`")?;
    let positional = positional_keys(command).ok_or_else(|| {
        format!("unknown command {command:?}; use info, decimate, completions, measure, convert, diff or render")
    })?;
    let flags = flag_keys(command);

    for key in step.keys() {
        let known = key == "command"
            || key == "points"
            || positional.contains(&key.as_str())
            || flags.contains(&key.as_str());
        if !known {
            return Err(format!("{command} has no key {key:?}"));
        }
    }

    let mut argv = vec![command.to_string()];
    let mut paths = Vec::new();
    for key in positional {
        let value = step
            .get(*key)
            .ok_or_else(|| format!("{command} needs `{key}`"))?;
        let text = text_of(key, value)?;
        if is_path_key(key) {
            paths.push(text.clone());
        }
        argv.push(text);
    }
    // Measurement points, such as ["0,0,0", "10,0,0"], follow the positional arguments.
    if let Some(points) = step.get("points") {
        let Value::Array(points) = points else {
            return Err("points must be an array of \"x,y,z\" strings".into());
        };
        for p in points {
            argv.push(text_of("points", p)?);
        }
    }
    for key in flags {
        let Some(value) = step.get(*key) else {
            continue;
        };
        match value {
            Value::Boolean(true) => argv.push(format!("--{key}")),
            Value::Boolean(false) => {}
            other => {
                argv.push(format!("--{key}"));
                argv.push(text_of(key, other)?);
            }
        }
    }
    Ok((argv, paths))
}

fn text_of(key: &str, value: &Value) -> Result<String, String> {
    match value {
        Value::String(s) => Ok(s.clone()),
        Value::Integer(i) => Ok(i.to_string()),
        Value::Float(f) => Ok(f.to_string()),
        _ => Err(format!("`{key}` must be a string or a number")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_step_becomes_the_same_arguments_as_the_command_line() {
        let steps = plan(
            r#"
[[step]]
command = "render"
input = "ball.nrrd"
output = "ball.png"
axis = "coronal"
index = 4
window = 0.8
"#,
        )
        .unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(
            steps[0].argv,
            [
                "render",
                "ball.nrrd",
                "ball.png",
                "--axis",
                "coronal",
                "--index",
                "4",
                "--window",
                "0.8"
            ]
        );
    }

    #[test]
    fn measure_points_follow_the_positional_arguments() {
        let steps = plan(
            r#"
[[step]]
command = "measure"
input = "bracket.obj"
kind = "distance"
points = ["0,0,0", "10,0,0"]
units = "cm"
"#,
        )
        .unwrap();
        assert_eq!(
            steps[0].argv,
            [
                "measure",
                "bracket.obj",
                "distance",
                "0,0,0",
                "10,0,0",
                "--units",
                "cm"
            ]
        );
    }

    #[test]
    fn true_switch_has_no_value_and_false_is_dropped() {
        let steps = plan(
            "[[step]]\ncommand = \"info\"\ninput = \"scan.pts\"\njson = true\n\n[[step]]\ncommand = \"info\"\ninput = \"a.obj\"\njson = false\n",
        )
        .unwrap();
        assert_eq!(steps[0].argv, ["info", "scan.pts", "--json"]);
        assert_eq!(steps[1].argv, ["info", "a.obj"]);
    }

    #[test]
    fn unknown_key_is_reported_with_its_step_number() {
        let err = plan(
            "[[step]]\ncommand = \"info\"\ninput = \"a.obj\"\n\n[[step]]\ncommand = \"render\"\ninput = \"a.nrrd\"\noutput = \"a.png\"\nwindw = 0.5\n",
        )
        .unwrap_err();
        assert!(err.contains("step 2"), "{err}");
        assert!(err.contains("windw"), "{err}");
    }

    #[test]
    fn mcp_and_run_are_not_job_commands() {
        assert!(plan("[[step]]\ncommand = \"mcp\"\n").is_err());
        assert!(plan("[[step]]\ncommand = \"run\"\n").is_err());
    }

    #[test]
    fn missing_positional_and_missing_steps_are_errors() {
        assert!(plan("[[step]]\ncommand = \"convert\"\ninput = \"a.obj\"\n").is_err());
        assert!(plan("title = \"x\"\n").is_err());
        assert!(plan("").is_err());
    }
}
