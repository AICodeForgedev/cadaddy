#!/usr/bin/env bash
# Port an in-flight branch's guided.rs work onto the stage split (Q6833).
#
#   tools/split-guided/port_branch.sh <branch> <split-commit> [--pre <rev>] [--out <new-branch>]
#
# <split-commit> is the commit that split crates/engine/src/cmd/guided.rs (or any commit after
# it whose history has it); --pre is the unsplit `next` it was cut from (default: its first
# parent). The branch is first merged with that pre-split commit, so its guided.rs holds both
# sides; that guided.rs is then cut by the split's own tool and layout (new functions go beside
# the item before them, new tests to the stage they call most), and the result is merged with
# the split commit, keeping the ported files. Nothing is pushed: the result is a local branch
# (<branch>-split by default) for the owner to check, build and push.
#
# The branch's own changes are checked by tools/split-guided/verify_split.py against the
# branch-merged-with-pre commit: every item of its guided.rs must reach the split files intact.
set -euo pipefail

usage() { sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }
[ $# -ge 2 ] || usage
branch=$1 split=$2; shift 2
pre="" out=""
while [ $# -gt 0 ]; do
  case $1 in
    --pre) pre=$2; shift 2 ;;
    --out) out=$2; shift 2 ;;
    *) usage ;;
  esac
done
G=crates/engine/src/cmd/guided.rs
D=crates/engine/src/cmd/guided
TOOL=tools/split-guided
repo=$(git rev-parse --show-toplevel)
split=$(git -C "$repo" rev-parse --verify "$split^{commit}")
# The split commit is the one whose parent still has the long guided.rs.
if [ -z "$pre" ]; then
  s=$split
  while git -C "$repo" cat-file -e "$s^1:$D/questions.rs" 2>/dev/null; do s=$(git -C "$repo" rev-parse "$s^1"); done
  pre=$(git -C "$repo" rev-parse "$s^1")
  split=$s
fi
pre=$(git -C "$repo" rev-parse --verify "$pre^{commit}")
if git -C "$repo" cat-file -e "$pre:$D/questions.rs" 2>/dev/null; then
  echo "port_branch: $pre is already split; pass --pre <the unsplit next>" >&2; exit 1
fi
tip=$(git -C "$repo" rev-parse --verify "$branch^{commit}")
name=${branch##*/}
out=${out:-$name-split}
if git -C "$repo" cat-file -e "$tip:$D/questions.rs" 2>/dev/null; then
  echo "port_branch: $branch already has the split guided files; merge next as usual" >&2; exit 1
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/port-guided.XXXXXX")
wt=$work/wt
tool=$work/tool
cleanup() { git -C "$repo" worktree remove --force "$wt" >/dev/null 2>&1 || true; rm -rf "$work"; }
trap cleanup EXIT
mkdir -p "$tool"
# The split's own tool and layout, whatever this checkout holds.
for f in rustitems.py split_guided.py verify_split.py layout.tsv; do
  git -C "$repo" show "$split:$TOOL/$f" > "$tool/$f"
done
git -C "$repo" worktree add -q --detach "$wt" "$tip"
cd "$wt"
gitc() { git -c user.name="${GIT_AUTHOR_NAME:-AICodeForge}" -c user.email="${GIT_AUTHOR_EMAIL:-feedback@aicodeforge.dev}" "$@"; }

# 1. The branch up to the pre-split next.
if ! git merge-base --is-ancestor "$pre" HEAD; then
  if ! gitc merge -q --no-edit "$pre" >/dev/null; then
    echo "port_branch: $branch does not merge cleanly with the pre-split next $pre:" >&2
    git diff --name-only --diff-filter=U >&2
    echo "merge $pre into it by hand first, then run this again" >&2
    exit 1
  fi
fi
merged=$(git rev-parse HEAD)
if git diff --quiet "$pre" "$merged" -- "$G"; then
  echo "port_branch: $branch changes nothing in guided.rs; a plain merge of the split is enough"
fi

# 2. Its guided.rs cut by the split's layout.
python3 -I "$tool/split_guided.py" --root "$wt" --layout "$tool/layout.tsv" | grep -v '^ ' || true
python3 -I "$tool/verify_split.py" --root "$wt" --base "$merged"
git add -A "$G" "$D"
gitc commit -q -m "Port $name's guided.rs onto the stage split (tools/split-guided/port_branch.sh)"
ported=$(git rev-parse HEAD)

# 3. Merge the split; guided.rs and guided/ are the ported ones (they hold both sides).
if ! gitc merge -q --no-commit --no-ff "$split" >/dev/null 2>&1; then :; fi
git checkout "$ported" -- "$G" "$D"
for f in $(git ls-files "$D"); do
  git cat-file -e "$ported:$f" 2>/dev/null || git rm -q -f "$f"
done
git add -A "$G" "$D"
left=$(git diff --name-only --diff-filter=U)
if [ -n "$left" ]; then
  echo "port_branch: conflicts outside guided.rs, resolve them in a merge of $split by hand:" >&2
  echo "$left" >&2
  git merge --abort || true
  exit 1
fi
gitc commit -q --no-edit -m "Merge the guided.rs stage split into $name"
result=$(git rev-parse HEAD)
git -C "$repo" branch -f "$out" "$result"
echo "port_branch: $out = $result ($branch + $pre + the split $split)"
echo "check:  git diff $split $out --stat   (the branch's own changes, now in the stage files)"
