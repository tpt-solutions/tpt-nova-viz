// SPDX-License-Identifier: MIT OR Apache-2.0
//! The operations behind both the command line and the MCP tools. Each returns the text to show
//! on success, or a message on failure. Lengths are in the units the caller names; the files
//! themselves carry no unit, so the caller says what they are in.
use crate::view::{self, ViewName};
use serde_json::json;
use std::path::Path;
use tpt_nova_viz_cad::{load_cad, CadUnits};
use tpt_nova_viz_core::{Aabb, DVec3};
use tpt_nova_viz_export::{write_gltf, write_image, write_obj, write_stl_binary};
use tpt_nova_viz_measure::{polygon_area, triangle_mesh_volume};
use tpt_nova_viz_pointcloud::{load_file, Point};
use tpt_nova_viz_volume::{
    load_dicom_dir, load_volume, render_slice, source_for_path, Axis, Volume,
};

/// Result of an operation: text for the user, or the reason it failed.
pub type CmdResult = Result<String, String>;

fn fail(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Short name of a unit, as printed after a value.
pub fn unit_suffix(units: CadUnits) -> &'static str {
    match units {
        CadUnits::Millimeters => "mm",
        CadUnits::Centimeters => "cm",
        CadUnits::Meters => "m",
        CadUnits::Inches => "in",
        CadUnits::Feet => "ft",
    }
}

/// Parses a unit name such as `mm` or `inches`.
pub fn parse_units(s: &str) -> Result<CadUnits, String> {
    CadUnits::parse(s).ok_or_else(|| format!("unknown unit {s:?}; use mm, cm, m, in or ft"))
}

/// Parses `x,y,z` into a point in the caller's units.
pub fn parse_point(s: &str) -> Result<DVec3, String> {
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() != 3 {
        return Err(format!("point {s:?} must look like x,y,z"));
    }
    let mut v = [0.0f64; 3];
    for (slot, text) in v.iter_mut().zip(parts) {
        *slot = text
            .trim()
            .parse()
            .map_err(|_| format!("point {s:?} has a value that is not a number"))?;
    }
    if !v.iter().all(|c| c.is_finite()) {
        return Err(format!("point {s:?} must be finite"));
    }
    Ok(DVec3::from_array(v))
}

/// The kinds of file the commands accept, decided from the path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    PointCloud,
    Cad,
    Volume,
    DicomFolder,
}

pub fn file_kind(path: &Path) -> Result<FileKind, String> {
    if path.is_dir() {
        return Ok(FileKind::DicomFolder);
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "las" | "laz" | "pts" | "xyz" | "e57" => Ok(FileKind::PointCloud),
        "obj" | "stl" | "gltf" | "glb" | "step" | "stp" | "ifc" => Ok(FileKind::Cad),
        "nrrd" | "nhdr" => Ok(FileKind::Volume),
        _ => Err(format!(
            "{}: unsupported file type (point clouds: las pts xyz e57; CAD: obj stl gltf glb step ifc; volumes: nrrd, or a DICOM folder)",
            path.display()
        )),
    }
}

fn bounds_of(points: &[Point]) -> Aabb {
    Aabb::from_points(points.iter().map(|p| p.position))
}

fn fmt_vec(v: DVec3) -> String {
    format!("({:.4}, {:.4}, {:.4})", v.x, v.y, v.z)
}

/// Describes a file: its kind, size and bounds.
pub fn info(path: &Path) -> CmdResult {
    match file_kind(path)? {
        FileKind::PointCloud => {
            let points = load_file(path).map_err(fail)?;
            let b = bounds_of(&points);
            let mut out = format!(
                "point cloud: {}\npoints: {}\n",
                path.display(),
                points.len()
            );
            if !points.is_empty() {
                out.push_str(&format!(
                    "min: {}\nmax: {}\n",
                    fmt_vec(b.min),
                    fmt_vec(b.max)
                ));
            }
            out.push_str("coordinates: as stored in the file (no unit field)\n");
            Ok(out)
        }
        FileKind::Cad => {
            let model = load_cad(path).map_err(fail)?;
            let size = model.bounds.size();
            let mut text = format!(
                "CAD model: {}\nmeshes: {}\ntriangles: {}\nnodes: {}\nmaterials: {}\nunits (metadata): {:?}\nbounds min: {} (file units)\nbounds max: {} (file units)\nsize: {:.4} x {:.4} x {:.4} (file units)\n",
                path.display(),
                model.meshes.len(),
                model.triangle_count(),
                model.nodes.len(),
                model.materials.len(),
                model.metadata.units,
                fmt_vec(model.bounds.min),
                fmt_vec(model.bounds.max),
                size.x,
                size.y,
                size.z,
            );
            for w in &model.metadata.warnings {
                text.push_str(&format!("warning: {w}\n"));
            }
            Ok(text)
        }
        FileKind::Volume | FileKind::DicomFolder => {
            let volume = read_volume(path)?;
            let (lo, hi) = volume.min_max();
            Ok(format!(
                "volume: {}\nvoxels: {} x {} x {}\nspacing: {:.6} x {:.6} x {:.6} m\nvalue range: {lo} .. {hi}\n",
                path.display(),
                volume.dims[0],
                volume.dims[1],
                volume.dims[2],
                volume.spacing.x,
                volume.spacing.y,
                volume.spacing.z,
            ))
        }
    }
}

fn read_volume(path: &Path) -> Result<Volume, String> {
    if path.is_dir() {
        return load_dicom_dir(path).map(|(v, _)| v).map_err(fail);
    }
    let source =
        source_for_path(path).ok_or_else(|| format!("{}: not a volume file", path.display()))?;
    load_volume(&source).map_err(fail)
}

/// Triangles of a CAD file, in metres.
fn triangles_m(path: &Path, units: CadUnits) -> Result<Vec<[DVec3; 3]>, String> {
    let model = load_cad(path).map_err(fail)?;
    let scale = units.meters_per_unit();
    let mut out = Vec::with_capacity(model.triangle_count());
    for mesh in &model.meshes {
        let world = tpt_nova_viz_core::widen(mesh.transform);
        for t in mesh.indices.as_chunks::<3>().0 {
            let p = |i: u32| world.transform_point3(mesh.vertices[i as usize].as_dvec3()) * scale;
            out.push([p(t[0]), p(t[1]), p(t[2])]);
        }
    }
    Ok(out)
}

/// Measures a CAD file. `distance` takes two points in the caller's units; `area` and `volume`
/// take none. Results are printed in the same units, squared or cubed where needed.
pub fn measure(path: &Path, kind: &str, points: &[DVec3], units: CadUnits) -> CmdResult {
    let suffix = unit_suffix(units);
    let per_unit = units.meters_per_unit();
    match kind {
        "distance" => {
            let [a, b] = points else {
                return Err("distance needs exactly two points".into());
            };
            // The points are already in the caller's units, so the distance is too.
            let d = (*b - *a).length();
            Ok(format!("distance: {d:.4} {suffix}"))
        }
        "area" => {
            let tris = triangles_m(path, units)?;
            let area: f64 = tris.iter().map(|t| polygon_area(t).unwrap_or(0.0)).sum();
            Ok(format!(
                "surface area: {:.4} {suffix}^2",
                area / (per_unit * per_unit)
            ))
        }
        "volume" => {
            let tris = triangles_m(path, units)?;
            let vol = triangle_mesh_volume(&tris);
            Ok(format!(
                "volume: {:.4} {suffix}^3 (exact for closed meshes)",
                vol / (per_unit * per_unit * per_unit)
            ))
        }
        other => Err(format!(
            "unknown measurement {other:?}; use distance, area or volume"
        )),
    }
}

/// Converts a CAD file. The output format follows the output extension: OBJ, STL (binary),
/// or glTF/GLB.
pub fn convert(input: &Path, output: &Path) -> CmdResult {
    let ext = output
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(file_kind(input)?, FileKind::PointCloud) {
        if ext != "xyz" && ext != "pts" {
            return Err(format!(
                "cannot write .{ext} from a point cloud; use xyz or pts"
            ));
        }
        let points = load_file(input).map_err(fail)?;
        std::fs::write(output, point_text(points.iter(), &ext)).map_err(fail)?;
        return Ok(format!(
            "wrote {} points to {}",
            points.len(),
            output.display()
        ));
    }
    let model = load_cad(input).map_err(fail)?;
    match ext.as_str() {
        "obj" => std::fs::write(output, write_obj(&model)).map_err(fail)?,
        "stl" => std::fs::write(output, write_stl_binary(&model)).map_err(fail)?,
        "gltf" | "glb" => write_gltf(&model, output).map_err(fail)?,
        other => return Err(format!("cannot write .{other}; use obj, stl, gltf or glb")),
    }
    Ok(format!(
        "wrote {} ({} triangles)",
        output.display(),
        model.triangle_count()
    ))
}

/// Compares two revisions of a CAD file by part path and geometry, listing the parts added,
/// removed and changed. Geometry is compared in file units, to the default tolerance.
pub fn diff(old: &Path, new: &Path) -> CmdResult {
    let a = load_cad(old).map_err(fail)?;
    let b = load_cad(new).map_err(fail)?;
    let d = tpt_nova_viz_cad::diff_models(&a, &b, tpt_nova_viz_cad::DiffTolerance::default());
    let section = |title: &str, items: &[String]| {
        let mut s = format!(
            "{title}: {}
",
            items.len()
        );
        for item in items {
            s.push_str(&format!(
                "  {item}
"
            ));
        }
        s
    };
    Ok(format!(
        "{}{}{}{}",
        section("added", &d.added),
        section("removed", &d.removed),
        section("changed", &d.changed),
        section("unchanged", &d.unchanged),
    )
    .trim_end()
    .to_string())
}

/// `info` as a JSON object, for scripts. The keys follow the text output.
pub fn info_json(path: &Path) -> CmdResult {
    let shown = path.display().to_string();
    let value = match file_kind(path)? {
        FileKind::PointCloud => {
            let points = load_file(path).map_err(fail)?;
            let b = bounds_of(&points);
            let mut v = json!({
                "kind": "point_cloud",
                "path": shown,
                "points": points.len(),
                "coordinates": "as stored in the file (no unit field)",
            });
            if !points.is_empty() {
                v["bounds_min"] = json!(b.min.to_array());
                v["bounds_max"] = json!(b.max.to_array());
            }
            v
        }
        FileKind::Cad => {
            let model = load_cad(path).map_err(fail)?;
            json!({
                "kind": "cad",
                "path": shown,
                "meshes": model.meshes.len(),
                "triangles": model.triangle_count(),
                "nodes": model.nodes.len(),
                "materials": model.materials.len(),
                "units": format!("{:?}", model.metadata.units),
                "bounds_min": model.bounds.min.to_array(),
                "bounds_max": model.bounds.max.to_array(),
                "warnings": model.metadata.warnings,
            })
        }
        FileKind::Volume | FileKind::DicomFolder => {
            let volume = read_volume(path)?;
            let (lo, hi) = volume.min_max();
            json!({
                "kind": "volume",
                "path": shown,
                "voxels": volume.dims,
                "spacing_m": volume.spacing.to_array(),
                "value_range": [lo, hi],
            })
        }
    };
    serde_json::to_string_pretty(&value).map_err(fail)
}

/// Writes every `every`-th point of a point cloud to an XYZ or PTS text file. Each line is
/// `x y z intensity r g b`; a PTS file starts with its point count.
pub fn decimate(input: &Path, output: &Path, every: usize) -> CmdResult {
    if every == 0 {
        return Err("--every must be at least 1".into());
    }
    let ext = output
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if ext != "xyz" && ext != "pts" {
        return Err(format!("cannot write .{ext}; use xyz or pts"));
    }
    let points = load_file(input).map_err(fail)?;
    let kept: Vec<&Point> = points.iter().step_by(every).collect();
    std::fs::write(output, point_text(kept.iter().copied(), &ext)).map_err(fail)?;
    Ok(format!(
        "wrote {} of {} points to {}",
        kept.len(),
        points.len(),
        output.display()
    ))
}

/// Text for points in the XYZ or PTS layout. Each line is `x y z intensity r g b`, and a PTS
/// file starts with its point count.
fn point_text<'a>(points: impl ExactSizeIterator<Item = &'a Point>, ext: &str) -> String {
    let mut text = String::new();
    if ext == "pts" {
        text.push_str(&format!("{}\n", points.len()));
    }
    for p in points {
        text.push_str(&format!(
            "{} {} {} {} {} {} {}\n",
            p.position.x, p.position.y, p.position.z, p.intensity, p.rgb[0], p.rgb[1], p.rgb[2]
        ));
    }
    text
}

/// `diff` as a JSON object with the four lists: `added`, `removed`, `changed` and `unchanged`.
pub fn diff_json(old: &Path, new: &Path) -> CmdResult {
    let a = load_cad(old).map_err(fail)?;
    let b = load_cad(new).map_err(fail)?;
    let d = tpt_nova_viz_cad::diff_models(&a, &b, tpt_nova_viz_cad::DiffTolerance::default());
    serde_json::to_string_pretty(&json!({
        "added": d.added,
        "removed": d.removed,
        "changed": d.changed,
        "unchanged": d.unchanged,
    }))
    .map_err(fail)
}

/// A completion script for `shell` (`bash`, `zsh` or `powershell`) that completes the command
/// names. Source it from your shell profile.
pub fn completion_script(shell: &str) -> CmdResult {
    const COMMANDS: &str = "info measure convert diff render decimate run completions mcp help";
    match shell {
        "bash" => Ok(format!(
            "_tpt_nova_viz() {{\n  if [ \"$COMP_CWORD\" -eq 1 ]; then\n    COMPREPLY=( $(compgen -W \"{COMMANDS}\" -- \"${{COMP_WORDS[COMP_CWORD]}}\") )\n  fi\n}}\ncomplete -F _tpt_nova_viz tpt-nova-viz\n"
        )),
        "zsh" => Ok(format!(
            "#compdef tpt-nova-viz\n_arguments '1:command:({COMMANDS})'\n"
        )),
        "powershell" => Ok(format!(
            "Register-ArgumentCompleter -Native -CommandName tpt-nova-viz -ScriptBlock {{\n    param($wordToComplete, $commandAst, $cursorPosition)\n    '{}'.Split(' ') |\n        Where-Object {{ $_ -like \"$wordToComplete*\" }} |\n        ForEach-Object {{ [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_) }}\n}}\n",
            COMMANDS
        )),
        other => Err(format!("unknown shell {other:?}; use bash, zsh or powershell")),
    }
}

/// Parses an axis name.
pub fn parse_axis(s: &str) -> Result<Axis, String> {
    match s.to_ascii_lowercase().as_str() {
        "axial" | "z" => Ok(Axis::Axial),
        "coronal" | "y" => Ok(Axis::Coronal),
        "sagittal" | "x" => Ok(Axis::Sagittal),
        other => Err(format!(
            "unknown axis {other:?}; use axial, coronal or sagittal"
        )),
    }
}

/// Options for [`render`].
#[derive(Debug, Clone, PartialEq)]
pub struct RenderOptions {
    pub axis: Axis,
    /// Slice index; `None` picks the middle slice.
    pub index: Option<usize>,
    /// Window width and centre over the normalised values, `0..=1`.
    pub window: f32,
    pub level: f32,
    /// Viewpoint for CAD models and point clouds. Volumes ignore it.
    pub view: ViewName,
    /// Image size for CAD models and point clouds, in pixels.
    pub width: u32,
    pub height: u32,
    /// For CAD models and point clouds: write this many frames around a full turn into the
    /// output folder, instead of one image. Volumes ignore it.
    pub turntable: Option<u32>,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            axis: Axis::Axial,
            index: None,
            window: 1.0,
            level: 0.5,
            view: ViewName::default(),
            width: 800,
            height: 600,
            turntable: None,
        }
    }
}

/// Writes an image of the file: a CAD model or point cloud from the chosen view, or one slice of
/// a volume. For volumes the values are normalised to `0..=1` first, so the window and level are
/// fractions of the volume's value range.
pub fn render(path: &Path, output: &Path, opts: &RenderOptions) -> CmdResult {
    let kind = file_kind(path)?;
    if let (Some(frames), FileKind::Cad | FileKind::PointCloud) = (opts.turntable, &kind) {
        let n = view::render_turntable(
            path,
            output,
            matches!(kind, FileKind::Cad),
            frames,
            opts.width,
            opts.height,
        )
        .map_err(fail)?;
        return Ok(format!("wrote {n} frames to {}", output.display()));
    }
    match kind {
        FileKind::Cad => {
            view::render_cad(path, output, opts.view, opts.width, opts.height).map_err(fail)?;
            return Ok(format!("wrote {}", output.display()));
        }
        FileKind::PointCloud => {
            view::render_points(path, output, opts.view, opts.width, opts.height).map_err(fail)?;
            return Ok(format!("wrote {}", output.display()));
        }
        FileKind::Volume | FileKind::DicomFolder => {}
    }
    let raw = read_volume(path)?;
    let (lo, hi) = raw.min_max();
    let span = if hi > lo { hi - lo } else { 1.0 };
    let normalised = Volume::new(
        raw.dims,
        raw.spacing,
        raw.data.iter().map(|&v| (v - lo) / span).collect(),
    )
    .map_err(fail)?;
    let fixed = match opts.axis {
        Axis::Axial => raw.dims[2],
        Axis::Coronal => raw.dims[1],
        Axis::Sagittal => raw.dims[0],
    };
    let index = opts.index.unwrap_or(fixed / 2).min(fixed.saturating_sub(1));
    let img = render_slice(&normalised, opts.axis, index, opts.window, opts.level);
    write_image(&img, output).map_err(fail)?;
    Ok(format!(
        "wrote {} ({} x {} slice {index})",
        output.display(),
        img.width,
        img.height
    ))
}

#[cfg(test)]
mod point_text_tests {
    use super::point_text;
    use tpt_nova_viz_core::DVec3;
    use tpt_nova_viz_pointcloud::Point;

    fn point(x: f64) -> Point {
        Point {
            intensity: 7,
            rgb: [1, 2, 3],
            ..Point::at(DVec3::new(x, 0.0, 0.0))
        }
    }

    #[test]
    fn pts_starts_with_count_and_xyz_does_not() {
        let points = [point(1.0), point(2.0)];
        let pts = point_text(points.iter(), "pts");
        assert_eq!(pts.lines().next(), Some("2"));
        assert_eq!(pts.lines().count(), 3);
        let xyz = point_text(points.iter(), "xyz");
        assert_eq!(xyz.lines().count(), 2);
        assert!(xyz.starts_with("1 0 0 7 1 2 3\n"));
    }
}
