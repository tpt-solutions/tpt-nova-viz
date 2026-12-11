# Python

A script that measures and converts a CAD model with the `tpt_nova_viz` package. It is a starting
point for a notebook or a pipeline step.

```sh
pip install maturin
maturin develop -m crates/tpt-nova-viz-python/Cargo.toml   # from a checkout of the repository
python example.py models/part.obj
```

`run_job` runs a job file, the same as `tpt-nova-viz run`, and returns one line per step. See
`headless-batch/` for a job file to start from.

Lengths are in the units you name. The package never changes a value to match a unit, because a
file does not say what unit it is in.
