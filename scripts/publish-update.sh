#!/usr/bin/env bash
# After a release: puts its installers where the application's update can
# fetch them, and the update file where the application asks.
#
#   scripts/publish-update.sh X.Y.Z [--older]
#
# Run by hand by whoever cut the release, once its build has finished,
# signed in to GitHub (`gh`) as an account that can read the source
# repository's release and write to the two repositories below. Nothing
# here is secret: the pass a copy shows to download is in the build.
#
# What it does, in order, stopping at the first thing that is not right:
#   1. takes the release's update file and the two files an update
#      installs, and checks them against the release's own checksums;
#   2. puts those two files, as assets of a release of the same name, in
#      the repository kept for installers;
#   3. writes the update file with each installer at its asset there, and
#      publishes it at the update address. When that puts a newer version
#      there, the update file that was live is first kept as
#      before/X.Y.Z.json (X.Y.Z being the newer version), in the same
#      commit: it names the version before, with its installers and
#      signatures, and is what a copy of X.Y.Z asks when its person chooses
#      to go back to the previous version. Each release has its own file,
#      written once: a later release, or an earlier one put back, does not
#      change what a version goes back to.
#
# Run a second time for the same version it changes nothing: a file that
# is already there, whole and the same, is left as it is, so the address
# the update file names for it stays good. It refuses to put an older version at the
# update address than the one there, unless told --older, and then leaves
# the files under before/ as they are.
set -euo pipefail

version="${1:?usage: publish-update.sh X.Y.Z [--older]}"
older="${2:-}"
case "$version" in *[!0-9.]*|"") echo "not a release version: $version" >&2; exit 1 ;; esac
[ -z "$older" ] || [ "$older" = "--older" ] || { echo "unknown option: $older" >&2; exit 1; }

# The version an update file names, or nothing when it is not one.
said_by() {
  node -e 'try { const v = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8")).version; if (typeof v === "string") console.log(v); } catch {}' "$1"
}

source_repo="malmoola/Corelens-Desktop-AI"
installers="Ritaj-LLC/corelens-desktop-ai-installers"
# A checkout of the repository that serves the update address.
updates="${CORELENS_UPDATES_CHECKOUT:-$HOME/ritaj-updates}"
here="$(cd "$(dirname "$0")/.." && pwd)"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

gh release download "v$version" -R "$source_repo" -D "$work" \
  -p latest.json -p SHA256SUMS.txt -p '*_x64-setup.exe' -p 'Corelens-Desktop-AI.app.tar.gz'
(cd "$work" && sha256sum --check --ignore-missing SHA256SUMS.txt)
said="$(said_by "$work/latest.json")"
[ "$said" = "$version" ] || { echo "the release's update file says '$said', not $version" >&2; exit 1; }

if ! gh release view "v$version" -R "$installers" >/dev/null 2>&1; then
  gh release create "v$version" -R "$installers" --title "Corelens Desktop AI $version" \
    --notes "The installers of $version, for the application's update."
fi
# A file already there whole and the same (its upload finished, its content
# this file's) is left alone: putting it again would give it a new address,
# and the update file that is live names the old one. One that is there in
# part, or whose content differs (a release cut again for the same version
# has new files under new signatures), is replaced.
for file in "$work"/*_x64-setup.exe "$work/Corelens-Desktop-AI.app.tar.gz"; do
  name="$(basename "$file")"
  sum="sha256:$(sha256sum < "$file" | cut -d' ' -f1)"
  there="$(gh api "repos/$installers/releases/tags/v$version" --jq "[.assets[] | select(.name == \"$name\") | \"\(.state) \(.digest // \"unknown\")\"] | first // \"\"")"
  same=no
  if [ "$there" = "uploaded $sum" ]; then
    same=yes
  elif [ "$there" = "uploaded unknown" ]; then
    # No digest is told for it: fetched, and compared byte for byte.
    rm -rf "$work/there" && mkdir -p "$work/there"
    gh release download "v$version" -R "$installers" -p "$name" -D "$work/there"
    if cmp -s "$work/there/$name" "$file"; then same=yes; fi
  fi
  if [ "$same" = yes ]; then
    echo "already there: $name"
  else
    [ -z "$there" ] || echo "replacing $name (there: $there)"
    gh release upload "v$version" -R "$installers" --clobber "$file"
  fi
done
gh api "repos/$installers/releases/tags/v$version" --jq '[.assets[] | select(.state == "uploaded") | {name, id}]' > "$work/assets.json"

node "$here/scripts/update-manifest.mjs" "$work/latest.json" "$work/assets.json" "$installers" > "$work/published.json"
# Never an empty or a half-written file at the address every copy asks.
wrote="$(said_by "$work/published.json")"
[ "$wrote" = "$version" ] || { echo "the update file that was written says '$wrote', not $version: nothing is published" >&2; exit 1; }

git -C "$updates" pull --quiet --ff-only origin main
# Which file goes where is decided in one place, which is tested: the live
# file kept as this version's file under before/ when a newer version
# replaces it, an older version refused unless --older.
node "$here/scripts/update-manifest.mjs" --put "$updates/corelens-desktop-ai" "$work/published.json" ${older:+"$older"}
git -C "$updates" add corelens-desktop-ai/latest.json
if [ -d "$updates/corelens-desktop-ai/before" ]; then
  git -C "$updates" add corelens-desktop-ai/before
fi
if git -C "$updates" diff --cached --quiet; then
  echo "the update address already says $version"
else
  git -C "$updates" commit --quiet -m "Corelens Desktop AI $version"
  git -C "$updates" push --quiet origin main
  echo "published: https://updates.ritajit.com/corelens-desktop-ai/latest.json says $version"
fi
# What a copy of this version is told when its person goes back.
if [ -f "$updates/corelens-desktop-ai/before/$version.json" ]; then
  echo "           https://updates.ritajit.com/corelens-desktop-ai/before/$version.json says $(said_by "$updates/corelens-desktop-ai/before/$version.json")"
else
  echo "           no file says which version came before $version: its copies are offered none to go back to"
fi
