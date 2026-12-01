#!/usr/bin/env bash
# After a release: puts its installers where the application's update can
# fetch them, and the update file where the application asks.
#
#   scripts/publish-update.sh X.Y.Z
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
#      publishes it at the update address.
set -euo pipefail

version="${1:?usage: publish-update.sh X.Y.Z}"
case "$version" in *[!0-9.]*|"") echo "not a release version: $version" >&2; exit 1 ;; esac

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
said="$(node -e 'console.log(JSON.parse(require("fs").readFileSync(process.argv[1], "utf8")).version)' "$work/latest.json")"
[ "$said" = "$version" ] || { echo "the release's update file says $said, not $version" >&2; exit 1; }

if ! gh release view "v$version" -R "$installers" >/dev/null 2>&1; then
  gh release create "v$version" -R "$installers" --title "Corelens Desktop AI $version" \
    --notes "The installers of $version, for the application's update."
fi
gh release upload "v$version" -R "$installers" --clobber \
  "$work"/*_x64-setup.exe "$work/Corelens-Desktop-AI.app.tar.gz"
gh api "repos/$installers/releases/tags/v$version" --jq '[.assets[] | {name, id}]' > "$work/assets.json"

node "$here/scripts/update-manifest.mjs" "$work/latest.json" "$work/assets.json" "$installers" > "$work/published.json"

git -C "$updates" pull --quiet --ff-only origin main
mkdir -p "$updates/corelens-desktop-ai"
cp "$work/published.json" "$updates/corelens-desktop-ai/latest.json"
git -C "$updates" add corelens-desktop-ai/latest.json
if git -C "$updates" diff --cached --quiet; then
  echo "the update address already says $version"
else
  git -C "$updates" commit --quiet -m "Corelens Desktop AI $version"
  git -C "$updates" push --quiet origin main
  echo "published: https://updates.ritajit.com/corelens-desktop-ai/latest.json says $version"
fi
