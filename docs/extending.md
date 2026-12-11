# Extending tpt-nova-viz

This guide says where you can add behaviour, and what each point needs. The first point, adding a
CAD file format, is worked through in full and is compiled and tested in the repository, so it
is the best place to start.

| You want to... | Use | Pluggable? |
| --- | --- | --- |
| Read another CAD file format | `CadParserRegistry::register` | Yes, at run time |
| Read another point cloud format | `PointCloudFormat` plus a loader | No: add a variant and a loader in the crate |
| Write another scene or mesh format | `SceneExporter` trait | Implement it and call it yourself |
| Add a shading model | `MaterialModel` trait | No: add a name to `material_model` in the crate |
| Change how a point cloud is streamed | `PointCloudLoaderDriver` | Yes, as a driver on the registry |

## Add a CAD format

A CAD parser turns a file into `CadParts`: meshes, materials, a node tree and metadata. It
implements `CadParser`:

```rust
pub trait CadParser: Send + Sync {
    fn name(&self) -> &'static str;
    fn extensions(&self) -> &'static [&'static str];
    fn parse_file(&self, path: &Path) -> VizResult<CadParts>;
}
```

Here is a parser for a made-up text format, `.tri`, with one triangle per line. The complete code
is `crates/tpt-nova-viz-cad/tests/custom_parser.rs`, and the test there checks each step below.

1. **Parse the file.** Return `VizError::Format` with a line number for bad input. Never panic on
   file contents: a loader gets hostile files too.

   ```rust
   fn parse_file(&self, path: &Path) -> VizResult<CadParts> {
       let text = std::fs::read_to_string(path)?;
       let mut vertices = Vec::new();
       for (line_no, line) in text.lines().enumerate() {
           // ... read nine numbers per line, three corners of a triangle ...
       }
       let indices: Vec<u32> = (0..vertices.len() as u32).collect();
       let normals = vec![Vec3::Z; vertices.len()];
       Ok(CadParts {
           meshes: vec![CadMesh { vertices, normals, indices, material_index: 0,
                                  transform: Mat4::IDENTITY }],
           materials: vec![CadMaterial::default_material()],
           nodes: vec![CadNode { name: "tri".into(), parent: None,
                                 children: Vec::new(), meshes: vec![0] }],
           metadata: CadMetadata::default(),
       })
   }
   ```

2. **Name the parser and its extensions.** Extensions are lower case, without the dot.

   ```rust
   fn name(&self) -> &'static str { "tri" }
   fn extensions(&self) -> &'static [&'static str] { &["tri"] }
   ```

3. **Register it, then load.** `register` replaces any parser with the same name, so a built-in
   can be overridden the same way.

   ```rust
   let mut registry = CadParserRegistry::default();
   registry.register(Box::new(TriParser));
   let model = registry.load(Path::new("part.tri"))?;
   ```

   The model's `source` is `CadSource::Custom { format: "tri", .. }`, so the rest of the pipeline
   knows where it came from.

Two things to watch:

- **Bounds are computed for you**, from the mesh vertices after their transforms. Give every
  vertex a finite value, because a NaN makes the bounds unusable.
- **Limits matter for files from strangers.** Cap the number of triangles, the nesting depth and
  any allocation sized from a number in the file. The built-in parsers do this with the limits in
  `tpt_nova_viz_core::limits`.

Once a parser is registered, the command line and the viewer still need a way to choose it. The
CLI and viewer currently decide the file kind from a fixed list of extensions, so a custom
extension is loaded only by code that calls the registry. Adding the extension to the CLI's list
is a small change in `crates/tpt-nova-viz-cli/src/commands.rs`.

## Add a point cloud format

Point formats are an enum, `PointCloudFormat`, and `loader_for` maps each variant to a loader that
implements `PointLoader`. A loader streams points to a sink in batches, so a large file never has
to fit in memory. To add a format:

1. Add a variant to `PointCloudFormat`, with its extensions in `from_path`.
2. Implement `PointLoader` for it in `crates/tpt-nova-viz-pointcloud/src/loader.rs`. Reject
   non-finite values and bad headers with an error, and bound every allocation by the file's real
   length.
3. Return the loader from `loader_for`.

The loader is not a plug-in point at run time. This keeps the set of formats small enough to
review. Add a fuzz target for the new loader under `fuzz/fuzz_targets/` as well, so the hostile-input
checks run on it in CI.

## Write another scene format

Writers implement `SceneExporter`:

```rust
pub trait SceneExporter: Send + Sync {
    fn name(&self) -> &'static str;
    fn export(&self, model: &CadModel, path: &Path) -> VizResult<()>;
}
```

There is no registry for writers. Implement the trait and call `export` on your value. The
built-in `ObjExporter`, `StlExporter` and `GltfExporter` in `tpt-nova-viz-export` show the pattern.
Write to a temporary file and rename it when the write succeeds, so a failed export does not leave
a half-written file behind.

## Add a shading model

Shading models implement `MaterialModel`, and `material_model(name)` picks one by name. That lookup
is a `match` in `crates/tpt-nova-viz-cad/src/material.rs`, so a new model means a new arm there.
The CAD renderer, the viewer and the command line all take the name, so once it is in the match,
every front end can use it.

## Keep your extension out of the repository

Build your extension in your own crate, depend on `tpt-nova-viz-cad` (or the `tpt-nova-viz` facade),
and call `CadParserRegistry` from your own binary. Nothing in the repository has to change for a
CAD parser. The worked example is the template for that crate.
