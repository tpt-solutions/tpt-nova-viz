# Ideas, evaluated

Seven ideas were proposed in the 2026-12-12 platform review. Each one is assessed against what
the repository already has. A verdict is one of:

- **Do next**: builds on pieces that exist, and each step can be tested here.
- **Later**: sound, but needs a prerequisite or a decision first.
- **Drop**: does not fit the project's goals as they stand.

| # | Idea | Verdict | Why |
| --- | --- | --- | --- |
| 1 | An MCP agent drives a live viewer session and saves the result | Later | The output half exists. The control half needs a channel into the viewer process. |
| 2 | A review workflow that combines CAD `diff` with annotations | Do next | `diff` and the notes sidecar both exist. The new part is one report that joins them. |
| 3 | A reproducible report generator, from dataset and template to PDF | Later | The job file gives reproducibility. The PDF layout is the expensive part, and the viewer's report is only a slice image plus text. |
| 4 | Unit auto-detection from bounds and file headers, with mismatch warnings | Do next, as warnings only | `info` already shows unit metadata. Size heuristics can warn, but must never change a value. |
| 5 | A driver panel for live algorithm hot-swap and comparison | Later | The drivers swap in the ECS layer, not in the viewer. A panel needs a second real use case to justify it. |
| 6 | Out-of-core point clouds in the viewer, with a LOD HUD | Later | The partition and streamed octree exist, and the viewer's status line already shows LOD counts. Switching the viewer to them needs a 50 M-point test file first. |
| 7 | A `thumbnail` command and a golden-image kit on the CPU renderer | Do next | The CPU renderer is deterministic. A thumbnail is a small `render`. Golden images need a tolerance for float differences across platforms. |

## 1. Agent-driven viewer session

**What exists:** the session file format (`*.nviz.json`), written by `Ctrl+S` in the viewer and
read by opening it. The MCP server, with `render`, `screenshot` and `annotate`.

**What is missing:** the viewer is a separate process that owns its window. An MCP tool cannot
set its mode, orbit or source today. That needs a channel: a local socket, or a watched control
file that the viewer's frame loop reads.

**Cheaper first step:** let `screenshot` take a session file. The CPU renderer can draw the saved
view headlessly, so an agent gets the picture the session describes without a window. This uses
the format that already exists.

**Verdict: Later.** The screenshot step is small, and it is the right first move.

## 2. Review workflow: diff plus annotations

**What exists:** `diff` matches parts by assembly path and reports added, removed, changed and
unchanged parts. Notes live in a sidecar file, each with a position in model units.

**What it needs:** a `review` command that takes two revisions and a sidecar. It would list the
changed parts, and for each note, say whether it lies inside the bounds of a changed part. Output
is markdown, so it can go into a pull request.

**Risk:** part names must match across revisions. Notes are positions, so a note moves away from
its feature if the model's origin changes. The report should say which notes are near changes,
not claim they are about them.

**Verdict: Do next.**

## 3. Reproducible report generator

**What exists:** `tpt-nova-viz run` gives a file that names every step, so the same inputs make
the same outputs. The viewer's report writes a slice image and text.

**What it needs:** a page layout (the expensive part), and a decision on the format. A PDF needs a
layout engine or a hand-written writer. Markdown plus images covers most review needs and needs
no new dependency.

**Verdict: Later.** Decide the format first. Markdown output would be a good first version.

## 4. Unit auto-detection and mismatch warnings

**What exists:** `info` reports the unit metadata from OBJ, glTF and STEP headers, and
`--units` takes the unit the numbers are in.

**What it needs:** a check that compares the bounds with the stated unit. For example, a part
100 units across measured in metres is probably millimetres. The check should only warn. It must
not change a value, because a file carries no unit and only the person knows it.

**Risk:** size heuristics are wrong for some parts, such as a 1 m object in a file of metres that is
also 1 m across. The warning should say how far off the bounds are, not declare the unit wrong.

**Verdict: Do next, as warnings only.**

## 5. Driver panel with hot-swap

**What exists:** the drivers in `tpt-nova-drivers`, and the point cloud loader driver that switches
between a bulk and a streaming version by file size. Clouds already loaded are not changed.

**What it needs:** a viewer panel that lists versions and switches them, and a way to show two
results side by side for comparison. Today a driver is chosen at load time, so a panel would have
to reload the cloud.

**Verdict: Later.** Build it once a second driver exists that is worth comparing. Right now the
panel would have one choice to show.

## 6. Out-of-core point clouds with a LOD HUD

**What exists:** `partition_file` splits a file into bucket files on disk. `build_octree_from_file`
and the chunk store build and stream octrees. The viewer builds an in-memory octree for a cloud it
loads, and its status line shows drawn points and LOD node counts.

**What it needs:** the viewer should use the streamed path above a size threshold, and read chunks
as the camera needs them. That needs a test file of tens of millions of points, and a machine
with enough disk to hold the buckets. The benchmark machine in `docs/benchmarks.md` has the RAM;
the file does not exist in the repository.

**Verdict: Later.** Run the partition example (`crates/tpt-nova-viz-pointcloud/examples/`) on a
large file first, and measure the time and disk use. Those numbers decide whether the viewer work is
worth it.

## 7. Thumbnail command and golden-image kit

**What exists:** `render` for CAD, point clouds and volume slices, with `--size`. The CPU renderer
is deterministic in the repository's tests.

**What it needs:** a `thumbnail` command that is `render` with a small default size and a fixed
view. A golden-image kit is a set of reference images and a comparison that allows a small
per-pixel difference, since floating point differs across platforms.

**Verdict: Do next.** The thumbnail is a small change. The golden tests would catch rendering
regressions that unit tests miss.
