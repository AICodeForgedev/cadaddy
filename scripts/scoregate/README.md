# Merge-batch score gate

Rule: **next never moves on a batch that lowers a measured number without a stated reason.**

The merger's tests say whether a batch compiles and keeps its unit tests. They don't say whether the job still builds
the building as well as it did. The score gate measures that before next moves. It builds the batch's release CLI, runs
a fresh job on the reference building and scores it against the frozen reference model with the scoreboard
(`scripts/scoreboard/score.py`; there is no second scorer). It also runs the small real print sets. Every number is
compared with the last accepted batch's row. On a drop the gate bisects over the batch's branches, names the branch
that dropped it, writes that branch's drop note and rework ticket, and stops. Every other branch can then land.

## Files

| file | what |
|---|---|
| `scoregate.sh` | build, row, gate, start (the driver; bash 4+, Linux) |
| `sg.py` | rows, compare, branch boundaries, bisect step, declared drops, scoreboard, notes (standard library only) |
| `gate.json` | the limits and the small-set numbers, as data |
| `kit/` | the scoring kit's dump helpers (`dump.py`, `treecounts.py`, `jsonl.py`) and the dump sets the scorer's kinds read |
| `test_sg.py` | synthetic tests: `python3 -I -m unittest discover -s scripts/scoregate -p 'test_*.py'` |

## What is measured

- **Reference building**: `hotel/<trade>/<measure>/<pct|found_pct>`. The measures are count, position, length_ft and
  area_sf, as the scoreboard defines them (pct = matched / (reference + extra), found_pct = matched / reference). A drop
  of **more than 2 points** holds the batch. A measure the reference has none of is not a number.
- **Small sets** (`sets/<set>/<metric>`): walls, rooms, doors, windows, devices, luminaires,
  electrical equipment (panels, but also site poles and pull boxes), circuits (breakers) and MEP runs come from
  `bim.tree`. Devices placed and not placed come from the job log, and MEP runs left out from the job
  report. **More than 10 % worse** holds the batch. Counts under 10 are compared by absolute change (more than 2). The
  raw "not placed" and "left out" counts are recorded but never hold the batch: they rise when the job reads more (40
  more devices found, 40 more placed, 15 more it can't place). The gate holds on their **share** of everything read
  instead, when it rises **more than 5 points**.
- A number that was in the accepted row and is missing now holds the batch (a check that crashed, a trade that
  vanished). A new number is reported and never holds.

## Run it

```
scoregate.sh row  REPO COMMIT [hotel|set:<name>|all]   # one build's row -> runs/<sha>/row.json
scoregate.sh gate BATCH REPO BASE HEAD BRANCH...       # exit 0 PASS, 2 HOLD, 3 error; gates/<batch>/VERDICT
scoregate.sh start BATCH REPO BASE HEAD BRANCH...      # the same, detached with setsid; poll gates/<batch>/VERDICT
```

`REPO` holds the commits: the merger's clone for a batch that hasn't landed yet, or the hub for landed ones. The
branches are listed in the order the batch applied them. The gate maps each first-parent commit between BASE and HEAD
to its branch: a `cherry-pick -x` source commit, or a merge's second parent or subject. Batch fixes (fmt, clippy, test
expectations) belong to no branch and stay where they are. The last branch's state is HEAD.

### The gate

1. Read the last `accepted`/`baseline` row of `SCOREBOARD.tsv`. If none exists, or its commit isn't BASE (next moved
   without the gate), score BASE first and record it as `baseline`.
2. Score HEAD and compare. If no number is past its limit, append the row as `accepted`: **PASS**.
3. Otherwise bisect the batch over the states after each branch, rebuilding and rerunning only the checks whose numbers
   dropped (the reference job, the set). A state that doesn't build is skipped, and the branches it would have told
   apart are listed as suspects.
4. If the first dropping branch's DONE.md declares every number it dropped (form below), the gate lets it through. The
   bisect then continues for any other numbers that dropped.
5. Otherwise **HOLD `<branch>` `<state>`**: write `~/finished/<branch>/MERGE-BLOCKED.md` (the numbers and the commit)
   and a rework ticket `~/audit/rework/<Q>-<branch>-scoregate.md`, which the rework sync turns into a FIX-REWORK line.
   Then append the row as `held`. The merger drops the branch as for a test failure, rebuilds the batch and runs the
   gate again. Rows are cached per commit, so only the new head is scored.

### Stating an expected drop (in the branch's DONE.md)

```
EXPECTED DROP: hotel/Plumbing/count/*, sets/*/mep_runs -- doubled pipe runs removed; the extras were wrong
```

Metric names are the row's names, and `*` globs are allowed. The reason goes after ` -- `, an em dash or `because`. A
line without a reason doesn't count.

## Settings (environment)

| variable | default | |
|---|---|---|
| `SG_HOME` | the script's folder | state: `bin/` (last 8 CLIs), `runs/<sha>/`, `wt/`, `gates/`, `logs/` |
| `SCOREGATE_TARGET` | `$SG_HOME/merge-batch-target` | cargo target. The name contains `merge-batch`, so a detached gate build is classed as the merger's by a target-name cargo gate. A builder's run sets a target without it |
| `SCOREGATE_BOARD` | `~/merger/SCOREBOARD.tsv` | the scoreboard (date, batch, commit, status, note, every number) |
| `SCOREGATE_DRY` | `0` | `1`: board, VERDICT, notes and tickets only under `$SG_HOME/dryrun/` |
| `SCOREGATE_REFS` | `$SG_HOME/refs` | frozen reference (`score.py freeze`; replace only with `score.py adopt`) |
| `SCOREGATE_SCORER` | `$SG_HOME/scoreboard/score.py` | the pinned scorer copy (a batch can't change the scorer that judges it) |
| `SCOREGATE_LOCAL` | `$SG_HOME/local` | `hotel.cmds` (the reference job's commands with absolute paths) and `sets.tsv` (name, job folder, drawings, specs). Private: job data stays on the machine, never in the repo |
| `SCOREGATE_RUNJOB` | `~/testprints/run-job.sh` | the small-set runner |
| `SCOREGATE_JOBS` | `6` | cargo build jobs |

The driver doesn't start a CLI job while a merger cargo is running (it waits up to 3 h). It also runs one reference job
at a time (`~/hotel-run.lock`).

## Switching it on (the coordinator)

The gate doesn't change the merger by itself. One step in the merger's batch procedure turns it on, after the batch's
clippy and tests pass and before next moves:

```
scoregate.sh gate <batch> ~/ourcad <base: the hub/next the batch started from> <batch head> <branches in pick order>
#   exit 0 PASS: move next.  exit 2 HOLD <branch> <state>: drop <branch> as for a test failure (its MERGE-BLOCKED.md and
#   rework ticket are already written), rebuild the batch without it, run the gate again.  exit 3: error, look at gates/<batch>/.
```

Or run `scoregate.sh start ...` and wait for `gates/<batch>/VERDICT`, so the merger's session can watch it detached.

## Cost

A row is one release build (about 12-25 min, incremental), one reference job (about 30-35 min) and the small sets
(about 1.5-8 min each). A held batch adds about log2(branches) rows, with only the dropping checks rerun.
