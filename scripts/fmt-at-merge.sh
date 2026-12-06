#!/usr/bin/env bash
# Redoes the rustfmt adoption on the main of the day, just before it merges.
#
# The formatting commit touches nearly every Rust file, so it is never
# merged or rebased by hand: any change main gained since would conflict
# with it line by line. Instead the branch is rebuilt on the current main:
#
#   1. the branch is reset to main, keeping its old tip as <branch>-before-refmt;
#   2. the rustfmt.toml commit is cherry-picked;
#   3. cargo fmt --all is run (again until it changes nothing more) and
#      committed as one commit, with the old formatting commit's message;
#   4. every commit that followed the old formatting commit (the scan fixes,
#      CI's check, .git-blame-ignore-revs, this script) is cherry-picked,
#      and .git-blame-ignore-revs is rewritten to name the new formatting
#      commit in place of the old one;
#   5. cargo fmt --all --check must pass.
#
# Usage, from a checkout of the repository with a clean working tree:
#   scripts/fmt-at-merge.sh [branch] [base]
# branch defaults to style/rustfmt, base to origin/main. CARGO may name a
# command to run cargo through, for a machine that builds elsewhere.
#
# A cherry-pick that conflicts (main changed a test the scan fixes touch)
# stops the script: resolve it, `git cherry-pick --continue`, and run the
# rest by hand from step 4. Afterwards, run the whole suite and compare
# again what the tests that read the Rust source find: a scan main added
# since may need the same care.
#
# The script will not start while <branch>-before-refmt exists, nor on a
# branch with nothing after its formatting commit (one a stopped run left
# half rebuilt): run again, it would otherwise keep that half-built branch
# in place of the only copy of the old one. To start over after a stopped
# run: git cherry-pick --abort; git checkout -B <branch> <branch>-before-refmt;
# git branch -D <branch>-before-refmt.
#
# Merge the rebuilt branch with a merge commit, not "Squash and merge" or
# "Rebase and merge": those put a different commit on main, and git blame
# silently ignores a hash in .git-blame-ignore-revs that it does not know.
set -euo pipefail

branch=${1:-style/rustfmt}
base=${2:-origin/main}
read -r -a cargo <<< "${CARGO:-cargo}"

toml_subject="Add rustfmt.toml with rustfmt's defaults"
fmt_subject="Format the Rust code with rustfmt's defaults"

die() { echo "fmt-at-merge: $*" >&2; exit 1; }

cd "$(git rev-parse --show-toplevel)"
[ -z "$(git status --porcelain --untracked-files=no)" ] || die "the working tree has changes; commit or set them aside first"

remote=${base%%/*}
if git remote | grep -qx "$remote"; then git fetch -q "$remote"; fi
git rev-parse -q --verify "$branch^{commit}" >/dev/null || die "no branch $branch"
git rev-parse -q --verify "$base^{commit}" >/dev/null || die "no base $base"

# The branch's own commits, found by their subjects.
find_commit() {
  git log --format=%H --fixed-strings --grep="$1" "$base..$branch" | while read -r c; do
    if [ "$(git log -1 --format=%s "$c")" = "$1" ]; then echo "$c"; fi
  done | tail -1
}
old_toml=$(find_commit "$toml_subject")
old_fmt=$(find_commit "$fmt_subject")
[ -n "$old_toml" ] || die "no commit \"$toml_subject\" on $branch"
[ -n "$old_fmt" ] || die "no commit \"$fmt_subject\" on $branch"
git merge-base --is-ancestor "$old_toml" "$old_fmt" || die "the rustfmt.toml commit must come before the formatting commit"
mapfile -t later < <(git rev-list --reverse "$old_fmt..$branch")

if git rev-parse -q --verify "refs/heads/$branch-before-refmt" >/dev/null; then
  die "$branch-before-refmt already exists: an earlier run kept $branch there. If that run stopped,
start over from it (git cherry-pick --abort; git checkout -B $branch $branch-before-refmt).
Then delete it (git branch -D $branch-before-refmt) and run this again."
fi
[ "${#later[@]}" -gt 0 ] || die "$branch has nothing after its formatting commit $old_fmt: a stopped run may have left it half rebuilt"

git branch "$branch-before-refmt" "$branch"
echo "fmt-at-merge: $branch was $(git rev-parse --short "$branch"), kept as $branch-before-refmt"

git checkout -q -B "$branch" "$base"
git cherry-pick "$old_toml" >/dev/null

# rustfmt is not always done in one pass: run it until nothing changes.
for pass in 1 2 3 4 5; do
  "${cargo[@]}" fmt --all
  if "${cargo[@]}" fmt --all --check >/dev/null 2>&1; then break; fi
  [ "$pass" -lt 5 ] || die "cargo fmt did not settle after 5 passes"
done
outside=$(git status --porcelain | grep -v '\.rs$' || true)
[ -z "$outside" ] || die "cargo fmt changed files other than Rust sources:
$outside"
! git status --porcelain | grep -q ' vendor/' || die "cargo fmt reached vendor/"
[ -n "$(git status --porcelain)" ] || die "cargo fmt changed nothing on $base"
git commit -q -a -F <(git log -1 --format=%B "$old_fmt")
new_fmt=$(git rev-parse HEAD)
echo "fmt-at-merge: formatting commit $new_fmt"

for c in "${later[@]}"; do
  git cherry-pick "$c" >/dev/null
  if git diff --name-only HEAD^ HEAD | grep -qx .git-blame-ignore-revs; then
    sed -i "s/$old_fmt/$new_fmt/" .git-blame-ignore-revs
    git add .git-blame-ignore-revs
    git commit -q --amend --no-edit
  fi
done

grep -qx "$new_fmt" .git-blame-ignore-revs || die ".git-blame-ignore-revs does not name $new_fmt"
# (The same commit again where nothing it is made from has changed.)
[ "$new_fmt" = "$old_fmt" ] || ! grep -q "$old_fmt" .git-blame-ignore-revs || die ".git-blame-ignore-revs still names $old_fmt"
"${cargo[@]}" fmt --all --check || die "cargo fmt --all --check fails after the cherry-picks"

echo "fmt-at-merge: $branch rebuilt on $(git rev-parse --short "$base"):"
git log --oneline "$base..$branch"
echo "fmt-at-merge: now run the whole suite, and check what the source-reading tests find."
echo "fmt-at-merge: merge it with a merge commit, not squash or rebase: .git-blame-ignore-revs names $(git rev-parse --short "$new_fmt"), which must reach main as it is."
