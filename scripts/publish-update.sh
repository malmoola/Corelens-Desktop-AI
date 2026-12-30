#!/usr/bin/env bash
# After a release: puts its installers where the application's update can
# fetch them, and the update file where the application asks.
#
#   scripts/publish-update.sh X.Y.Z [--older]
#
# Run by hand by whoever cut the release, once its build has finished,
# signed in to GitHub (`gh`) as an account that can read the source
# repository's release and write to the repositories below. Nothing here
# is secret and the application holds no secret either: the installers
# are public files, and a copy installs one only when its signature
# verifies against the key the copy was built with.
#
# What it does, in order, stopping at the first thing that is not right:
#   1. takes the release's update file and the two files an update
#      installs from the source repository's release, and checks them
#      against the release's own checksums;
#   2. puts those two files, as assets of a release of the same name, in
#      the public repository: the place the update file names, and the
#      one place every copy downloads from;
#   3. writes the update file with each installer at its public address,
#      and publishes it at the update address. That one file is written
#      there: anything else in its folder is left as it is.
#
# A release that has no Windows installer (its update file names no
# Windows platform) is published for the Mac alone: the Mac archive is the
# one file put in the public repository, and the update file written
# names what it was given and nothing more.
#
# Run a second time for the same version it changes nothing: a file that
# is already there, whole and the same, is left as it is, and a commit
# made by a run whose push did not arrive is pushed. It refuses to put an
# older version at the update address than the one there, unless told
# --older.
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
here="$(cd "$(dirname "$0")/.." && pwd)"
# The public repository, named in one place: the program that writes the
# update file.
public="$(node "$here/scripts/update-manifest.mjs" --public-repository)"
case "$public" in */*) ;; *) echo "the public repository is not named: '$public'" >&2; exit 1 ;; esac
# A checkout of the repository that serves the update address.
updates="${CORELENS_UPDATES_CHECKOUT:-$HOME/ritaj-updates}"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# What a repository's release says of one of its assets: "state digest",
# the digest "unknown" when none is told, and nothing when there is no
# such asset.
asset_there() { # repository version name
  gh api "repos/$1/releases/tags/v$2" --jq "[.assets[] | select(.name == \"$3\") | \"\(.state) \(.digest // \"unknown\")\"] | first // \"\""
}

# Puts files, as assets of the release of a version, in a repository. The
# release is made when it is not there.
#
# A file already there whole and the same (its upload finished, its content
# this file's) is left alone, so a second run changes nothing and an
# address that names it stays good. One that is there in part, or whose
# content differs (a release cut again for the same version has new files
# under new signatures), is replaced.
put_files() { # repository version file...
  local repo="$1" of="$2" file name sum there same
  shift 2
  if ! gh release view "v$of" -R "$repo" >/dev/null 2>&1; then
    gh release create "v$of" -R "$repo" --title "Corelens Desktop AI $of" \
      --notes "The installers of $of, for the application's update."
  fi
  for file in "$@"; do
    name="$(basename "$file")"
    sum="sha256:$(sha256sum < "$file" | cut -d' ' -f1)"
    there="$(asset_there "$repo" "$of" "$name")"
    same=no
    if [ "$there" = "uploaded $sum" ]; then
      same=yes
    elif [ "$there" = "uploaded unknown" ]; then
      # No digest is told for it: fetched, and compared byte for byte.
      rm -rf "$work/there" && mkdir -p "$work/there"
      gh release download "v$of" -R "$repo" -p "$name" -D "$work/there"
      if cmp -s "$work/there/$name" "$file"; then same=yes; fi
    fi
    if [ "$same" = yes ]; then
      echo "already there: $repo v$of $name"
    else
      [ -z "$there" ] || echo "replacing $name in $repo v$of (there: $there)"
      gh release upload "v$of" -R "$repo" --clobber "$file"
      echo "put: $repo v$of $name"
    fi
  done
}

gh release download "v$version" -R "$source_repo" -D "$work" \
  -p latest.json -p SHA256SUMS.txt -p '*_x64-setup.exe' -p 'Corelens-Desktop-AI.app.tar.gz'
(cd "$work" && sha256sum --check --ignore-missing SHA256SUMS.txt)
said="$(said_by "$work/latest.json")"
[ "$said" = "$version" ] || { echo "the release's update file says '$said', not $version" >&2; exit 1; }
# The platforms the release's own update file names decide which files an
# update installs: a Windows installer is put only where it is named.
platforms="$(node -e 'const m = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8")); console.log(Object.keys(m.platforms ?? {}).join(" "));' "$work/latest.json")"
case " $platforms " in
  *" windows-x86_64 "*) files=("$work"/*_x64-setup.exe "$work/Corelens-Desktop-AI.app.tar.gz") ;;
  *" darwin-aarch64 "*)
    echo "v$version has no Windows installer: it is published for the Mac alone"
    files=("$work/Corelens-Desktop-AI.app.tar.gz") ;;
  *) echo "the release's update file names no platform an update installs: '$platforms'" >&2; exit 1 ;;
esac
for file in "${files[@]}"; do
  [ -s "$file" ] || { echo "the release has no $(basename "$file")" >&2; exit 1; }
done

# The public place: what the update file written below names, and where
# every copy downloads from, whichever version it is.
put_files "$public" "$version" "${files[@]}"
gh api "repos/$public/releases/tags/v$version" --jq '[.assets[] | select(.state == "uploaded") | {name, id}]' > "$work/assets.json"

node "$here/scripts/update-manifest.mjs" "$work/latest.json" "$work/assets.json" "$public" > "$work/published.json"
# Never an empty or a half-written file at the address every copy asks.
wrote="$(said_by "$work/published.json")"
[ "$wrote" = "$version" ] || { echo "the update file that was written says '$wrote', not $version: nothing is published" >&2; exit 1; }

git -C "$updates" pull --quiet --ff-only origin main

# What is written at the address is decided in one place, which is tested:
# the one file every copy asks, an older version refused unless --older.
node "$here/scripts/update-manifest.mjs" --put "$updates/corelens-desktop-ai" "$work/published.json" ${older:+"$older"}
git -C "$updates" add corelens-desktop-ai/latest.json
if git -C "$updates" diff --cached --quiet; then
  echo "the update file in $updates already says $version"
else
  git -C "$updates" commit --quiet -m "Corelens Desktop AI $version"
fi
# Pushed whenever the checkout holds a commit the address does not have
# (the pull above read what the address has): the one just made, or one
# made by an earlier run whose push did not arrive. That run left the file
# as this one would write it, so there was nothing to commit above, and
# without this it would never be published.
ahead="$(git -C "$updates" rev-list --count origin/main..HEAD)"
if [ "$ahead" -gt 0 ]; then
  git -C "$updates" push --quiet origin HEAD:main
  echo "published: https://updates.ritajit.com/corelens-desktop-ai/latest.json says $version"
else
  echo "the update address already says $version"
fi
