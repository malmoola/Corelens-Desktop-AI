#!/usr/bin/env bash
# Splits a Linux release executable into the file that ships and the symbol
# file that stays on the build machine.
#
#   CARGO_PROFILE_RELEASE_STRIP=none CARGO_PROFILE_RELEASE_SPLIT_DEBUGINFO=off \
#     RUSTFLAGS="<the remap flags>" cargo build --release -p corelens-desktop-ai
#   scripts/linux-symbols.sh target/release/corelens-desktop-ai <symbols folder>
#
# The result: <symbols folder>/corelens-desktop-ai.debug (line tables, for
# scripts/symbolise.sh) and the executable itself stripped in place. A
# packed .dwp beside an already stripped executable cannot be resolved, because
# the stripping removes the pieces that point to it; hence this split.
set -euo pipefail
[ $# -eq 2 ] || { sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
bin=$1; out=$2
[ -f "$bin" ] || { echo "no such file: $bin" >&2; exit 1; }
mkdir -p "$out"
name=$(basename "$bin")
objcopy --only-keep-debug "$bin" "$out/$name.debug"
strip --strip-all "$bin"
echo "symbols: $out/$name.debug (keep on the build machine, never ship)"
