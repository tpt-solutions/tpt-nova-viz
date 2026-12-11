# Templates

Starting points for common uses. Each one is a folder you copy or generate from. None of them
needs the others.

- `viewer-app/`: a command-line app built on the `tpt-nova-viz` facade. It loads a CAD model,
  measures its surface area and enclosed volume, and writes a Markdown report. Generate it with
  [cargo-generate](https://github.com/cargo-generate/cargo-generate):

  ```sh
  cargo generate --git https://github.com/tpt-solutions/tpt-nova-viz templates/viewer-app --name my-report
  ```

  The template depends on `tpt-nova-viz` by git. Set the revision prompt to a commit to pin it.
  Its numbers are taken as millimetres; change `FILE_UNITS` in `src/main.rs` if your files differ.

- `headless-batch/`: a job file for `tpt-nova-viz run`, which renders, measures and converts a set
  of inputs with no window. Copy the folder and edit `job.toml`.

- `python/`: a script that uses the `tpt_nova_viz` Python package.

- `web/`: a single page that draws a slice of a volume in the browser through WebAssembly.
