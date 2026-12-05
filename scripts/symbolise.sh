#!/usr/bin/env bash
# Resolves the call stack of a crash report to function, file and line.
#
#   scripts/symbolise.sh <crash report> <symbols> [module]
#
# <symbols> is what the build machine kept for the release that wrote the
# report: the PDB (Windows, with the executable kept beside it), the dSYM
# folder (macOS), or, on Linux, the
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

[ $# -ge 2 ] || { sed -n '2,21p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
report=$1; syms=$2; module=${3:-corelens-desktop-ai}
[ -f "$report" ] || { echo "no such report: $report" >&2; exit 1; }
[ -e "$syms" ] || { echo "no such symbols: $syms" >&2; exit 1; }

# Offsets of the chosen module, one hex value per line, with the frame number.
mapfile -t frames < <(grep -E "^ *#[0-9]+ ${module}(\.exe)?\+0x[0-9a-fA-F]+" "$report" | sed -E 's/^ *#([0-9]+) [^+]+\+(0x[0-9a-fA-F]+).*/\1 \2/')
[ ${#frames[@]} -gt 0 ] || { echo "no ${module}+offset lines in $report" >&2; exit 1; }
offsets=(); for f in "${frames[@]}"; do offsets+=("${f#* }"); done

# llvm-symbolizer's own failure is shown and stops the script: a frame list
# of ??s with no reason is no answer.
symbolize() {
  command -v llvm-symbolizer >/dev/null || { echo "llvm-symbolizer is needed for $syms" >&2; exit 1; }
  out=$(llvm-symbolizer "$@") || { echo "llvm-symbolizer could not read $syms" >&2; exit 1; }
}

case "$syms" in
  *.pdb)
    # llvm-symbolizer reads a PDB only through the executable whose debug
    # directory names it: the one the build kept beside it. The report's
    # offsets are from the image's load address, which --relative-address
    # adds the PE's image base to.
    exe="$(dirname "$syms")/${module%.exe}.exe"
    [ -f "$exe" ] || { echo "no $exe beside $syms: keep the release's executable with its PDB" >&2; exit 1; }
    symbolize --obj="$exe" --demangle --inlining --print-address --relative-address "${offsets[@]}"
    ;;
  *.dSYM|*.dSYM/)
    # The DWARF file inside the bundle, read at the image's own __TEXT base:
    # the report's offsets are from where the image was loaded. A universal
    # build is read for SYMBOLISE_ARCH (arm64 unless set).
    dwarf=("${syms%/}"/Contents/Resources/DWARF/*)
    [ -f "${dwarf[0]}" ] || { echo "no DWARF file inside $syms" >&2; exit 1; }
    base=0x100000000
    addrs=(); for o in "${offsets[@]}"; do addrs+=("$(printf '0x%x' $((base + o)))"); done
    symbolize --obj="${dwarf[0]}" --default-arch="${SYMBOLISE_ARCH:-arm64}" --demangle --inlining --print-address "${addrs[@]}"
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
