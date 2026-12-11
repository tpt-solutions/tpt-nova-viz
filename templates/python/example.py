"""{{project-name}}: a small pipeline with tpt_nova_viz.

Install the package first (from a checkout of the repository):

    pip install maturin
    maturin develop -m crates/tpt-nova-viz-python/Cargo.toml

Then run this file with the model, for example:

    python example.py models/part.obj
"""

import sys

import tpt_nova_viz as viz


def main(path: str) -> None:
    # Lengths are in the units you name. Files carry no unit, so say what the numbers mean.
    summary = viz.load_cad_summary(path)
    print(f"{path}: {summary}")

    area = viz.measure_area(path, unit="mm")
    print(f"surface area: {area:.1f} mm^2")

    volume = viz.measure_volume(path, unit="mm")
    print(f"enclosed volume: {volume:.1f} mm^3 (meaningful for a closed mesh only)")

    # Convert to another format, chosen by the output extension.
    viz.convert(path, path.rsplit(".", 1)[0] + ".stl")

    # Render a slice of a volume (an NRRD file) to a PNG. Uncomment to try it on the sample.
    # viz.render_slice_file("ball.nrrd", "ball-slice.png", axis_name="axial", index=20)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: python example.py <model>")
    main(sys.argv[1])
