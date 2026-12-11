// SPDX-License-Identifier: MIT OR Apache-2.0
//! `tpt-nova-viz`: inspect, measure, convert and render files from the command line. `mcp`
//! runs the same operations as an MCP server over stdio for AI agents.
use tpt_nova_viz_cli::commands::{self, parse_axis, parse_point, parse_units, RenderOptions};
use tpt_nova_viz_cli::job;
use tpt_nova_viz_cli::mcp;
use tpt_nova_viz_cli::view;

/// Parses `WxH`, such as `800x600`.
fn parse_size(s: &str) -> Result<(u32, u32), String> {
    let (w, h) = s
        .split_once(['x', 'X'])
        .ok_or_else(|| format!("bad size {s:?}; use WxH, such as 800x600"))?;
    let w: u32 = w.parse().map_err(|_| format!("bad width in {s:?}"))?;
    let h: u32 = h.parse().map_err(|_| format!("bad height in {s:?}"))?;
    Ok((w, h))
}

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use tpt_nova_viz_cad::CadUnits;

const USAGE: &str = "\
tpt-nova-viz: headless tools for point clouds, CAD models and volumes

USAGE:
    tpt-nova-viz info <file-or-dicom-folder> [--json]
    tpt-nova-viz decimate <cloud.las|pts|xyz> <out.xyz|out.pts> [--every N]
    tpt-nova-viz completions <bash|zsh|powershell>
    tpt-nova-viz run <job.toml>
                        (runs the [[step]] tables in order; each step takes the
                         same arguments as its command, as keys, such as
                         command = 'render', input = 'a.nrrd', output = 'a.png')
    tpt-nova-viz measure <cad-file> distance <x,y,z> <x,y,z> [--units mm]
    tpt-nova-viz measure <cad-file> area|volume [--units mm]
    tpt-nova-viz convert <cad-file> <out.obj|out.stl|out.gltf|out.glb>
    tpt-nova-viz diff <old-cad-file> <new-cad-file>
    tpt-nova-viz render <volume-file-or-dicom-folder> <out.png|out.jpg>
                        [--axis axial|coronal|sagittal] [--index N]
                        [--window W] [--level L]
    tpt-nova-viz render <cad-file-or-point-cloud> <out.png|out.jpg>
                        [--view front|top|iso] [--size WxH]
    tpt-nova-viz mcp [--root DIR]...
                        (tools read and write only under the given folders;
                         default: the current folder)

Units: --units takes mm, cm, m, in or ft (default mm). Files carry no unit,
so the value is what you say it is.
Render: values are normalised to 0..1 over the volume's range before
windowing, so --window and --level are fractions of that range.
Point clouds: info only. Coordinates are as stored in the file.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(Failure::Usage(msg)) => {
            eprintln!("error: {msg}\n\n{USAGE}");
            ExitCode::from(2)
        }
        Err(Failure::Run(msg)) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

enum Failure {
    Usage(String),
    Run(String),
}

impl From<String> for Failure {
    fn from(s: String) -> Self {
        Failure::Run(s)
    }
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

fn units_flag(args: &mut Vec<String>) -> Result<CadUnits, Failure> {
    match take_flag(args, "--units")? {
        Some(u) => Ok(parse_units(&u)?),
        None => Ok(CadUnits::Millimeters),
    }
}

fn run(raw: &[String]) -> Result<String, Failure> {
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
            Ok(commands::decimate(
                Path::new(input),
                Path::new(output),
                every,
            )?)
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
            Ok(commands::measure(Path::new(&path), &kind, &points, units)?)
        }
        "convert" => {
            let [input, output] = args.as_slice() else {
                return Err(Failure::Usage(
                    "convert takes an input and an output file".into(),
                ));
            };
            Ok(commands::convert(Path::new(input), Path::new(output))?)
        }
        "diff" => {
            let [old, new] = args.as_slice() else {
                return Err(Failure::Usage("diff takes two CAD files".into()));
            };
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
                let (w, h) = parse_size(&s).map_err(Failure::Usage)?;
                opts.width = w;
                opts.height = h;
            }
            let [input, output] = args.as_slice() else {
                return Err(Failure::Usage(
                    "render takes an input and an output image".into(),
                ));
            };
            let out: PathBuf = output.into();
            Ok(commands::render(Path::new(input), &out, &opts)?)
        }
        "run" => {
            let [job_file] = args.as_slice() else {
                return Err(Failure::Usage("run takes one job file".into()));
            };
            let text = std::fs::read_to_string(job_file)
                .map_err(|e| Failure::Run(format!("cannot read {job_file}: {e}")))?;
            let steps = job::plan(&text).map_err(Failure::Run)?;
            let mut lines = Vec::new();
            for step in &steps {
                // Each step is an ordinary command line; the first failure stops the job.
                let out = run(&step.argv).map_err(|f| {
                    let msg = match f {
                        Failure::Usage(m) | Failure::Run(m) => m,
                    };
                    Failure::Run(format!("step {} failed: {msg}", step.number))
                })?;
                lines.push(format!("step {}: {out}", step.number));
            }
            Ok(lines.join("\n"))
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
