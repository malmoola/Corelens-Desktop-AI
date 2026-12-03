#!/usr/bin/env bash
# The canvas speed gate. Builds two trees, a base and the change, as
# production builds with the store left reachable (VITE_BENCH=1, which the
# monitoring row needs), serves both, takes the machine for itself, and runs
# the gated bench rows (e2e/bench-canvas.mjs, ROW=G1 and ROW=G2) on them in
# turn: base, change, base, change… so that whatever else the machine does
# falls on both alike. Then e2e/bench-verdict.mjs prints both tables, the
# comparison and the budget lines.
#
#   scripts/bench-gate.sh [base-ref] [head-ref]
#
#   base-ref  default: where HEAD left origin/main (their merge-base)
#   head-ref  default: the working tree as it is, uncommitted changes included
#
# A build is kept per commit in $BENCH_CACHE/cv-dist-<sha> and used again;
# a working tree with changes is built under a name that hashes them.
#
# The machine is held by a lock, not by hoping it is idle. Every job that
# loads the CPU (cargo, vite build, vitest, tsc, the harnesses) is meant to
# run under `flock -s $BENCH_LOCK …`; the bench takes the same file with
# `flock -x`, so it starts only when none of them is running and none starts
# while it runs. Once it holds the lock, a compiler or test runner still
# running is something that did not take it, and the bench refuses to start.
#
# To hold the bench to two CPUs, as on the machine the budget was set on:
#   taskset -c 0,1 bash scripts/bench-gate.sh
#
# Environment:
#   RUNS (5)          runs of each row on each side
#   ROWS ("G1 G2")    the rows
#   OUT_DIR           run files, logs and verdict.txt (default /tmp/corelens-bench/<time>-<base>-<head>)
#   BENCH_CACHE       where builds are kept (default /tmp)
#   BENCH_LOCK        the shared lock file (default /tmp/corelens-cpu.lock)
#   BASE_PORT, HEAD_PORT  where the two builds are served (4174, 4175)
#   BUILD_ONLY=1      build or find both trees, and stop
#   BAND, BAND_FILE, CHECK  passed to the verdict (CHECK=1: over budget fails too)
#   STEPS, MONITOR_RATE, BROWSER …  passed to bench-canvas.mjs
#   BENCH_ANYWAY=1    run on a busy machine, to try the tooling; says so in the output
# The Playwright browser must start: where its system libraries are not
# installed, LD_LIBRARY_PATH has to point at them or Chromium exits 127.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$(pwd)

RUNS=${RUNS:-5}
ROWS=${ROWS:-G1 G2}
BENCH_CACHE=${BENCH_CACHE:-/tmp}
BENCH_LOCK=${BENCH_LOCK:-/tmp/corelens-cpu.lock}
BASE_PORT=${BASE_PORT:-4174}
HEAD_PORT=${HEAD_PORT:-4175}

if [ -n "${1:-}" ]; then
  base_ref=$1
else
  upstream=origin/main
  git rev-parse -q --verify "$upstream^{commit}" >/dev/null || upstream=main
  base_ref=$(git merge-base HEAD "$upstream")
fi
base_sha=$(git rev-parse --verify "$base_ref^{commit}")

# What the front-end build reads.
build_paths=(src public index.html vite.config.ts tsconfig.json package.json package-lock.json docs/USER_GUIDE.md)

if [ -n "${2:-}" ]; then
  head_sha=$(git rev-parse --verify "$2^{commit}")
  head_key=$head_sha
  head_src=$head_sha
else
  head_sha=$(git rev-parse --verify HEAD)
  changes=$( { git diff HEAD -- "${build_paths[@]}"; git ls-files --others --exclude-standard -z -- src public | xargs -0 -r sha1sum; } | sha1sum | cut -c1-12)
  if [ -z "$(git status --porcelain --untracked-files=all -- "${build_paths[@]}")" ]; then
    head_key=$head_sha
    head_src=$head_sha
  else
    head_key=$head_sha-wt-$changes
    head_src=worktree
  fi
fi

# Builds one tree, or finds it built: a commit through `git archive`, with
# this tree's node_modules when its package-lock.json is the same.
build() {
  local what=$1 out=$2 src
  if [ -f "$out/.bench-built" ]; then
    echo "  kept: $out"
    return
  fi
  rm -rf "$out"
  if [ "$what" = worktree ]; then
    src=$root
  else
    src=$(mktemp -d "$BENCH_CACHE/cv-src-XXXXXX")
    git archive "$what" | tar -x -C "$src"
    if git show "$what:package-lock.json" | cmp -s - package-lock.json; then
      ln -s "$root/node_modules" "$src/node_modules"
    else
      echo "  $what has other dependencies: npm ci"
      (cd "$src" && flock -s "$BENCH_LOCK" npm ci --no-audit --no-fund >/dev/null)
    fi
  fi
  echo "  building $what into $out"
  (cd "$src" && VITE_BENCH=1 flock -s "$BENCH_LOCK" npx vite build --outDir "$out" --emptyOutDir --logLevel warn)
  touch "$out/.bench-built"
  [ "$what" = worktree ] || rm -rf "$src"
}

base_out=$BENCH_CACHE/cv-dist-$base_sha
head_out=$BENCH_CACHE/cv-dist-$head_key
echo "base ${base_sha:0:8}, head ${head_key:0:20}"
build "$base_sha" "$base_out"
build "$head_src" "$head_out"
[ "${BUILD_ONLY:-}" = 1 ] && exit 0

OUT_DIR=${OUT_DIR:-/tmp/corelens-bench/$(date -u +%Y%m%dT%H%M%SZ)-${base_sha:0:8}-${head_key:0:8}}
mkdir -p "$OUT_DIR"
OUT_DIR=$(cd "$OUT_DIR" && pwd)

servers=()
cleanup() {
  for p in "${servers[@]}"; do kill "$p" 2>/dev/null || true; done
  for p in "${servers[@]}"; do wait "$p" 2>/dev/null || true; done
}
trap cleanup EXIT
serve() {
  local dir=$1 port=$2
  # vite itself rather than through npx, so the process killed at the end is
  # the server and not a wrapper that leaves it running.
  "$root/node_modules/.bin/vite" preview --outDir "$dir" --port "$port" --strictPort --host 127.0.0.1 > "$OUT_DIR/preview-$port.log" 2>&1 &
  servers+=($!)
  for _ in $(seq 1 60); do
    curl -sf "http://127.0.0.1:$port/" >/dev/null && return
    sleep 1
  done
  echo "the preview server on $port did not start:"; cat "$OUT_DIR/preview-$port.log"; exit 1
}
serve "$base_out" "$BASE_PORT"
serve "$head_out" "$HEAD_PORT"

exec 9>>"$BENCH_LOCK"
echo "waiting for the machine (exclusive lock on $BENCH_LOCK)…"
flock -x 9
# Compilers by process name (a path under ~/.cargo is not a compiler); the
# node tools by the command line of a node process (a shell that only
# mentions them is not one).
busy=$( { pgrep -a -x 'rustc|cargo|clippy-driver|rustdoc|cc1|cc1plus' || true; pgrep -a -x node | grep -E 'vite(\.js)? build|vitest|/tsc( |$)' || true; } )
if [ -n "$busy" ]; then
  echo "these are running without the lock, and would be measured too:"
  echo "$busy"
  if [ "${BENCH_ANYWAY:-}" != 1 ]; then
    echo "refused (BENCH_ANYWAY=1 runs it even so, for trying the tooling: its numbers then mean nothing)"
    exit 3
  fi
  echo "BENCH_ANYWAY=1: measuring a busy machine; these numbers mean nothing" | tee "$OUT_DIR/BUSY"
fi
echo "cpus: $(taskset -pc $$ 2>/dev/null | sed 's/.*: //' || nproc)"

{
  echo "base $base_sha ($base_ref) on $BASE_PORT"
  echo "head $head_key on $HEAD_PORT"
  echo "rows $ROWS, $RUNS runs each, interleaved base then head"
} | tee "$OUT_DIR/about.txt"
for i in $(seq 1 "$RUNS"); do
  for row in $ROWS; do
    for side in base head; do
      port=$BASE_PORT
      [ "$side" = head ] && port=$HEAD_PORT
      echo "[$(date +%H:%M:%S)] $row $side, run $i of $RUNS"
      if ! env -u CHECK CV_URL="http://127.0.0.1:$port/" ROW="$row" RUNS=1 OUT="$OUT_DIR/$row-$side-$i.json" \
        node e2e/bench-canvas.mjs > "$OUT_DIR/$row-$side-$i.log" 2>&1; then
        echo "  the bench failed; its log is $OUT_DIR/$row-$side-$i.log"
        tail -5 "$OUT_DIR/$row-$side-$i.log"
      fi
    done
  done
done
flock -u 9

set +e
node e2e/bench-verdict.mjs "$OUT_DIR" | tee "$OUT_DIR/verdict.txt"
rc=${PIPESTATUS[0]}
echo "run files and logs: $OUT_DIR"
exit "$rc"
