# Templates

- `viewer-app/`: a command-line app built on the `tpt-nova-viz` facade. Generate it with
  [cargo-generate](https://github.com/cargo-generate/cargo-generate):

  ```sh
  cargo generate --git https://github.com/tpt-solutions/tpt-nova-viz templates/viewer-app --name my-viewer
  ```

  The template depends on `tpt-nova-viz` by git. Set the revision prompt to a commit to pin it.
