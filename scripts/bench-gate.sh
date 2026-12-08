#!/usr/bin/env bash
# Relative benchmark gate. Times the isosurface benchmark on a base commit and on the working
# tree, interleaved on the same machine, and fails when the head is slower than the base by more
# than THRESHOLD percent. Comparing two runs on one runner avoids the noise of absolute limits.
#
# Usage: scripts/bench-gate.sh <base-ref> [head-dir]
# Environment: THRESHOLD (percent, default 15), RUNS (default 3).
set -euo pipefail

BASE_REF=${1:?usage: bench-gate.sh <base-ref> [head-dir]}
HEAD_DIR=${2:-.}
THRESHOLD=${THRESHOLD:-15}
RUNS=${RUNS:-3}
BENCH=(-p tpt-nova-viz-volume --bench isosurface)

repo_root=$(cd "$HEAD_DIR" && git rev-parse --show-toplevel)
base_dir=$(mktemp -d)/base
git -C "$repo_root" worktree add --detach "$base_dir" "$BASE_REF" >/dev/null
cleanup() { git -C "$repo_root" worktree remove --force "$base_dir" >/dev/null 2>&1 || true; }
trap cleanup EXIT

# Prints the isosurface time per iteration in milliseconds for one checkout.
time_once() {
  (cd "$1" && cargo bench -q "${BENCH[@]}" 2>/dev/null) \
    | sed -n 's/^isosurface 256^3: \([0-9.]*\) ms\/iter.*/\1/p' | head -1
}

# Builds both checkouts first, so compile time is not measured.
(cd "$base_dir" && cargo bench -q "${BENCH[@]}" --no-run >/dev/null 2>&1)
(cd "$HEAD_DIR" && cargo bench -q "${BENCH[@]}" --no-run >/dev/null 2>&1)

base_times=()
head_times=()
for _ in $(seq "$RUNS"); do
  base_times+=("$(time_once "$base_dir")")
  head_times+=("$(time_once "$HEAD_DIR")")
done

min() { printf '%s\n' "$@" | sort -n | head -1; }
base_min=$(min "${base_times[@]}")
head_min=$(min "${head_times[@]}")
if [ -z "$base_min" ] || [ -z "$head_min" ]; then
  echo "bench-gate: could not read a timing from the benchmark output"
  exit 1
fi

echo "isosurface 256^3 (min of $RUNS): base $base_min ms/iter, head $head_min ms/iter, threshold ${THRESHOLD}%"
awk -v b="$base_min" -v h="$head_min" -v t="$THRESHOLD" 'BEGIN {
  change = (h - b) / b * 100
  printf "change: %+.1f%%\n", change
  exit (change > t) ? 1 : 0
}' || { echo "bench-gate: head is slower than the allowed threshold"; exit 1; }
echo "bench-gate: ok"
