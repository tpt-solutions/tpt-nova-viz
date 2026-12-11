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
| Volume DVR, 512³ blob with shell, 1024 × 1024, step 1 voxel, half-volume clip, CPU (`tpt-nova-viz-soft`) | `cargo bench -p tpt-nova-viz-volume --bench raycast` | 2.4–2.8 s median over 3 runs (0.4 M pixels/s) |
| Same, GPU (`render_dvr_uploaded`, upload once, readback included) | same | 5.6–5.9 ms median (about 180 M pixels/s). CPU is about 400–500× the GPU time |

Not yet measured: E57 decode throughput. LAZ is not decoded (TODO M6).

### Scale run (`tpt-nova-viz-pointcloud`, bench `scale`)

`cargo bench -p tpt-nova-viz-pointcloud --features render --bench scale`, release build, on the same machine. The input is a generated 10 km terrain written as `x y z` text, not a real LiDAR scan. The run partitions the file out of core into 64 buckets, streams it through the ECS systems and times 1280x720 frames along a camera orbit (first 5 frames dropped). Frame time includes the readback. The cache budget was 1 GiB.

| Points | Partition | Build | Mode | Median frame | FPS | GPU + readback | Drawn points | Peak resident |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 10 M | 3.1 s (3.2 M pts/s) | 23 s | immediate, 4 M cap | 299 ms | 3.3 | 218 ms | 2.5 M | 10 M |
| 10 M | | | cached chunks | 109 ms | 9.2 | 72 ms | 2.5 M | 10 M |
| 50 M | 16.5 s (3.0 M pts/s) | 90 s | immediate, 4 M cap | 267 ms | 3.7 | 205 ms | 2.1 M | 50 M |
| 50 M | | | cached chunks | 150 ms | 6.7 | 110 ms | 2.1 M | 50 M |
| 50 M | 15.9 s (3.1 M pts/s) | 102 s | immediate, 8 M budget | 380 ms | 2.6 | 242 ms | 2.6 M | 8.0 M |
| 50 M | | | cached chunks, 8 M budget | 156 ms | 6.4 | 91 ms | 2.6 M | 8.0 M |

### CPU scale run (`tpt-nova-viz-soft`, per-frame budget)

Same terrain and orbit as above, now on the CPU path that the viewer uses. `pointcloud_render_system` caps each frame at `FRAME_POINT_BUDGET` (4 M) points. There is no point cache (TODO M2), so there is no cache row. 1280x720, 115 frames measured after 5 warm-up frames.

| Points | Partition | Build | Median frame | FPS | p95 | Per frame: LOD / stream / scene / render | Drawn points median | Peak resident |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 10 M | 3.0 s (3.3 M pts/s) | 5.1 s | 290 ms | 3.4 | 320 ms | 0.4 / 4.0 / 63 / 221 ms | 2.54 M | 8.0 M (budget) |

The render stage dominates. It is the CPU rasteriser drawing 2.5 M discs, so the budget is the knob that trades detail for frame time. The 50 M row was measured on the reference machine with `TPT_SCALE_POINTS=50000000 cargo bench -p tpt-nova-viz-pointcloud --features render --bench scale`, one run, 115 frames at 1280x720:

| Stage | Result |
|---|---|
| Generate / partition / build octrees | 18.1 s / 22.6 s (2.2 M points/s) / 45.1 s |
| Frame median (p95) | 298 ms (321 ms), 3.4 FPS |
| Per frame: LOD / stream / scene / render | 0.8 / 8.1 / 58.8 / 230.6 ms |
| Drawn points (median) / peak resident | 2.65 M / 8.0 M (budget 8.0 M) |

The CPU path is about 3.4 FPS at 50 M points, against the 30 FPS success criterion. The render stage is 77% of the frame.

Changes that the run exposed and that are in this snapshot: vertex uploads over the device's 256 MiB buffer limit used to panic, and are now split. Sprites are instanced, which cut the immediate GPU time from about 1.5 s to 0.2 s at 10 M points. Points are written in position-hash order at build time, so loads do not sort, and each node draws a screen-sized share of its points, so 10 M points drew 2.5 M instead of 10 M.

The two `8 M budget` rows are the current code. The LOD now refines a node only when the points the selection needs stay within the budget, so peak residency holds at the budget (8.0 M at 50 M points). The rows above them are from before that change, when residency reached the full 50 M. Frame rate paid for it: immediate fell from 3.7 to 2.6 FPS, and cached from 6.7 to 6.4 FPS. The stream stage took 93 ms per immediate frame, and the earlier run did not report that stage. The 10 M row was not re-run after the change. A refinement needs all visible children to fit, and each child can cost up to the 4096-point cap, so with a budget below about 33 000 points the root itself cannot be refined. Smaller nodes can still be refined under smaller budgets. The timings are for one synthetic terrain and one orbit, not a dataset.

Repeat runs of the 50 M, 8 M budget case on the current code (1,024 MiB cache, 120 frames, same terrain and orbit) show one slow run and two close ones:

| Run | Build | Immediate stream | Immediate median | Cached stream | Cached median |
|---|---|---|---|---|---|
| 1 | 173 s | 110 ms | 352 ms | 27 ms | 128 ms |
| 2 | 62 s | 34 ms | 328 ms | 14 ms | 120 ms |
| 3 | 45 s | 32 ms | 334 ms | 18 ms | 136 ms |

Run 1 was slow across the whole pipeline (build and partition as well as stream), so the stream-stage spread is most likely machine load during that run, not the stream code. Earlier single runs at 162 ms and 266 ms, and one run at 93 ms, fall in the same range. That is a guess from the timings, not a traced cause. Runs 2 and 3 give the steady figure of about 33 ms for the immediate stream and 14 to 18 ms for the cached stream. Peak residency held at the budget in every run, and the drawn count matched (2.6 M).

Measurement accuracy is checked by tests, not benchmarks: `crates/tpt-nova-viz-measure/tests/accuracy.rs` compares angles, areas, radii and mesh volumes with analytic values, both near the origin and 1,000 km away.
