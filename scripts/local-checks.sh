#!/usr/bin/env bash
# The checks that want a machine of one's own, run by hand on it. CI runs on
# GitHub's runners only and leaves these out: they are long, or they measure.
#
#   scripts/local-checks.sh harnesses        every browser harness in e2e/
#                                            (ONLY='^(ssh|dock)$' for some)
#   scripts/local-checks.sh bench [base]     the canvas speed gate: the working
#                                            tree against where it left main, or
#                                            against `base`, held to two CPUs
#   scripts/local-checks.sh sim              the long simulator tests, which are
#                                            marked #[ignore]
#   scripts/local-checks.sh all              the three, one after another
#
# It needs Node 22 and, for `sim`, Rust and Tauri's system libraries. It sends
# nothing anywhere: the harnesses and the bench use a server on this machine,
# the simulator tests use simulated devices.
set -euo pipefail
cd "$(dirname "$0")/.."

packages() {
  [ -d node_modules ] || npm ci
}

harnesses() {
  packages
  npx playwright install chromium
  bash scripts/run-harnesses.sh
}

bench() {
  packages
  npx playwright install chromium
  local base=${1:-}
  if [ -z "$base" ]; then base=$(git merge-base HEAD origin/main); fi
  if command -v taskset >/dev/null && [ "$(nproc)" -ge 2 ]; then
    taskset -c 0,1 bash scripts/bench-gate.sh "$base"
  else
    echo "taskset or a second CPU is missing: the bench runs on whatever there is, and its budget was set on two CPUs" >&2
    bash scripts/bench-gate.sh "$base"
  fi
}

sim() {
  # The application's build expands the page's folder, so one has to be there.
  mkdir -p dist
  [ -f dist/index.html ] || echo '<!doctype html><title>placeholder</title>' > dist/index.html
  cargo test -p corelens-desktop-ai -- --ignored sim_tests
}

case "${1:-}" in
  harnesses) harnesses ;;
  bench) bench "${2:-}" ;;
  sim) sim ;;
  all) harnesses; sim; bench "${2:-}" ;;
  *) sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
