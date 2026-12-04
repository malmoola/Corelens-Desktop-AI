#!/usr/bin/env bash
# Resolves the call stack of a crash report to function, file and line.
#
#   scripts/symbolise.sh <crash report> <symbols> [module]
#
# <symbols> is what the build machine kept for the release that wrote the
# report: the PDB (Windows), the dSYM folder (macOS), or, on Linux, the
# .debug file scripts/linux-symbols.sh split off the executable. (A packed
# .dwp beside an executable that was stripped at link time resolves nothing.) The report's
# lines look like
#
#   #03 corelens-desktop-ai+0x1a2b2c
#
# where the number after + is the address inside that module. Lines for other
# modules (system libraries) and lines the build already named are skipped.
# [module] is the module name to resolve; the default is corelens-desktop-ai
# (with or without .exe).
#
# Needs addr2line (binutils) for ELF, llvm-symbolizer for a PDB or a dSYM.
# Nothing is sent anywhere; the report and the symbols are read from disk.
set -euo pipefail

[ $# -ge 2 ] || { sed -n '2,22p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
report=$1; syms=$2; module=${3:-corelens-desktop-ai}
[ -f "$report" ] || { echo "no such report: $report" >&2; exit 1; }
[ -e "$syms" ] || { echo "no such symbols: $syms" >&2; exit 1; }

# Offsets of the chosen module, one hex value per line, with the frame number.
mapfile -t frames < <(grep -E "^ *#[0-9]+ ${module}(\.exe)?\+0x[0-9a-fA-F]+" "$report" | sed -E 's/^ *#([0-9]+) [^+]+\+(0x[0-9a-fA-F]+).*/\1 \2/')
[ ${#frames[@]} -gt 0 ] || { echo "no ${module}+offset lines in $report" >&2; exit 1; }
offsets=(); for f in "${frames[@]}"; do offsets+=("${f#* }"); done

case "$syms" in
  *.pdb|*.dSYM|*.dSYM/*)
    command -v llvm-symbolizer >/dev/null || { echo "llvm-symbolizer is needed for $syms" >&2; exit 1; }
    out=$(llvm-symbolizer --obj="$syms" --demangle --inlining --print-address --relative-address "${offsets[@]}" 2>/dev/null || true)
    ;;
  *)
    command -v addr2line >/dev/null || { echo "addr2line (binutils) is needed" >&2; exit 1; }
    out=$(addr2line -e "$syms" -f -C -i -a "${offsets[@]}")
    ;;
esac

# addr2line prints "0xADDR" then function/file pairs; llvm-symbolizer prints
# the same after --print-address. Both are shown under the
# frame number of the report.
printf '%s\n' "$out" | awk -v frames="$(printf '%s\n' "${frames[@]}" | cut -d' ' -f1 | tr '\n' ' ')" '
  BEGIN { n = split(frames, fr, " "); k = 0 }
  /^0x[0-9a-fA-F]+$/ { k++; printf "#%s %s\n", fr[k], $0; next }
  /^$/ { next }
  { printf "      %s\n", $0 }
'
