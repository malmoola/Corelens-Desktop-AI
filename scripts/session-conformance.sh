#!/usr/bin/env bash
# The session conformance suite: every fixture a session engine can be run
# against, through the Python sidecar and through the Rust session engine,
# compared exactly (crates/corelens-sim/tests/session_conformance.rs); and
# every simulated network collected by one engine and shadowed by the other,
# with zero mismatches (crates/corelens-sim/tests/session_shadow.rs).
#
#   scripts/session-conformance.sh [cargo test args after --]
#
# Needs the development sidecar: sidecar/.venv (sidecar/README.md), or
# CORELENS_SIDECAR_PYTHON naming a Python with the sidecar's requirements.
# Without one it stops here: a comparison with one engine is no comparison.
# Run by the nightly job; a few minutes on a laptop.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
if [ -z "${CORELENS_SIDECAR_PYTHON:-}" ] && [ ! -x sidecar/.venv/bin/python ]; then
  echo "session conformance needs the development sidecar: create sidecar/.venv (sidecar/README.md) or set CORELENS_SIDECAR_PYTHON" >&2
  exit 2
fi
exec cargo test -p corelens-sim --test session_conformance --test session_shadow -- --include-ignored --test-threads=1 "$@"
