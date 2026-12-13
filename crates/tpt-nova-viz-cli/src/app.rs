// SPDX-License-Identifier: MIT OR Apache-2.0
//! The `tpt-nova-viz` command dispatcher: parses one command line and runs it. It lives in the
//! library so job files and other front ends can run the same commands as the binary.
use crate::commands::{self, parse_axis, parse_point, parse_units, RenderOptions};
use crate::job;
use crate::mcp;
use crate::view;
use std::path::{Path, PathBuf};
use tpt_nova_viz_cad::CadUnits;

pub const USAGE: &str = "\
tpt-nova-viz: headless tools for point clouds, CAD models and volumes

USAGE:
    tpt-nova-viz info <file-or-dicom-folder> [--json]
    tpt-nova-viz decimate <cloud.las|pts|xyz> <out.xyz|out.pts> [--every N] [--json]
    tpt-nova-viz completions <bash|zsh|powershell>
    tpt-nova-viz run <job.toml>
                        (runs the [[step]] tables in order; each step takes the
                         same arguments as its command, as keys, such as
                         command = 'render', input = 'a.nrrd', output = 'a.png')
    tpt-nova-viz measure <cad-file> distance <x,y,z> <x,y,z> [--units mm]
    tpt-nova-viz measure <cad-file> area|volume [--units mm] [--json]
    tpt-nova-viz convert <cad-file> <out.obj|out.stl|out.gltf|out.glb>
    tpt-nova-viz convert <cloud.las|pts|xyz> <out.xyz|out.pts> [--json]
    tpt-nova-viz diff <old-cad-file> <new-cad-file> [--json]
    tpt-nova-viz render <volume-file-or-dicom-folder> <out.png|out.jpg>
                        [--axis axial|coronal|sagittal] [--index N]
                        [--window W] [--level L] [--json]
    tpt-nova-viz render <cad-file-or-point-cloud> <out.png|out.jpg>
                        [--view front|top|iso] [--size WxH] [--json]
    tpt-nova-viz render <cad-file-or-point-cloud> <out-folder>
                        --turntable N [--size WxH]
                        (N frames, 1 to 360, written as frame_000.png onwards)
    tpt-nova-viz mcp [--root DIR]...
                        (tools read and write only under the given folders;
                         default: the current folder)

Units: --units takes mm, cm, m, in or ft (default mm). Files carry no unit,
so the value is what you say it is.
Render: values are normalised to 0..1 over the volume's range before
windowing, so --window and --level are fractions of that range.
Point clouds: coordinates are as stored in the file.
";

/// How a command failed: bad arguments (exit 2, usage is printed) or a failed run (exit 1).
pub enum Failure {
    Usage(String),
    Run(String),
}

impl From<String> for Failure {
    fn from(s: String) -> Self {
        Failure::Run(s)
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Usage(m) | Failure::Run(m) => f.write_str(m),
        }
    }
}

/// Runs planned job steps in order. `on_step` gets each step's line as soon as it finishes.
/// The first failure stops the job; its message names the step.
pub fn run_job(steps: &[job::Step], mut on_step: impl FnMut(String)) -> Result<(), Failure> {
    for step in steps {
        // Each step is an ordinary command line, so it cannot do more than the CLI can.
        let out = run(&step.argv)
            .map_err(|f| Failure::Run(format!("step {} failed: {f}", step.number)))?;
        on_step(format!("step {}: {out}", step.number));
    }
    Ok(())
}

/// Removes `--name value` from `args` and returns the value, if the flag was given.
fn take_flag(args: &mut Vec<String>, name: &str) -> Result<Option<String>, Failure> {
    let Some(pos) = args.iter().position(|a| a == name) else {
        return Ok(None);
    };
    if pos + 1 >= args.len() {
        return Err(Failure::Usage(format!("{name} needs a value")));
    }
    let value = args.remove(pos + 1);
    args.remove(pos);
    Ok(Some(value))
}

/// Removes a bare `--name` switch from `args` and reports whether it was there.
fn take_bool(args: &mut Vec<String>, name: &str) -> bool {
    let had = args.iter().any(|a| a == name);
    args.retain(|a| a != name);
    had
}

/// The text a command printed, or with `--json` a JSON object holding it as `message`.
fn reply(command: &str, message: &str, json: bool) -> Result<String, Failure> {
    if !json {
        return Ok(message.to_string());
    }
    serde_json::to_string_pretty(&serde_json::json!({ "command": command, "message": message }))
        .map_err(|e| Failure::Run(e.to_string()))
}

fn units_flag(args: &mut Vec<String>) -> Result<CadUnits, Failure> {
    match take_flag(args, "--units")? {
        Some(u) => Ok(parse_units(&u)?),
        None => Ok(CadUnits::Millimeters),
    }
}

pub fn run(raw: &[String]) -> Result<String, Failure> {
    let mut args: Vec<String> = raw.to_vec();
    let Some(command) = args.first().cloned() else {
        return Err(Failure::Usage("no command given".into()));
    };
    if matches!(command.as_str(), "-h" | "--help" | "help") {
        return Ok(USAGE.trim_end().to_string());
    }
    args.remove(0);
    match command.as_str() {
        "info" => {
            let json = args.iter().any(|a| a == "--json");
            args.retain(|a| a != "--json");
            let [path] = args.as_slice() else {
                return Err(Failure::Usage("info takes one file".into()));
            };
            if json {
                return Ok(commands::info_json(Path::new(path))?);
            }
            Ok(commands::info(Path::new(path))?.trim_end().to_string())
        }
        "decimate" => {
            let json = take_bool(&mut args, "--json");
            let every = take_flag(&mut args, "--every")?.unwrap_or_else(|| "2".into());
            let every: usize = every
                .parse()
                .map_err(|_| Failure::Usage(format!("bad --every {every:?}")))?;
            let [input, output] = args.as_slice() else {
                return Err(Failure::Usage(
                    "decimate takes an input and an output, such as cloud.las out.xyz --every 4"
                        .into(),
                ));
            };
            let msg = commands::decimate(Path::new(input), Path::new(output), every)?;
            reply("decimate", &msg, json)
        }
        "completions" => {
            let [shell] = args.as_slice() else {
                return Err(Failure::Usage(
                    "completions takes one shell: bash, zsh or powershell".into(),
                ));
            };
            Ok(commands::completion_script(shell)?.trim_end().to_string())
        }
        "measure" => {
            let json = take_bool(&mut args, "--json");
            let units = units_flag(&mut args)?;
            let (Some(path), Some(kind)) = (args.first().cloned(), args.get(1).cloned()) else {
                return Err(Failure::Usage(
                    "measure takes a file and a measurement".into(),
                ));
            };
            let points = args[2..]
                .iter()
                .map(|p| parse_point(p))
                .collect::<Result<Vec<_>, _>>()?;
            let msg = commands::measure(Path::new(&path), &kind, &points, units)?;
            reply("measure", &msg, json)
        }
        "convert" => {
            let json = take_bool(&mut args, "--json");
            let [input, output] = args.as_slice() else {
                return Err(Failure::Usage(
                    "convert takes an input and an output file".into(),
                ));
            };
            let msg = commands::convert(Path::new(input), Path::new(output))?;
            reply("convert", &msg, json)
        }
        "diff" => {
            let json = take_bool(&mut args, "--json");
            let [old, new] = args.as_slice() else {
                return Err(Failure::Usage("diff takes two CAD files".into()));
            };
            if json {
                return Ok(commands::diff_json(Path::new(old), Path::new(new))?);
            }
            Ok(commands::diff(Path::new(old), Path::new(new))?)
        }
        "render" => {
            let mut opts = RenderOptions::default();
            if let Some(axis) = take_flag(&mut args, "--axis")? {
                opts.axis = parse_axis(&axis)?;
            }
            if let Some(i) = take_flag(&mut args, "--index")? {
                opts.index = Some(
                    i.parse()
                        .map_err(|_| Failure::Usage(format!("bad index {i:?}")))?,
                );
            }
            if let Some(w) = take_flag(&mut args, "--window")? {
                opts.window = w
                    .parse()
                    .map_err(|_| Failure::Usage(format!("bad window {w:?}")))?;
            }
            if let Some(l) = take_flag(&mut args, "--level")? {
                opts.level = l
                    .parse()
                    .map_err(|_| Failure::Usage(format!("bad level {l:?}")))?;
            }
            if let Some(v) = take_flag(&mut args, "--view")? {
                opts.view = view::parse_view(&v).map_err(Failure::Usage)?;
            }
            if let Some(s) = take_flag(&mut args, "--size")? {
                let (w, h) = view::parse_size(&s).map_err(Failure::Usage)?;
                opts.width = w;
                opts.height = h;
            }
            if let Some(n) = take_flag(&mut args, "--turntable")? {
                opts.turntable = Some(view::parse_frames(&n).map_err(Failure::Usage)?);
            }
            let json = take_bool(&mut args, "--json");
            let [input, output] = args.as_slice() else {
                return Err(Failure::Usage(
                    "render takes an input and an output image (a folder with --turntable)".into(),
                ));
            };
            let out: PathBuf = output.into();
            let msg = commands::render(Path::new(input), &out, &opts)?;
            reply("render", &msg, json)
        }
        "run" => {
            let [job_file] = args.as_slice() else {
                return Err(Failure::Usage("run takes one job file".into()));
            };
            let text = std::fs::read_to_string(job_file)
                .map_err(|e| Failure::Run(format!("cannot read {job_file}: {e}")))?;
            let steps = job::plan(&text).map_err(Failure::Run)?;
            // Output is printed as each step finishes, so earlier results survive a failure.
            run_job(&steps, |line| println!("{line}"))?;
            Ok(String::new())
        }
        "mcp" => {
            // Tools may only touch files under these folders. Without --root, the current folder.
            let mut roots = Vec::new();
            while let Some(dir) = take_flag(&mut args, "--root")? {
                roots.push(PathBuf::from(dir));
            }
            if let Some(extra) = args.first() {
                return Err(Failure::Usage(format!("unexpected argument {extra:?}")));
            }
            if !roots.is_empty() {
                mcp::set_roots(roots);
            }
            mcp::serve(std::io::stdin().lock(), std::io::stdout().lock())
                .map_err(|e| Failure::Run(e.to_string()))?;
            Ok(String::new())
        }
        other => Err(Failure::Usage(format!("unknown command {other:?}"))),
    }
}
