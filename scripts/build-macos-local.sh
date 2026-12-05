#!/usr/bin/env bash
# Build the macOS universal .dmg (Apple Silicon and Intel in one app) on this
# Mac, the way the CI macOS bundle job does, and print where it is.
#
#   bash scripts/build-macos-local.sh [--no-npm-ci] [--no-sbom] [--no-tests] [--dry-run]
#
# Runs on an Apple Silicon Mac with macOS's own bash 3.2 or a newer one.
# Before the first run, install (each is checked, and a missing one is named
# with the command that installs it):
#   - Xcode's command-line tools:   xcode-select --install
#   - Rust through rustup, with both Mac targets:
#       curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
#       rustup target add aarch64-apple-darwin x86_64-apple-darwin
#   - Node 22.15 or later:          https://nodejs.org (the 22 LTS installer), or brew install node@22
#   - Python 3.12 with pip, the sidecar's pinned version: the python.org
#     installer from https://www.python.org/downloads/macos/ (as CI's
#     setup-python does), or brew install python@3.12. CORELENS_PYTHON may
#     name the interpreter.
#
# The steps, in the job's order:
#   1. prerequisites, as above; and a note on the stencil converters the
#      app looks for at run time on a Mac, which the build does not carry:
#      libvisio's vss2xhtml/vsd2xhtml (brew install libvisio) and LibreOffice
#      for metafiles (brew install --cask libreoffice)
#   2. npm ci
#   3. the Mac-only tests the job runs first: pings over the ICMP socket,
#      the folder bookmarks, and the assistants' bridge socket
#   4. code signing: a "Developer ID Application" identity in your keychains
#      (security find-identity -v -p codesigning), or the one named in
#      APPLE_SIGNING_IDENTITY, signs the sidecar, the app under the hardened
#      runtime and the disk image. Without one the app is signed ad hoc, as
#      a fork's CI build is, and macOS asks before it opens the first time.
#      Notarisation: with APPLE_API_KEY (the App Store Connect key id),
#      APPLE_API_ISSUER (its issuer id) and APPLE_API_KEY_PATH (the .p8 file)
#      all set, and an identity, Tauri has Apple notarise the app and staples
#      the answer, and the disk image is then notarised and stapled too.
#      Tauri waits for Apple however long it takes: a new developer account's
#      first submissions can take hours. Ctrl-C and run again without the
#      three variables for a signed build that is not notarised.
#      Nothing here prints a key, a password or a token, or copies a key file.
#   5. the collector sidecar: sidecar/build/macos.sh with Python 3.12 (a
#      pinned, checksummed relocatable CPython, arm64 only), smoke-tested
#   6. the updater signature, when TAURI_SIGNING_PRIVATE_KEY is set or
#      ~/.tauri/corelens-desktop-ai.key exists (password from
#      TAURI_SIGNING_PRIVATE_KEY_PASSWORD, empty when unset); and the update
#      pass from CORELENS_UPDATE_TOKEN, checked against the installers'
#      repository when it is set
#   7. tauri build --target universal-apple-darwin with
#      tauri.sidecar.conf.json (plus the ad hoc signing config without an
#      identity, and tauri.updater.conf.json with the updater key), through
#      cargo-auditable so `cargo audit bin` can read what shipped. Build
#      paths are remapped out of the binary (CARGO_ENCODED_RUSTFLAGS, this
#      step only). `npm run build` inside it checks the built page with
#      scripts/check-release-bundle.mjs, which is run again after it.
#   8. the file names a download URL can carry (scripts/asset-names.mjs),
#      the collector smoke-tested from inside the built app, and
#      codesign --verify of the app
#   9. with an identity: the disk image signed (and notarised and stapled
#      with the key), then every program in the app checked for the team
#      and the hardened runtime, and Gatekeeper asked as on a double-click
#  10. the SBOM and audit of what shipped: cargo audit of both
#      architectures' executables (reported, not failed), cargo cyclonedx,
#      pip-audit of the sidecar (fails on an advisory not written up in
#      sidecar/pip-audit-ignore.txt), the npm SBOM, into bundle/dmg/sbom
#  11. SHA256SUMS.txt beside the .dmg, and a summary
#
# The first build may make macOS ask whether Terminal may control Finder:
# that is the bundler arranging the disk image's window. Allow it.
#
# --no-npm-ci keeps node_modules as it is. --no-sbom skips cargo-auditable
# and step 10 (a quicker build for trying something; not what is shipped).
# --no-tests skips step 3. --dry-run checks nothing that needs a Mac, runs
# nothing, and prints each step's commands instead.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

# What the CI macOS job builds for. scripts/build-macos-local.test.mjs holds
# these and the tauri configs below to the job in .github/workflows/build.yml.
rust_targets="aarch64-apple-darwin x86_64-apple-darwin"
tauri_target="universal-apple-darwin"
adhoc_config='{"bundle":{"macOS":{"signingIdentity":"-"}}}'
bundle="target/$tauri_target/release/bundle"

npm_ci=1
sbom=1
tests=1
dry=0
for arg in "$@"; do
  case "$arg" in
    --no-npm-ci) npm_ci=0 ;;
    --no-sbom) sbom=0 ;;
    --no-tests) tests=0 ;;
    --dry-run) dry=1 ;;
    -h|--help)
      awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "$0"
      exit 0
      ;;
    *) printf 'build-macos-local: unknown option %s (see --help)\n' "$arg" >&2; exit 2 ;;
  esac
done

step() { printf '\n\033[36m==> %s\033[0m\n' "$1"; }
say() { printf '%s\n' "$*"; }
warn() { printf '\033[33mwarning: %s\033[0m\n' "$*"; }
fail() { printf '\033[31mbuild-macos-local: %s\033[0m\n' "$*" >&2; exit 1; }
# Runs a command, or under --dry-run prints it.
run() {
  if [ "$dry" = 1 ]; then
    printf '+'
    printf ' %q' "$@"
    printf '\n'
  else
    "$@"
  fi
}

version="$(node -p "require('./package.json').version" 2>/dev/null || sed -n 's/^  "version": "\(.*\)",$/\1/p' package.json)"
pinned="$(tr -d '[:space:]' < sidecar/.python-version)"
scratch="$root/target/build-macos-local"
[ "$dry" = 1 ] && say "Dry run: nothing is installed, built or signed; the commands are printed."

# ---------------------------------------------------------------- 1
step "Prerequisites"
problems=0
missing() {
  printf '\033[31mmissing: %s\033[0m\n' "$1" >&2
  shift
  for line in "$@"; do printf '         %s\n' "$line" >&2; done
  problems=$((problems + 1))
}

if [ "$(uname -s)" != Darwin ]; then
  missing "this is $(uname -s), not macOS" "The .dmg is made with hdiutil and codesign, which exist only on a Mac."
elif [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" != 1 ]; then
  missing "an Apple Silicon Mac" \
    "The collector sidecar carries an arm64 Python (cryptography has no Intel wheel" \
    "at the pinned release) and is smoke-tested by running it, which an Intel Mac cannot."
fi

if ! xcode-select -p >/dev/null 2>&1; then
  missing "Xcode's command-line tools" "xcode-select --install"
fi
for tool in hdiutil codesign security xcrun file shasum curl; do
  command -v "$tool" >/dev/null 2>&1 || missing "$tool (part of macOS and Xcode's command-line tools)" "xcode-select --install"
done

if ! command -v rustup >/dev/null 2>&1 || ! command -v cargo >/dev/null 2>&1; then
  missing "Rust through rustup (a Homebrew rust cannot add the second target)" \
    "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh" \
    "rustup target add $rust_targets"
else
  installed="$(rustup target list --installed 2>/dev/null || true)"
  need=""
  for t in $rust_targets; do
    printf '%s\n' "$installed" | grep -qx "$t" || need="$need $t"
  done
  [ -z "$need" ] || missing "the Rust target(s)$need" "rustup target add $rust_targets"
fi

if ! command -v node >/dev/null 2>&1 || ! command -v npm >/dev/null 2>&1; then
  missing "Node 22.15 or later" "https://nodejs.org (the 22 LTS installer), or: brew install node@22"
else
  node_v="$(node -p 'process.versions.node')"
  node_major="${node_v%%.*}"
  node_minor="${node_v#*.}"
  node_minor="${node_minor%%.*}"
  if [ "$node_major" -lt 22 ] || { [ "$node_major" = 22 ] && [ "$node_minor" -lt 15 ]; }; then
    missing "Node 22.15 or later (this is $node_v)" "https://nodejs.org (the 22 LTS installer), or: brew install node@22"
  fi
fi

# A CPython of the sidecar's pinned version, with pip: CORELENS_PYTHON, then
# python3.12 on PATH, then where the python.org installer and Homebrew put it.
find_python() {
  local c v
  for c in "${CORELENS_PYTHON:-}" python3.12 \
    "/Library/Frameworks/Python.framework/Versions/$pinned/bin/python$pinned" \
    "/opt/homebrew/bin/python$pinned" "/usr/local/bin/python$pinned"; do
    [ -n "$c" ] || continue
    command -v "$c" >/dev/null 2>&1 || continue
    v="$("$c" -c 'import sys; print("%d.%d" % sys.version_info[:2])' 2>/dev/null)" || continue
    [ "$v" = "$pinned" ] || continue
    "$c" -m pip --version >/dev/null 2>&1 || continue
    command -v "$c"
    return 0
  done
  return 1
}
python="$(find_python || true)"
if [ -z "$python" ]; then
  missing "Python $pinned with pip (the sidecar's pinned version, sidecar/.python-version)" \
    "The python.org installer: https://www.python.org/downloads/macos/ (the latest $pinned.x)," \
    "or: brew install python@$pinned. CORELENS_PYTHON=/path/to/python$pinned names another."
fi

if [ "$problems" -gt 0 ]; then
  if [ "$dry" = 1 ]; then
    say "(dry run: $problems prerequisite(s) missing here; carrying on to print the steps)"
    python="${python:-python$pinned}"
  else
    fail "$problems prerequisite(s) missing; install them as above and run again"
  fi
else
  say "node $(node --version), $(cargo --version), $("$python" --version) at $python (pinned: $pinned)"
fi

# Not needed to build: what the app itself looks for when stencils are
# imported on a Mac. The Windows installer carries libvisio; the .dmg does not.
converter() {
  command -v "$1" >/dev/null 2>&1 || [ -x "/opt/homebrew/bin/$1" ] || [ -x "/usr/local/bin/$1" ]
}
if converter vss2xhtml && converter vsd2xhtml; then
  say "Visio stencils: libvisio's vss2xhtml and vsd2xhtml are installed."
else
  say "Note: importing Visio stencils on a Mac needs libvisio's vss2xhtml and vsd2xhtml: brew install libvisio"
fi
if converter soffice || [ -x /Applications/LibreOffice.app/Contents/MacOS/soffice ] || [ -x "$HOME/Applications/LibreOffice.app/Contents/MacOS/soffice" ]; then
  say "Metafile shapes: LibreOffice is installed."
else
  say "Note: shapes drawn as EMF/WMF metafiles need LibreOffice: brew install --cask libreoffice (or libreoffice.org)"
fi

[ "$dry" = 1 ] || mkdir -p "$scratch"

# ---------------------------------------------------------------- 2
if [ "$npm_ci" = 1 ]; then
  step "npm ci"
  run npm ci
fi

# ---------------------------------------------------------------- 3
if [ "$tests" = 1 ]; then
  step "The Mac-only tests"
  run cargo test -p corelens-probe --lib icmp
  run cargo test -p corelens-macos
  run cargo test -p corelens-mcp --lib bridge
fi

# ---------------------------------------------------------------- 4
step "Code signing"
identity="${APPLE_SIGNING_IDENTITY:-}"
[ "$identity" = "-" ] && identity=""
identities=""
if command -v security >/dev/null 2>&1; then
  identities="$(security find-identity -v -p codesigning 2>/dev/null || true)"
fi
if [ -n "$identity" ]; then
  if ! printf '%s\n' "$identities" | grep -qF "\"$identity\""; then
    if [ "$dry" = 1 ]; then
      warn "APPLE_SIGNING_IDENTITY names an identity this machine does not have (dry run: carrying on)"
    else
      fail "APPLE_SIGNING_IDENTITY is '$identity', which is not a valid code-signing identity in your keychains (security find-identity -v -p codesigning)"
    fi
  fi
else
  identity="$(printf '%s\n' "$identities" | sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | head -1)"
fi
if [ -n "$identity" ]; then
  export APPLE_SIGNING_IDENTITY="$identity"
  say "Signing as $identity, under the hardened runtime."
else
  unset APPLE_SIGNING_IDENTITY
  say "No Developer ID Application identity in your keychains: this app is signed AD HOC, not with a Developer ID."
fi

notarize=0
key_vars_set=0
for v in APPLE_API_KEY APPLE_API_ISSUER APPLE_API_KEY_PATH; do
  [ -n "${!v:-}" ] && key_vars_set=$((key_vars_set + 1))
done
if [ "$key_vars_set" = 3 ] && [ -n "$identity" ]; then
  if [ ! -r "$APPLE_API_KEY_PATH" ] && [ "$dry" != 1 ]; then
    fail "APPLE_API_KEY_PATH does not name a readable file (the App Store Connect key, AuthKey_<id>.p8)"
  fi
  notarize=1
  export APPLE_API_KEY APPLE_API_ISSUER APPLE_API_KEY_PATH
  say "Notarising with the App Store Connect API key in APPLE_API_KEY_PATH; Apple's answer is waited for."
else
  if [ "$key_vars_set" = 3 ]; then
    say "The App Store Connect key is set, but there is no Developer ID to sign with: NOT notarised."
  elif [ "$key_vars_set" -gt 0 ]; then
    warn "only $key_vars_set of APPLE_API_KEY, APPLE_API_ISSUER and APPLE_API_KEY_PATH are set: NOT notarised"
  else
    say "No App Store Connect key (APPLE_API_KEY, APPLE_API_ISSUER, APPLE_API_KEY_PATH): NOT notarised."
  fi
  say "macOS will ask before it opens this app the first time: right-click it, Open (or System Settings, Privacy & Security, Open Anyway)."
  # So that the bundler does not notarise by another route either.
  unset APPLE_API_KEY APPLE_API_ISSUER APPLE_API_KEY_PATH APPLE_ID APPLE_PASSWORD
fi

# ---------------------------------------------------------------- 5
step "Collector sidecar (Python $pinned)"
# sidecar/build/macos.sh installs with the Python it is given and runs its
# smoke test with `python3`, which CI's setup-python makes the same one.
pybin="$scratch/python-bin"
if [ "$dry" = 1 ]; then
  say "(python3 on PATH is made $python for this build)"
else
  mkdir -p "$pybin"
  ln -sf "$python" "$pybin/python3"
  export PATH="$pybin:$PATH"
fi
run bash sidecar/build/macos.sh "$python"

# ---------------------------------------------------------------- 6
step "Updater signature"
keyfile="$HOME/.tauri/corelens-desktop-ai.key"
updater=0
if [ -n "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
  updater=1
  say "Using the updater key in TAURI_SIGNING_PRIVATE_KEY."
elif [ -f "$keyfile" ]; then
  updater=1
  # Read into this process's environment only; never printed.
  if [ "$dry" != 1 ]; then
    TAURI_SIGNING_PRIVATE_KEY="$(cat "$keyfile")"
    export TAURI_SIGNING_PRIVATE_KEY
  fi
  say "Using the updater key from $keyfile"
else
  say "No updater key (TAURI_SIGNING_PRIVATE_KEY or $keyfile): no update archive or updater signature is produced."
fi
if [ "$updater" = 1 ]; then
  export TAURI_SIGNING_PRIVATE_KEY_PASSWORD="${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}"
fi

# The pass a copy shows to download an update, compiled in from the
# environment as the release build does it. Said, never printed.
step "Update pass"
update_pass=0
if [ -n "${CORELENS_UPDATE_TOKEN:-}" ]; then
  update_pass=1
  if [ "$dry" = 1 ]; then
    say "(would ask the installers' repository with the pass, which goes to curl on its standard input)"
  else
    # The header goes in on standard input, so the pass is in no process's arguments.
    status="$(printf 'header = "Authorization: Bearer %s"\n' "$CORELENS_UPDATE_TOKEN" |
      curl -sS -K - -o /dev/null -w '%{http_code}' --max-time 30 -H "Accept: application/vnd.github+json" \
        "https://api.github.com/repos/Ritaj-LLC/corelens-desktop-ai-installers/releases?per_page=1" || true)"
    [ "$status" = 200 ] || fail "the update pass in CORELENS_UPDATE_TOKEN cannot read the installers (HTTP ${status:-none}): it has ended, awaits approval, or is for another repository"
  fi
  say "An update pass is in the environment and is compiled in."
else
  say "No update pass (CORELENS_UPDATE_TOKEN): copies of this build cannot download an update and are updated by hand."
fi

# ---------------------------------------------------------------- 7
runner="$root/scripts/sbom/cargo-auditable-runner"
if [ "$sbom" = 1 ]; then
  step "SBOM tools"
  for pair in cargo-auditable:auditable cargo-audit:audit cargo-cyclonedx:cyclonedx; do
    crate="${pair%%:*}"
    sub="${pair#*:}"
    if [ "$dry" = 1 ] || ! cargo "$sub" --version >/dev/null 2>&1; then
      [ "$dry" = 1 ] || say "installing $crate (once)"
      run cargo install --locked "$crate"
    fi
  done
  run "$runner" --version
fi

configs=(--config src-tauri/tauri.sidecar.conf.json)
if [ -z "$identity" ]; then
  configs+=(--config "$adhoc_config")
fi
if [ "$updater" = 1 ]; then
  configs+=(--config src-tauri/tauri.updater.conf.json)
fi
if [ "$sbom" = 1 ]; then
  # By absolute path: tauri moves into src-tauri before starting the runner.
  configs+=(--runner "$runner")
fi

step "tauri build --target $tauri_target"
run rm -rf "$bundle/dmg" "$bundle/macos"
# Build paths are remapped for this step only. CARGO_ENCODED_RUSTFLAGS takes
# the flags one by one, separated by 0x1f, so a folder with a space in its
# name stays one flag; any flags already set are carried into it.
sep=$'\x1f'
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
encoded="${CARGO_ENCODED_RUSTFLAGS:-}"
if [ -z "$encoded" ] && [ -n "${RUSTFLAGS:-}" ]; then
  for f in $RUSTFLAGS; do encoded="${encoded:+$encoded$sep}$f"; done
fi
for f in "--remap-path-prefix=$HOME=/build/home" "--remap-path-prefix=$cargo_home/registry/src=/build/registry" "--remap-path-prefix=$root=/build/src"; do
  encoded="${encoded:+$encoded$sep}$f"
done
say "(build paths remapped: \$HOME to /build/home, the cargo registry to /build/registry, this checkout to /build/src)"
(
  export CARGO_ENCODED_RUSTFLAGS="$encoded"
  run npm run tauri build -- --target "$tauri_target" "${configs[@]}"
)

# ---------------------------------------------------------------- 8
step "Asset names, the page and the collector inside the app"
run node scripts/asset-names.mjs "$bundle/dmg" "$bundle/macos"
run node scripts/check-release-bundle.mjs dist
if [ "$dry" = 1 ]; then
  app="$bundle/macos/Corelens Desktop AI.app"
  dmg="$bundle/dmg/Corelens-Desktop-AI_${version}_universal.dmg"
else
  # The first match of a glob, or nothing.
  first() { if [ -e "$1" ]; then printf '%s' "$1"; fi; }
  app="$(first "$bundle"/macos/*.app)"
  dmg="$(first "$bundle"/dmg/*.dmg)"
  [ -n "$app" ] || fail "no .app in $bundle/macos"
  [ -n "$dmg" ] || fail "no .dmg in $bundle/dmg"
fi
run "$python" sidecar/build/smoke.py "$app/Contents/Resources/sidecar/bin/python" resources/templates/ntc
run codesign --verify --deep --strict --verbose=1 "$app"

# ---------------------------------------------------------------- 9
app_notarized=no
dmg_notarized=no
if [ -n "$identity" ]; then
  step "Sign and notarise the disk image"
  run codesign --force --timestamp --sign "$identity" "$dmg"
  if [ "$notarize" = 1 ]; then
    said="$scratch/notary.json"
    if [ "$dry" = 1 ]; then
      run xcrun notarytool submit "$dmg" --key "\$APPLE_API_KEY_PATH" --key-id "\$APPLE_API_KEY" --issuer "\$APPLE_API_ISSUER" --wait --timeout 15m --output-format json
      run xcrun stapler staple "$dmg"
    else
      xcrun notarytool submit "$dmg" --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" \
        --wait --timeout 15m --output-format json > "$said" || true
      field() { sed -n "s/.*\"$1\"[[:space:]]*:[[:space:]]*\"\([^\"]*\)\".*/\1/p" "$said" | head -1; }
      status="$(field status)"
      case "$status" in
        Accepted)
          xcrun stapler staple "$dmg"
          dmg_notarized=yes
          ;;
        Invalid|Rejected)
          id="$(field id)"
          if [ -n "$id" ]; then
            xcrun notarytool log "$id" --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" || true
          fi
          fail "Apple did not accept the disk image (status: $status); its log is above"
          ;;
        *)
          warn "Apple has not answered for the disk image in 15 minutes (status: ${status:-none}). It is signed and holds the notarised app, and is NOT itself notarised."
          ;;
      esac
    fi
  fi

  step "What macOS will say of it"
  if [ "$dry" = 1 ]; then
    run codesign -dv "$app"
    say "(every Mach-O in the app: signed by the same team, executables under the hardened runtime)"
    if [ "$notarize" = 1 ]; then
      run xcrun stapler validate "$app"
      run spctl --assess --type execute --verbose=2 "$app"
    fi
  else
    team="$({ codesign -dv "$app" 2>&1 || true; } | sed -n 's/^TeamIdentifier=//p')"
    if [ -z "$team" ] || [ "$team" = "not set" ]; then
      fail "the app carries no team: it was not signed with the Developer ID"
    fi
    bad=0
    while IFS= read -r -d '' f; do
      file -b "$f" | grep -q 'Mach-O' || continue
      told="$(codesign -dv --verbose=2 "$f" 2>&1 || true)"
      if ! printf '%s\n' "$told" | grep -q "^TeamIdentifier=$team\$"; then
        printf '%s is not signed by team %s\n' "${f#"$app"/}" "$team" >&2
        bad=1
      elif printf '%s\n' "$told" | grep -q '^Format=.*Mach-O' && file -b "$f" | grep -q 'executable' && ! printf '%s\n' "$told" | grep -q 'flags=.*runtime'; then
        printf '%s is not under the hardened runtime\n' "${f#"$app"/}" >&2
        bad=1
      fi
    done < <(find "$app" -type f \( -perm -u+x -o -name '*.so' -o -name '*.dylib' \) -print0)
    [ "$bad" = 0 ] || fail "some programs in the app are not signed as notarisation requires (above)"
    say "Every program in the app is signed by team $team."
    if [ "$notarize" = 1 ]; then
      xcrun stapler validate "$app"
      spctl --assess --type execute --verbose=2 "$app"
      app_notarized=yes
      if [ "$dmg_notarized" = yes ]; then
        xcrun stapler validate "$dmg"
        spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
      fi
    fi
  fi
fi

# ---------------------------------------------------------------- 10
if [ "$sbom" = 1 ]; then
  step "SBOM and audit of what shipped"
  out="$bundle/dmg/sbom"
  run mkdir -p "$out"
  for t in $rust_targets; do
    if [ "$dry" = 1 ]; then
      run cargo audit bin "target/$t/release/corelens-desktop-ai"
    elif ! cargo audit bin "target/$t/release/corelens-desktop-ai"; then
      warn "cargo audit found advisories in the $t executable"
    fi
  done
  (
    cd src-tauri
    run cargo cyclonedx --format json --target aarch64-apple-darwin --override-filename corelens-rust.cdx
  )
  run mv -f src-tauri/corelens-rust.cdx.json "$out/corelens-rust.cdx.json"
  # pip-audit in a venv of its own, so nothing is installed into the Python above.
  venv="$scratch/audit-venv"
  [ -x "$venv/bin/python" ] || run "$python" -m venv "$venv"
  run "$venv/bin/python" -m pip install --disable-pip-version-check -q pip-audit==2.10.1
  ignore=()
  while read -r first _; do
    case "$first" in [A-Z]*) ignore+=(--ignore-vuln "$first") ;; esac
  done < sidecar/pip-audit-ignore.txt
  run "$venv/bin/python" -m pip_audit -r sidecar/requirements.txt --require-hashes --disable-pip \
    ${ignore[@]+"${ignore[@]}"} --format cyclonedx-json -o "$out/sidecar-python.cdx.json"
  run npx --yes @cyclonedx/cyclonedx-npm@6.0.1 --omit dev --output-format JSON --output-file "$out/page-npm.cdx.json"
fi

# ---------------------------------------------------------------- 11
step "Checksums"
if [ "$dry" = 1 ]; then
  say "+ (cd $bundle/dmg && shasum -a 256 $(basename "$dmg") > SHA256SUMS.txt)"
  say ""
  say "Dry run finished: nothing was built."
  exit 0
fi
(cd "$bundle/dmg" && shasum -a 256 "$(basename "$dmg")" > SHA256SUMS.txt)

size="$(du -h "$dmg" | cut -f1)"
signed="ad hoc (no Developer ID)"
[ -n "$identity" ] && signed="Developer ID ($identity)"
updater_sig=no
[ -n "$(first "$bundle"/macos/*.tar.gz.sig)" ] && updater_sig=yes
pass_said=no
[ "$update_pass" = 1 ] && pass_said=yes

printf '\n\033[32mDisk image: %s/%s\033[0m\n' "$root" "$dmg"
say "  $size, version $version, universal (Apple Silicon and Intel)"
say "  signed: $signed"
say "  notarised: app $app_notarized, disk image $dmg_notarized"
say "  updater signature: $updater_sig, update pass: $pass_said"
say "  checksums: $root/$bundle/dmg/SHA256SUMS.txt"
[ "$sbom" = 1 ] && say "  SBOMs: $root/$bundle/dmg/sbom"

say ""
say "What to do next:"
say "  1. Open the .dmg (open \"$root/$dmg\") and drag Corelens Desktop AI to Applications."
if [ "$app_notarized" = yes ]; then
  say "  2. Open it from Applications with a double-click: it is notarised, so macOS opens it without asking."
else
  say "  2. The first time, right-click it in Applications and choose Open, then Open again"
  say "     (or System Settings, Privacy & Security, Open Anyway): it is not notarised."
fi
say "  3. Check what macOS says of it:"
say "     spctl --assess --type execute -vv \"/Applications/Corelens Desktop AI.app\""
say "  4. In the app: Help, About shows version $version; Discover, Collect should find the collector."
say "  5. To import Visio stencils on this Mac: brew install libvisio (and brew install --cask libreoffice for metafiles)."
if [ "$updater_sig" = yes ]; then
  say "  6. The update archive and its signature are in $root/$bundle/macos (for a release, scripts/publish-update.sh)."
fi
