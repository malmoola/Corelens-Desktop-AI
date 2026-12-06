#!/usr/bin/env bash
# Runs a crate's Rust tests as Windows programs under Wine, from Linux.
#
#   scripts/wine-test.sh <package> [filter] [-- <test binary args>...]
#
#   scripts/wine-test.sh corelens-probe ports::
#   CARGO_TEST_ARGS="--bin corelens-desktop-ai" scripts/wine-test.sh corelens-desktop-ai device_ledger::
#   CARGO_TEST_ARGS="--lib" scripts/wine-test.sh corelens-mcp refusals -- --test-threads=4
#
# The tests are cross-compiled for x86_64-pc-windows-gnu with MinGW-w64
# (`cargo test --no-run`), then every test binary of the package is run under
# wine64 with the filter, from the package's directory as `cargo test` would.
# This catches the Windows-only behaviour of sockets, paths, files and
# processes (cfg(windows) code and platform-neutral code that behaves
# differently there) without a Windows machine. It is not a replacement for
# the Windows CI leg: Wine is not Windows, and the MSVC toolchain the
# installer is built with is not the one used here.
#
# Needs: the Rust target (`rustup target add x86_64-pc-windows-gnu`), MinGW-w64
# (`x86_64-w64-mingw32-gcc`, Debian/Ubuntu package gcc-mingw-w64-x86-64) and
# Wine 64-bit (package wine64; the first run creates the Wine prefix).
#
# What Wine (9.0) cannot stand in for, so these fail under it and say nothing
# about Windows:
#   - reading the system's trusted certificates (CertOpenStore on the ROOT
#     store answers "Invalid parameter"), so every TLS test that loads them
#     fails before it dials: mcp::forward's TLS tests among them;
#   - ICMP: Wine's ping.exe takes none of the switches the probe passes, and
#     its ICMP API needs raw sockets, so ping, sweep and the live probe tests
#     see no answer;
#   - a UDP send to a closed port is not turned into a refusal (Windows
#     reports WSAECONNRESET), so a refused UDP probe reads as no answer.
#
# Environment:
#   CARGO            how to run cargo (default "cargo"); split on spaces, so a
#                    wrapper with its own arguments may be given
#   CARGO_TEST_ARGS  extra `cargo test` arguments, e.g. "--lib" or "--test name"
#   WINE             the Wine loader (default: wine64 on PATH, then
#                    /usr/lib/wine/wine64, then wine)
#   WINEPREFIX       the Wine prefix (default ~/.wine)
#   WINEDEBUG        Wine's debug channels (default -all: quiet)
set -euo pipefail

usage() { sed -n '2,6p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
[ $# -ge 1 ] || usage
pkg=$1; shift
filter=""
if [ $# -gt 0 ] && [ "$1" != "--" ]; then filter=$1; shift; fi
if [ $# -gt 0 ] && [ "$1" = "--" ]; then shift; fi

TARGET=x86_64-pc-windows-gnu
LINKER=${CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER:-x86_64-w64-mingw32-gcc}
command -v "$LINKER" >/dev/null || { echo "wine-test: $LINKER not found (install MinGW-w64)" >&2; exit 2; }
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=$LINKER
# C code some crates build (cc-rs) goes through the same MinGW toolchain.
export CC_x86_64_pc_windows_gnu=${CC_x86_64_pc_windows_gnu:-x86_64-w64-mingw32-gcc}
export AR_x86_64_pc_windows_gnu=${AR_x86_64_pc_windows_gnu:-x86_64-w64-mingw32-ar}

if [ -z "${WINE:-}" ]; then
  if command -v wine64 >/dev/null; then WINE=wine64
  elif [ -x /usr/lib/wine/wine64 ]; then WINE=/usr/lib/wine/wine64
  elif command -v wine >/dev/null; then WINE=wine
  else echo "wine-test: no wine64 found (install Wine)" >&2; exit 2
  fi
fi
export WINEPREFIX=${WINEPREFIX:-$HOME/.wine}
export WINEDEBUG=${WINEDEBUG:--all}
# No Mono or Gecko install prompt on a fresh prefix: no test needs them.
export WINEDLLOVERRIDES=${WINEDLLOVERRIDES:-mscoree,mshtml=}

here=$(cd "$(dirname "$0")/.." && pwd)
read -r -a cargo <<<"${CARGO:-cargo}"
read -r -a extra <<<"${CARGO_TEST_ARGS:-}"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

echo "wine-test: building $pkg tests for $TARGET" >&2
(cd "$here" && "${cargo[@]}" test -p "$pkg" --target "$TARGET" --no-run --message-format=json-render-diagnostics "${extra[@]}") >"$work/build.json"

# One line per test binary: "<executable>\t<package directory>".
python3 -I - "$work/build.json" >"$work/bins.tsv" <<'PY'
import json, os, sys
path = sys.argv[1]
seen = set()
with open(path, encoding="utf-8") as f:
    for line in f:
        line = line.strip()
        if not line.startswith("{"):
            continue
        m = json.loads(line)
        if m.get("reason") != "compiler-artifact" or not m.get("executable"):
            continue
        # Only the package's own test builds: with -p, dependencies are
        # never built in test mode.
        if not (m.get("profile") or {}).get("test"):
            continue
        exe = m["executable"]
        if exe in seen:
            continue
        seen.add(exe)
        print(f"{exe}\t{os.path.dirname(m['manifest_path'])}")
PY

[ -s "$work/bins.tsv" ] || { echo "wine-test: no test binaries were built for $pkg" >&2; exit 1; }

status=0
while IFS=$'\t' read -r exe dir; do
  echo "wine-test: $(basename "$exe")${filter:+ (filter: $filter)}" >&2
  args=()
  [ -n "$filter" ] && args+=("$filter")
  # DLLs build scripts place beside the program (WebView2Loader.dll, for one)
  # sit in the target's profile directory, which Windows would search as the
  # program's own; under Wine that directory is named on WINEPATH.
  dlls="$(dirname "$exe")"
  case "$exe" in
    */"$TARGET"/*)
      rest=${exe#*/"$TARGET"/}
      dlls="${exe%%/"$TARGET"/*}/$TARGET/${rest%%/*}"
      ;;
  esac
  bindir=$(dirname "$exe")
  winepath="Z:${dlls//\//\\};Z:${bindir//\//\\}${WINEPATH:+;$WINEPATH}"
  # Run from the package directory, as cargo test does; Wine maps / to Z:,
  # so absolute Linux paths compiled into the tests still resolve.
  if ! (cd "$dir" && CARGO_MANIFEST_DIR="$dir" WINEPATH="$winepath" "$WINE" "$exe" ${args[@]+"${args[@]}"} "$@" </dev/null); then
    echo "wine-test: FAILED $(basename "$exe")" >&2
    status=1
  fi
done <"$work/bins.tsv"
exit $status
