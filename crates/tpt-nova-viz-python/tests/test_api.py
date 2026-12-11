"""Tests for the tpt_nova_viz Python API.

Build and install the package first (`maturin develop` in crates/tpt-nova-viz-python), then run
`pytest crates/tpt-nova-viz-python/tests` from the repository root.
"""

from pathlib import Path

import pytest

import tpt_nova_viz as viz

SAMPLES = Path(__file__).resolve().parents[3] / "samples"
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"


def test_distance_is_euclidean():
    assert viz.measure_distance((0.0, 0.0, 0.0), (3.0, 4.0, 0.0)) == pytest.approx(5.0)


def test_cad_summary_describes_the_sample_bracket():
    summary = viz.load_cad_summary(str(SAMPLES / "bracket.obj"))
    assert summary["meshes"] >= 1
    assert summary["triangles"] > 0
    assert len(summary["bounds_min"]) == 3
    assert len(summary["bounds_max"]) == 3


def test_area_is_positive_for_the_sample_bracket():
    assert viz.measure_area(str(SAMPLES / "bracket.obj"), "mm") > 0.0


def test_unknown_unit_raises_value_error():
    with pytest.raises(ValueError):
        viz.measure_volume(str(SAMPLES / "bracket.obj"), "parsec")


def test_point_cloud_summary_counts_points():
    summary = viz.point_cloud_summary(str(SAMPLES / "scan.pts"))
    assert summary["points"] > 0
    assert len(summary["bounds_min"]) == 3


def test_convert_writes_a_binary_stl(tmp_path):
    out = tmp_path / "bracket.stl"
    assert viz.convert(str(SAMPLES / "bracket.obj"), str(out)) is None
    assert out.stat().st_size > 84


def test_convert_rejects_an_unknown_output_extension(tmp_path):
    with pytest.raises(ValueError):
        viz.convert(str(SAMPLES / "bracket.obj"), str(tmp_path / "out.dwg"))


def test_render_slice_writes_a_png(tmp_path):
    out = tmp_path / "slice.png"
    viz.render_slice_file(str(SAMPLES / "ball.nrrd"), str(out), axis_name="axial")
    assert out.read_bytes()[:8] == PNG_SIGNATURE


def test_render_slice_reads_a_dicom_folder(tmp_path):
    out = tmp_path / "dicom.png"
    viz.render_slice_file(str(SAMPLES / "dicom"), str(out), axis_name="coronal", index=0)
    assert out.read_bytes()[:8] == PNG_SIGNATURE


def test_render_slice_rejects_an_unknown_axis(tmp_path):
    with pytest.raises(ValueError):
        viz.render_slice_file(str(SAMPLES / "ball.nrrd"), str(tmp_path / "x.png"), axis_name="diagonal")


def test_run_job_runs_each_step_and_reports_it(tmp_path):
    bracket = SAMPLES / "bracket.obj"
    out = tmp_path / "bracket.stl"
    job = tmp_path / "job.toml"
    # Literal TOML strings, so Windows paths need no escaping.
    job.write_text(
        f"[[step]]\ncommand = 'info'\ninput = '{bracket}'\n\n"
        f"[[step]]\ncommand = 'convert'\ninput = '{bracket}'\noutput = '{out}'\n",
        encoding="utf-8",
    )
    lines = viz.run_job(str(job))
    assert len(lines) == 2
    assert lines[0].startswith("step 1: CAD model")
    assert out.exists()


def test_run_job_failure_keeps_the_earlier_output(tmp_path):
    bracket = SAMPLES / "bracket.obj"
    job = tmp_path / "job.toml"
    job.write_text(
        f"[[step]]\ncommand = 'info'\ninput = '{bracket}'\n\n"
        f"[[step]]\ncommand = 'info'\ninput = '{tmp_path / 'missing.obj'}'\n",
        encoding="utf-8",
    )
    with pytest.raises(RuntimeError) as err:
        viz.run_job(str(job))
    assert "step 1: CAD model" in str(err.value)
    assert "step 2 failed" in str(err.value)


def test_run_job_rejects_a_bad_job_before_running_anything(tmp_path):
    out = tmp_path / "never.stl"
    job = tmp_path / "job.toml"
    job.write_text(
        f"[[step]]\ncommand = 'convert'\ninput = '{SAMPLES / 'bracket.obj'}'\n"
        f"output = '{out}'\nwindw = 1\n",
        encoding="utf-8",
    )
    with pytest.raises(ValueError, match="windw"):
        viz.run_job(str(job))
    assert not out.exists()
