# Headless batch

A job file that runs the `tpt-nova-viz` command line over a set of inputs, with no window. Use it
for nightly reports, thumbnails in a build, or a preview of every model in a folder.

## Use it

1. Install the command line (`cargo install --path crates/tpt-nova-viz-cli`, from a checkout of
   the repository), or use `target/release/tpt-nova-viz` after a release build.
2. Copy this folder. Put your inputs where `job.toml` expects them (`models/`, `scans/`).
3. Create the output folder (`out/`) and run:

   ```sh
   tpt-nova-viz run job.toml
   ```

Each step prints its output when it finishes, so a long job shows progress. If a step fails, the
job stops and prints the error with the step's number. The output of the steps before it is kept.

## Steps

Every command works as a step. The keys are the command's arguments:

| Command | Keys |
| --- | --- |
| `info` | `input`, `json` |
| `measure` | `input`, `kind` (`distance`, `area` or `volume`), `units` |
| `convert` | `input`, `output` |
| `diff` | `old`, `new` |
| `render` | `input`, `output`, `view`, `size`, `axis`, `index`, `window`, `level` |
| `decimate` | `input`, `output` (`.xyz` or `.pts`), `every` |
| `completions` | `shell` |

`run` and `mcp` are not job commands. A job cannot start another job.

## Checking a job before it runs

A job is read and checked in full before its first step runs. An unknown key, a missing input or
an unknown command is reported with its step number, and nothing is written.
