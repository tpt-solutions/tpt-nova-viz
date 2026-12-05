# Benchmark results

Timings from the `harness = false` bench targets, built with `cargo bench` (release profile).
They are a snapshot, not a regression gate.

Machine: Intel Core i5-13500, 16 GB RAM, Windows 11. Discrete GPU: NVIDIA GeForce RTX 3050 (driver 32.0.16.1088).

| Benchmark | Command | Result |
| --- | --- | --- |
| Octree build, 1M points, 4096 points per leaf | `cargo bench -p tpt-nova-viz-pointcloud --bench throughput` | 52.5 ms, 19.1 M points/s |
| k-d tree build, same input | same | 55.0 ms, 18.2 M points/s |
| Octree LOD selection | same | 0.012 ms |
| k-d tree LOD selection | same | 0.009 ms |
| Isosurface, 256³ sphere field (marching tetrahedra) | `cargo bench -p tpt-nova-viz-volume --bench isosurface` | 620 ms, 27.1 M voxels/s, 905,232 triangles |

Not yet measured: GPU frame time in `tpt-nova-viz-render`, and LAZ and E57 decode throughput.

Measurement accuracy is checked by tests, not benchmarks: `crates/tpt-nova-viz-measure/tests/accuracy.rs` compares angles, areas, radii and mesh volumes with analytic values, both near the origin and 1,000 km away.
