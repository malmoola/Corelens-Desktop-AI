#!/usr/bin/env bash
# Reads changed paths, one per line, on stdin. Prints the first one that
# Diagnose reads (.github/diagnose-score-paths) and exits 0; exits 1 when
# none of them is.
set -euo pipefail
list="$(cd "$(dirname "$0")/.." && pwd)/.github/diagnose-score-paths"
mapfile -t prefixes < <(grep -vE '^[[:space:]]*(#|$)' "$list")
while IFS= read -r changed || [ -n "$changed" ]; do
  [ -n "$changed" ] || continue
  for prefix in "${prefixes[@]}"; do
    if [[ "$changed" == "$prefix"* ]]; then
      echo "$changed"
      exit 0
    fi
  done
done
exit 1
