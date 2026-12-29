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
#      installs, and checks them against the release's own checksums;
#   2. puts those two files, as assets of a release of the same name, in
#      the repository earlier versions download from, which is not open
#      to the public (see the note at that step);
#   3. puts the same two files, as assets of a release of the same name,
#      in the public repository: the place the update file names;
#   4. when the update file that is live is about to be kept for going
#      back and still names its installers in the repository of step 2,
#      copies that version's two files from there into a release of that
#      version in the public repository, each checked against the SHA-256
#      its asset there reports;
#   5. writes the update file with each installer at its public address,
#      and publishes it at the update address. When that puts a newer
#      version there, the update file that was live is first kept as
#      before/X.Y.Z.json (X.Y.Z being the newer version), in the same
#      commit: it names the version before, with its installers (at their
#      public address) and signatures, and is what a copy of X.Y.Z asks
#      when its person chooses to go back to the previous version. Each
#      release has its own file, written once: a later release, or an
#      earlier one put back, does not change what a version goes back to.
#
# Run a second time for the same version it changes nothing: a file that
# is already there, whole and the same, is left as it is. It refuses to
# put an older version at the update address than the one there, unless
# told --older, and then leaves the files under before/ as they are.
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
# Where copies of earlier versions download from. Not open to the public.
former="Ritaj-LLC/corelens-desktop-ai-installers"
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
# release is made when it is not there: shown as the repository's latest
# as GitHub decides by itself (`auto`), or never (`false`), which is for
# the release of an earlier version made after a later one.
#
# A file already there whole and the same (its upload finished, its content
# this file's) is left alone, so a second run changes nothing and an
# address that names it stays good. One that is there in part, or whose
# content differs (a release cut again for the same version has new files
# under new signatures), is replaced.
put_files() { # repository version latest file...
  local repo="$1" of="$2" latest="$3" file name sum there same
  local -a shown=()
  shift 3
  [ "$latest" = auto ] || shown=("--latest=$latest")
  if ! gh release view "v$of" -R "$repo" >/dev/null 2>&1; then
    gh release create "v$of" -R "$repo" --title "Corelens Desktop AI $of" "${shown[@]}" \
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
files=("$work"/*_x64-setup.exe "$work/Corelens-Desktop-AI.app.tar.gz")
for file in "${files[@]}"; do
  [ -s "$file" ] || { echo "the release has no $(basename "$file")" >&2; exit 1; }
done

# Copies of versions released before the installers were public download
# from this repository, with a credential those versions were built with.
# They keep doing so until that credential is revoked. Once it is, nothing
# reads this repository any more and this one line is removed.
put_files "$former" "$version" auto "${files[@]}"

# The public place: what the update file written below names.
put_files "$public" "$version" auto "${files[@]}"
gh api "repos/$public/releases/tags/v$version" --jq '[.assets[] | select(.state == "uploaded") | {name, id}]' > "$work/assets.json"

node "$here/scripts/update-manifest.mjs" "$work/latest.json" "$work/assets.json" "$public" > "$work/published.json"
# Never an empty or a half-written file at the address every copy asks.
wrote="$(said_by "$work/published.json")"
[ "$wrote" = "$version" ] || { echo "the update file that was written says '$wrote', not $version: nothing is published" >&2; exit 1; }

git -C "$updates" pull --quiet --ff-only origin main

# The update file that is live is kept for going back when a newer version
# replaces it. Where it still names its installers in the repository that
# is not open to the public, the kept file names them at their public
# address, so they have to be there first: each is taken from that
# repository's release, checked against the SHA-256 its asset there
# reports, and put in a release of its own version in the public one.
# Nothing is listed when no file would be kept or its installers are
# public already, which is also so on a second run.
node "$here/scripts/update-manifest.mjs" --to-keep "$updates/corelens-desktop-ai" "$work/published.json" > "$work/to-keep.txt"
if [ -s "$work/to-keep.txt" ]; then
  mkdir -p "$work/before"
  before_version=""
  before_files=()
  while IFS=$'\t' read -r of name; do
    case "$of" in *[!0-9.]*|"") echo "not a release version: $of" >&2; exit 1 ;; esac
    case "$name" in */*|""|.*) echo "not a file name: $name" >&2; exit 1 ;; esac
    [ -z "$before_version" ] || [ "$before_version" = "$of" ] || { echo "the live update file names two versions: $before_version and $of" >&2; exit 1; }
    before_version="$of"
    there="$(asset_there "$former" "$of" "$name")"
    case "$there" in
      "uploaded sha256:"*) ;;
      *) echo "$former v$of $name: no finished upload with a SHA-256 to check against (there: ${there:-nothing}): nothing is published" >&2; exit 1 ;;
    esac
    gh release download "v$of" -R "$former" -p "$name" -D "$work/before"
    sum="sha256:$(sha256sum < "$work/before/$name" | cut -d' ' -f1)"
    [ "uploaded $sum" = "$there" ] || { echo "$name of $of did not arrive as $former has it ($sum, there: $there): nothing is published" >&2; exit 1; }
    before_files+=("$work/before/$name")
  done < "$work/to-keep.txt"
  put_files "$public" "$before_version" false "${before_files[@]}"
  # Each is there whole, with the content that was checked.
  for file in "${before_files[@]}"; do
    name="$(basename "$file")"
    sum="sha256:$(sha256sum < "$file" | cut -d' ' -f1)"
    there="$(asset_there "$public" "$before_version" "$name")"
    [ "$there" = "uploaded $sum" ] || { echo "$public v$before_version $name is not there as it was put (there: ${there:-nothing}): nothing is published" >&2; exit 1; }
  done
fi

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
