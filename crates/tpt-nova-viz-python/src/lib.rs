// SPDX-License-Identifier: MIT OR Apache-2.0
//! Python bindings. Most functions call the library crates directly. `run_job` uses the
//! command-line library, so a Python job runs exactly the steps the `run` command runs. Errors
//! become `ValueError`, or `RuntimeError` when a job step fails.
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyDict;
use std::path::Path;
use tpt_nova_viz_cad::{load_cad, CadModel, CadUnits};
use tpt_nova_viz_cli::{app, job};
use tpt_nova_viz_core::{Aabb, DVec3, RgbaImage};
use tpt_nova_viz_export::{write_gltf, write_image, write_obj, write_stl_binary};
use tpt_nova_viz_measure::{polygon_area, triangle_mesh_volume};
use tpt_nova_viz_pointcloud::load_file;
use tpt_nova_viz_volume::{
    load_dicom_dir, load_volume, render_slice, source_for_path, Axis, Volume,
};

fn value_err(e: impl std::fmt::Display) -> PyErr {
    PyValueError::new_err(e.to_string())
}

fn units(name: &str) -> PyResult<CadUnits> {
    CadUnits::parse(name)
        .ok_or_else(|| value_err(format!("unknown unit {name:?}; use mm, cm, m, in or ft")))
}

fn axis(name: &str) -> PyResult<Axis> {
    match name.to_ascii_lowercase().as_str() {
        "axial" | "z" => Ok(Axis::Axial),
        "coronal" | "y" => Ok(Axis::Coronal),
        "sagittal" | "x" => Ok(Axis::Sagittal),
        other => Err(value_err(format!(
            "unknown axis {other:?}; use axial, coronal or sagittal"
        ))),
    }
}

/// Triangles of a model in metres, with each mesh's placement applied.
fn triangles_m(model: &CadModel, scale: f64) -> Vec<[DVec3; 3]> {
    let mut out = Vec::with_capacity(model.triangle_count());
    for mesh in &model.meshes {
        let world = tpt_nova_viz_core::widen(mesh.transform);
        for t in mesh.indices.as_chunks::<3>().0 {
            let p = |i: u32| world.transform_point3(mesh.vertices[i as usize].as_dvec3()) * scale;
            out.push([p(t[0]), p(t[1]), p(t[2])]);
        }
    }
    out
}

/// Distance between two points, in the units the points are given in.
#[pyfunction]
fn measure_distance(a: (f64, f64, f64), b: (f64, f64, f64)) -> f64 {
    (DVec3::new(a.0, a.1, a.2) - DVec3::new(b.0, b.1, b.2)).length()
}

/// Enclosed volume of a closed CAD mesh, in cubic `unit` (`mm`, `cm`, `m`, `in` or `ft`).
#[pyfunction]
#[pyo3(signature = (path, unit = "mm"))]
fn measure_volume(path: &str, unit: &str) -> PyResult<f64> {
    let s = units(unit)?.meters_per_unit();
    let model = load_cad(Path::new(path)).map_err(value_err)?;
    Ok(triangle_mesh_volume(&triangles_m(&model, s)) / (s * s * s))
}

/// Total triangle area of a CAD mesh, in square `unit`.
#[pyfunction]
#[pyo3(signature = (path, unit = "mm"))]
fn measure_area(path: &str, unit: &str) -> PyResult<f64> {
    let s = units(unit)?.meters_per_unit();
    let model = load_cad(Path::new(path)).map_err(value_err)?;
    let area: f64 = triangles_m(&model, s)
        .iter()
        .map(|t| polygon_area(t).unwrap_or(0.0))
        .sum();
    Ok(area / (s * s))
}

/// Summary of a CAD file: counts, the materials and metadata units, and bounds in file units.
#[pyfunction]
fn load_cad_summary<'py>(py: Python<'py>, path: &str) -> PyResult<Bound<'py, PyDict>> {
    let model = load_cad(Path::new(path)).map_err(value_err)?;
    let d = PyDict::new(py);
    d.set_item("meshes", model.meshes.len())?;
    d.set_item("triangles", model.triangle_count())?;
    d.set_item("nodes", model.nodes.len())?;
    d.set_item("materials", model.materials.len())?;
    d.set_item("units", format!("{:?}", model.metadata.units))?;
    d.set_item("bounds_min", model.bounds.min.to_array())?;
    d.set_item("bounds_max", model.bounds.max.to_array())?;
    Ok(d)
}

/// Point count and bounds of a point cloud (LAS, PTS, XYZ or E57), in file coordinates.
#[pyfunction]
fn point_cloud_summary<'py>(py: Python<'py>, path: &str) -> PyResult<Bound<'py, PyDict>> {
    let points = load_file(Path::new(path)).map_err(value_err)?;
    let b = Aabb::from_points(points.iter().map(|p| p.position));
    let d = PyDict::new(py);
    d.set_item("points", points.len())?;
    if !points.is_empty() {
        d.set_item("bounds_min", b.min.to_array())?;
        d.set_item("bounds_max", b.max.to_array())?;
    }
    Ok(d)
}

/// Converts a CAD file to OBJ, binary STL, or glTF/GLB by the output extension.
#[pyfunction]
fn convert(input: &str, output: &str) -> PyResult<()> {
    let model = load_cad(Path::new(input)).map_err(value_err)?;
    let out = Path::new(output);
    let ext = out
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "obj" => std::fs::write(out, write_obj(&model)).map_err(value_err),
        "stl" => std::fs::write(out, write_stl_binary(&model)).map_err(value_err),
        "gltf" | "glb" => write_gltf(&model, out).map_err(value_err),
        other => Err(value_err(format!(
            "cannot write .{other}; use obj, stl, gltf or glb"
        ))),
    }
}

/// Reads a volume from an NRRD file or a DICOM folder.
fn read_volume(path: &Path) -> PyResult<Volume> {
    if path.is_dir() {
        return load_dicom_dir(path).map(|(v, _)| v).map_err(value_err);
    }
    let source = source_for_path(path)
        .ok_or_else(|| value_err(format!("{}: not a volume file", path.display())))?;
    load_volume(&source).map_err(value_err)
}

/// Renders one slice of a volume (NRRD or DICOM folder) to PNG or JPEG, by the output extension.
/// Runs a job file, as `tpt-nova-viz run` does, and returns one line per step. Relative paths
/// in the job are relative to the Python process's working directory. If a step fails, the
/// error message includes the lines from the steps that finished.
#[pyfunction]
fn run_job(path: &str) -> PyResult<Vec<String>> {
    let text =
        std::fs::read_to_string(path).map_err(|e| value_err(format!("cannot read {path}: {e}")))?;
    let steps = job::plan(&text).map_err(value_err)?;
    let mut lines: Vec<String> = Vec::new();
    if let Err(failure) = app::run_job(&steps, |line| lines.push(line)) {
        let done = lines.join("\n");
        let message = if done.is_empty() {
            failure.to_string()
        } else {
            format!("{done}\n{failure}")
        };
        return Err(PyRuntimeError::new_err(message));
    }
    Ok(lines)
}

/// Values are normalised to 0..1 over the volume's range, so window and level are fractions.
#[pyfunction]
#[pyo3(signature = (input, output, axis_name = "axial", index = None, window = 1.0, level = 0.5))]
fn render_slice_file(
    input: &str,
    output: &str,
    axis_name: &str,
    index: Option<usize>,
    window: f32,
    level: f32,
) -> PyResult<()> {
    let raw = read_volume(Path::new(input))?;
    let axis = axis(axis_name)?;
    let (lo, hi) = raw.min_max();
    let span = if hi > lo { hi - lo } else { 1.0 };
    let normalised = Volume::new(
        raw.dims,
        raw.spacing,
        raw.data.iter().map(|&v| (v - lo) / span).collect(),
    )
    .map_err(value_err)?;
    let fixed = match axis {
        Axis::Axial => raw.dims[2],
        Axis::Coronal => raw.dims[1],
        Axis::Sagittal => raw.dims[0],
    };
    let i = index.unwrap_or(fixed / 2).min(fixed.saturating_sub(1));
    let img: RgbaImage = render_slice(&normalised, axis, i, window, level);
    write_image(&img, Path::new(output)).map_err(value_err)
}

#[pymodule]
fn tpt_nova_viz_native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(measure_distance, m)?)?;
    m.add_function(wrap_pyfunction!(measure_volume, m)?)?;
    m.add_function(wrap_pyfunction!(measure_area, m)?)?;
    m.add_function(wrap_pyfunction!(load_cad_summary, m)?)?;
    m.add_function(wrap_pyfunction!(point_cloud_summary, m)?)?;
    m.add_function(wrap_pyfunction!(convert, m)?)?;
    m.add_function(wrap_pyfunction!(render_slice_file, m)?)?;
    m.add_function(wrap_pyfunction!(run_job, m)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_is_euclidean() {
        assert!((measure_distance((0.0, 0.0, 0.0), (3.0, 4.0, 0.0)) - 5.0).abs() < 1e-12);
    }

    #[test]
    fn unit_and_axis_names_are_checked() {
        assert!(units("mm").is_ok());
        assert!(units("parsec").is_err());
        assert!(axis("axial").is_ok());
        assert!(axis("diagonal").is_err());
    }
}
