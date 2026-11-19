#!/usr/bin/env bash
# Merge-batch score gate (Q6832): score a merge batch before it moves next; hold and bisect a drop.
#
#   scoregate.sh build REPO COMMIT                 release cadaddy-cli of COMMIT -> $SG_HOME/bin/cli-<sha>
#   scoregate.sh row   REPO COMMIT [CHECK...]      build + run the checks (hotel, set:<name>, all) -> runs/<sha>/row.json
#   scoregate.sh gate  BATCH REPO BASE HEAD BRANCH...   score HEAD against the last accepted row; on a drop bisect the
#                                                  branches, name the one to drop. Exit 0 PASS, 2 HOLD, 3 error.
#   scoregate.sh start BATCH REPO BASE HEAD BRANCH...   the same, detached (setsid) to gates/<batch>/gate.log;
#                                                  wait for gates/<batch>/VERDICT
#
# REPO is the git repo holding the commits (the merger's ~/ourcad for a batch, ~/hub/ourcad.git for landed commits).
# Settings (environment; defaults in brackets):
#   SG_HOME [this folder]  state: bin/, runs/, wt/, gates/, refs/, local/
#   SCOREGATE_TARGET [$SG_HOME/merge-batch-target]  cargo target. The name holds "merge-batch" so S2's cargo gate classes
#                  a detached gate build as the merger's; a builder's dry run sets a target without it (then it waits).
#   SCOREGATE_BOARD [~/merger/SCOREBOARD.tsv]   SCOREGATE_DRY=1 -> $SG_HOME/dryrun/SCOREBOARD.tsv and no notes outside dryrun/
#   SCOREGATE_REFS [$SG_HOME/refs] frozen reference (scripts/scoreboard/score.py freeze)
#   SCOREGATE_SCORER [$SG_HOME/scoreboard/score.py] pinned scorer copy
#   SCOREGATE_LOCAL [$SG_HOME/local]  hotel.cmds (the hotel job, absolute paths) and sets.tsv (name, folder, drawings, specs)
#   SCOREGATE_RUNJOB [~/testprints/run-job.sh]  SCOREGATE_QUEUE [~/cadwork/tasks/QUEUE-0.7.7.md]
set -u
[ -d "$HOME/.cargo/bin" ] && PATH=$HOME/.cargo/bin:$PATH
SELF=$(cd "$(dirname "$0")" && pwd)/$(basename "$0"); HERE=$(dirname "$SELF")
SG_HOME=${SG_HOME:-$HERE}
TARGET=${SCOREGATE_TARGET:-$SG_HOME/merge-batch-target}
REFS=${SCOREGATE_REFS:-$SG_HOME/refs}
SCORER=${SCOREGATE_SCORER:-$SG_HOME/scoreboard/score.py}
LOCAL=${SCOREGATE_LOCAL:-$SG_HOME/local}
RUNJOB=${SCOREGATE_RUNJOB:-$HOME/testprints/run-job.sh}
QUEUE=${SCOREGATE_QUEUE:-$HOME/cadwork/tasks/QUEUE-0.7.7.md}
DRY=${SCOREGATE_DRY:-0}
if [ "$DRY" = 1 ]; then BOARD=${SCOREGATE_BOARD:-$SG_HOME/dryrun/SCOREBOARD.tsv}; else BOARD=${SCOREGATE_BOARD:-$HOME/merger/SCOREBOARD.tsv}; fi
GATEDIR=$SG_HOME/gates; [ "$DRY" = 1 ] && GATEDIR=$SG_HOME/dryrun
SG="python3 -I $HERE/sg.py"
mkdir -p "$SG_HOME"/{bin,runs,wt,logs} "$GATEDIR" "$(dirname "$BOARD")"
log() { echo "$(date -u +%FT%TZ) $*" | tee -a "$SG_HOME/logs/scoregate.log" >&2; }

# Do not start a CLI job while a merger cargo runs (S2 rule; the job's memory has killed merge tests). Cap 3 h.
quiet() {
  local w=0 busy f
  while [ $w -lt 360 ]; do
    busy=0
    for f in "$HOME"/cadwork/gate/merge-cargo.*; do [ -e "$f" ] || continue; kill -0 "${f##*.}" 2>/dev/null && busy=1; done
    [ $busy = 0 ] && return 0
    [ $w = 0 ] && log "waiting: a merger cargo is running"
    sleep 30; w=$((w+1))
  done
  log "merger cargo still running after 3 h; going on"
}

# Portable pieces (Linux has timeout and flock; a Mac may have neither).
with_timeout() { local t=$1; shift; if command -v timeout >/dev/null; then timeout "$t" "$@"; else perl -e 'alarm shift; exec @ARGV' "$t" "$@"; fi; }
lock9() { if command -v flock >/dev/null; then flock 9; fi; }   # one reference job at a time (fd 9 = the lock file)

sha_of() { git -C "$1" rev-parse --verify -q "$2^{commit}"; }

build() {  # REPO COMMIT -> path of the CLI
  local repo=$1 c; c=$(sha_of "$1" "$2") || { log "build: no commit $2 in $repo"; return 1; }
  local bin=$SG_HOME/bin/cli-$c
  [ -x "$bin" ] && { echo "$bin"; return 0; }
  local wt=$SG_HOME/wt/$(printf %s "$repo" | cksum | cut -d' ' -f1)
  if [ ! -e "$wt/.git" ]; then rm -rf "$wt"; git -C "$repo" worktree add -f --detach "$wt" "$c" >&2 || return 1; fi
  git -C "$wt" checkout -q -f --detach "$c" >&2 || return 1
  log "build $c (target $TARGET)"
  local s=$(date +%s)
  ( cd "$wt" && CARGO_TARGET_DIR=$TARGET CARGO_BUILD_JOBS=${SCOREGATE_JOBS:-6} CARGO_INCREMENTAL=0 nice -n 15 \
      cargo build --release --bin cadaddy-cli ) > "$SG_HOME/logs/build-$c.log" 2>&1 \
    || { log "BUILD FAILED $c (logs/build-$c.log)"; return 1; }
  cp "$TARGET/release/cadaddy-cli" "$bin.tmp" && mv -f "$bin.tmp" "$bin"
  log "built $c in $(( $(date +%s)-s )) s"
  ls -1t "$SG_HOME"/bin/cli-* 2>/dev/null | tail -n +9 | while read -r old; do rm -f "$old"; done   # keep the last 8 CLIs
  echo "$bin"
}

hotel() {  # CLI SHA: fresh hotel job, tree counts, dump, score against the frozen reference
  local cli=$1 c=$2 d=$SG_HOME/runs/$2/hotel
  [ -s "$d/score.json" ] && return 0
  [ -s "$LOCAL/hotel.cmds" ] || { log "hotel: $LOCAL/hotel.cmds missing"; return 1; }
  mkdir -p "$d"; cp "$LOCAL/hotel.cmds" "$d/job.cmds"
  quiet
  log "hotel job $c"
  local s=$(date +%s) rc
  ( cd "$d" || exit 1; exec 9>"$HOME/hotel-run.lock"; lock9
    with_timeout 5400 nice -n 10 "$cli" run --cmd-file job.cmds --save job.cdy > job.out 2>&1 ); rc=$?
  echo "rc=$rc $(( $(date +%s)-s ))s" >> "$d/job.out"
  [ -s "$d/job.cdy" ] || { log "hotel job $c failed rc=$rc"; return 1; }
  ( cd "$d" && "$cli" run job.cdy --cmd "bim.tree {}" 2>&1 | grep "^{" > tree.out
    python3 -I "$HERE/kit/treecounts.py" tree.out > tc.tsv
    CLI=$cli python3 -I "$HERE/kit/dump.py" job.cdy fresh.json $(cat "$HERE/kit/dumpsets.txt") > dump.log 2>&1
    python3 -I "$SCORER" score --refs "$REFS" --dump fresh.json --tc tc.tsv --out score.json.tmp --label "$c" > score.txt 2>&1 \
      && mv -f score.json.tmp score.json ) || true
  rm -f "$d"/fresh.json.tmp.* 2>/dev/null
  [ -s "$d/score.json" ] || { log "hotel score $c failed (runs/$c/hotel/score.txt)"; return 1; }
  log "hotel $c: $(grep -m1 rc= "$d/job.out") | $(grep -m1 Electrical "$d/score.txt")"
}

oneset() {  # CLI SHA NAME
  local cli=$1 c=$2 name=$3 d=$SG_HOME/runs/$2/sets/$3 line folder pdf spec
  [ -s "$d/tree.json" ] && return 0
  line=$(awk -F'\t' -v n="$name" '$1==n' "$LOCAL/sets.tsv" | head -1)
  [ -n "$line" ] || { log "set $name not in sets.tsv"; return 1; }
  IFS=$'\t' read -r _ folder pdf spec <<< "$line"
  quiet
  "$RUNJOB" "$cli" "$folder" "$d" "$pdf" ${spec:+"$spec"} >> "$SG_HOME/logs/sets-$c.log" 2>&1
  [ -s "$d/model.cdy" ] && with_timeout 600 "$cli" run "$d/model.cdy" --cmd "bim.tree {}" 2>/dev/null | grep "^{" > "$d/tree.json.tmp" \
    && mv -f "$d/tree.json.tmp" "$d/tree.json"
  rm -f "$d/ckpt.cdy" "$d"/ckpt-* 2>/dev/null   # keep model, logs and takeoff; checkpoints are large
  [ -s "$d/tree.json" ] || { log "set $name on $c gave no model"; return 1; }
}

allsets() { awk -F'\t' '!/^#/ && NF>=3 {print $1}' "$LOCAL/sets.tsv"; }

row() {  # REPO COMMIT [CHECK...]  (CHECK: all | hotel | set:<name>)
  local repo=$1 c cli; c=$(sha_of "$1" "$2") || { log "row: no commit $2"; return 1; }; shift 2
  local checks=("$@"); [ ${#checks[@]} = 0 ] && checks=(all)
  if [ -n "${SCOREGATE_FAKE_ROW:-}" ]; then  # tests: a script writes the row of a commit (non-zero = does not build)
    mkdir -p "$SG_HOME/runs/$c"; "$SCOREGATE_FAKE_ROW" "$c" "$SG_HOME/runs/$c/row.json" "${checks[@]}" || return 1
    echo "$SG_HOME/runs/$c/row.json"; return 0
  fi
  local want=() k todo=0
  for k in "${checks[@]}"; do
    case $k in all) want+=(hotel); for n in $(allsets); do want+=("set:$n"); done;; *) want+=("$k");; esac
  done
  for k in "${want[@]}"; do  # every check already scored for this commit: no build, no run
    case $k in hotel) [ -s "$SG_HOME/runs/$c/hotel/score.json" ] || todo=1;; set:*) [ -s "$SG_HOME/runs/$c/sets/${k#set:}/tree.json" ] || todo=1;; esac
  done
  if [ $todo = 1 ]; then
    cli=$(build "$repo" "$c") || return 1
    for k in "${want[@]}"; do
      case $k in hotel) hotel "$cli" "$c";; set:*) oneset "$cli" "$c" "${k#set:}";; esac
    done
  fi
  local args=() d=$SG_HOME/runs/$c
  [ -s "$d/hotel/score.json" ] && args+=(--hotel "$d/hotel/score.json")
  for k in "$d"/sets/*/; do [ -d "$k" ] && args+=(--set "$(basename "$k")" "$k"); done
  $SG row --out "$d/row.json" "${args[@]}" >&2
  echo "$d/row.json"
}

checks_for() {  # held-metric list file -> the checks that measure them
  awk -F/ '$1=="hotel"{h=1} $1=="sets"{s[$2]=1} END{if(h)print "hotel"; for(k in s)print "set:" k}' "$1"
}

qid_of() { sed -nE "s/^## (Q[0-9]+)\..*branch \`$1\`.*/\1/p" "$QUEUE" 2>/dev/null | head -1; }

gate() {
  local batch=$1 repo=$2 base head; base=$(sha_of "$2" "$3") || { log "gate: no base $3"; return 3; }
  head=$(sha_of "$2" "$4") || { log "gate: no head $4"; return 3; }; shift 4
  local branches=("$@") out=$GATEDIR/$batch; mkdir -p "$out"; rm -f "$out/VERDICT"
  verdict() { echo "$*" > "$out/VERDICT"; log "$batch VERDICT $*"; }
  log "$batch gate: base $base head $head branches ${branches[*]}"
  local last r
  last=$($SG last "$BOARD" --out "$out/last.json") || last=""
  if [ "$last" != "$base" ]; then
    r=$(row "$repo" "$base" all) || { verdict "ERROR base row"; return 3; }
    local note="first row"; [ -n "$last" ] && note="next moved outside the gate since $last"
    $SG append "$BOARD" --batch "$batch-base" --commit "$base" --status baseline --row "$r" --note "$note"
    cp "$r" "$out/last.json"; last=$base
  fi
  r=$(row "$repo" "$head" all) || { verdict "ERROR head row"; return 3; }
  $SG compare "$out/last.json" "$r" --json "$out/compare.json" > "$out/compare.txt"; local rc=$?
  cat "$out/compare.txt" >&2
  if [ $rc = 0 ]; then
    $SG append "$BOARD" --batch "$batch" --commit "$head" --status accepted --row "$r"
    verdict "PASS $head"; return 0
  fi
  python3 -c "import json,sys; [print(h[0]) for h in json.load(open(sys.argv[1]))['held']]" "$out/compare.json" > "$out/held.txt"
  $SG bounds "$repo" "$base" "$head" "${branches[@]}" > "$out/bounds.tsv" 2> "$out/bounds.err"
  mapfile -t B < <(cut -f1 "$out/bounds.tsv"); mapfile -t C < <(cut -f2 "$out/bounds.tsv")
  local n=${#B[@]}
  [ "$n" = 0 ] && { verdict "HOLD unknown (no branch of the batch found between base and head)"; return 2; }
  cp "$out/held.txt" "$out/remaining.txt"
  local good=-1 lets="" i skipped
  while [ -s "$out/remaining.txt" ]; do
    local bad=$((n-1)); skipped=()
    while :; do
      i=$($SG probe "$n" "$good" "$bad" --skipped "${skipped[@]}")
      [ "$i" = done ] && break
      log "$batch bisect: try state $i (after ${B[$i]}, ${C[$i]}) good=$good bad=$bad"
      local pr; pr=$(row "$repo" "${C[$i]}" $(checks_for "$out/remaining.txt")) || { skipped+=("$i"); continue; }
      if $SG compare "$out/last.json" "$pr" --only $(cat "$out/remaining.txt") > "$out/probe-$i.txt"; then good=$i; else bad=$i; fi
    done
    local culprit=${B[$bad]} at=${C[$bad]}
    $SG compare "$out/last.json" "$SG_HOME/runs/$at/row.json" --only $(cat "$out/remaining.txt") --json "$out/culprit.json" > "$out/culprit.txt"
    python3 -c "import json,sys; [print(h[0]) for h in json.load(open(sys.argv[1]))['held']]" "$out/culprit.json" > "$out/culprit-held.txt"
    [ -s "$out/culprit-held.txt" ] || { verdict "HOLD ${culprit} (bisect ended without a held number at its state; see $out)"; return 2; }
    local susp=""; [ $((bad-good)) -gt 1 ] && susp=" (states $((good+1))..$((bad-1)) did not build: ${B[*]:$((good+1)):$((bad-good-1))} also suspect)"
    if $SG declared "$HOME/finished/$culprit/DONE.md" $(cat "$out/culprit-held.txt") > "$out/declared-$culprit.txt"; then
      lets="$lets $culprit"
      log "$batch: $culprit declares its drop ($(tr '\n' ' ' < "$out/culprit-held.txt")): let through"
      grep -vxF -f "$out/culprit-held.txt" "$out/remaining.txt" > "$out/remaining.new"; mv -f "$out/remaining.new" "$out/remaining.txt"
      good=$bad; [ $good -ge $((n-1)) ] && break
      continue
    fi
    # HOLD: name the branch, write its note and rework ticket (dry run: only under dryrun/)
    local qid; qid=$(qid_of "$culprit")
    local nd=$HOME/finished/$culprit tk=$HOME/audit/rework/${qid:-Q0000}-$culprit-scoregate.md
    [ "$DRY" = 1 ] && { nd=$out; tk=$out/rework-$culprit.md; }
    mkdir -p "$nd" "$(dirname "$tk")"
    $SG held --branch "$culprit" --batch "$batch" --base "$base" --head "$head" --probe "$at" --qid "$qid" \
      --compare-json "$out/culprit.json" --note-out "$nd/MERGE-BLOCKED.md" --ticket-out "$tk.tmp" && mv -f "$tk.tmp" "$tk"
    $SG append "$BOARD" --batch "$batch" --commit "$head" --status held --row "$r" --note "held: $culprit at $at$susp"
    verdict "HOLD $culprit $at$susp"; return 2
  done
  $SG append "$BOARD" --batch "$batch" --commit "$head" --status accepted --row "$r" --note "declared drops:$lets"
  verdict "PASS $head (declared drops:$lets)"; return 0
}

cmd=${1:-}; shift || true
case $cmd in
  build) build "$@";;
  row) row "$@";;
  gate) gate "$@";;
  start) b=$1; mkdir -p "$GATEDIR/$b"; rm -f "$GATEDIR/$b/VERDICT"
         setsid nohup "$SELF" gate "$@" > "$GATEDIR/$b/gate.log" 2>&1 < /dev/null &
         echo "started $b (pid $!): wait for $GATEDIR/$b/VERDICT";;
  *) sed -n '2,22p' "$SELF"; exit 1;;
esac
