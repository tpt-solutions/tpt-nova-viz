"""Type stubs for the compiled module `tpt_nova_viz.tpt_nova_viz_native`.

Lengths are in the units you name. Files carry no unit field, so the caller decides what the
numbers mean. Failures raise `ValueError`.
"""

from typing import Optional, Tuple, TypedDict

Vec3 = Tuple[float, float, float]

class CadSummary(TypedDict):
    meshes: int
    triangles: int
    nodes: int
    materials: int
    units: str
    bounds_min: Vec3
    bounds_max: Vec3

class PointCloudSummary(TypedDict, total=False):
    points: int
    bounds_min: Vec3
    bounds_max: Vec3

def measure_distance(a: Vec3, b: Vec3) -> float: ...
def measure_volume(path: str, unit: str = "mm") -> float: ...
def measure_area(path: str, unit: str = "mm") -> float: ...
def load_cad_summary(path: str) -> CadSummary: ...
def point_cloud_summary(path: str) -> PointCloudSummary: ...
def convert(input: str, output: str) -> None: ...
def run_job(path: str) -> list[str]:
    """Run a job file (the same TOML as `tpt-nova-viz run`) and return one line per step.

    Raises RuntimeError if a step fails; the message includes the lines of the steps that
    finished before it.
    """
    ...

def render_slice_file(
    input: str,
    output: str,
    axis_name: str = "axial",
    index: Optional[int] = None,
    window: float = 1.0,
    level: float = 0.5,
) -> None: ...
