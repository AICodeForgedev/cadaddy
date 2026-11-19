# The fresh-job scoreboard

The scoreboard measures how close a fresh automatic job's model is to a reference model of the
same building. `scripts/scoreboard/score.py` does the scoring, using the rules in
`scripts/scoreboard/kinds.json`. Both sides are dumps: JSON maps from handle to `{qk, bb, level,
layer, start, end, outline, props…}`. Coordinates are in inches. The tree counts are `bim.tree`
categories written as TSV rows: level, trade, category, count.

## Rule

A scoreboard number moves only when the build's output moves:

- **Frozen reference.** `score.py freeze` copies the reference dump and its tree counts into
  `REFS/<name>/` and makes the copies read-only. It records the model commit, the date and each
  file's sha256. The first reference frozen becomes `REFS/CURRENT`. `score` refuses to run on a
  reference whose files no longer hash as recorded. Every score names its reference.
- **New reference only by adoption.** `score.py adopt` freezes the new reference and scores the
  previous build against both the current and the new reference, printing the two rows side by
  side. It logs the step in `REFS/ADOPTIONS.jsonl` and only then switches `CURRENT`. `compare`
  refuses to put two scores made against different references in one row.
- **Runs by length, areas by area.** Length kinds (walls, raceway, pipe, duct, framing members)
  are sampled at fixed stations along their long axis (`sample_in`, on one global grid). A run
  scores the same whether it is drawn as one piece or many. Walls are compared on their base line,
  so a wall of a different height still matches. Area kinds (ceilings, floors, drywall, finishes)
  are compared by plan cells on one fixed grid (`area_cell_in`). A cell is inside the object's
  `outline` when the dump has one, and inside its bounding box otherwise. Point kinds are matched
  by their centre.
- **One-to-one, extras count.** Each reference sample, cell or object is claimed by at most one
  fresh sample, cell or object of the same kind, within the tolerance (`tolerance_in` plan and z),
  nearest first. Fresh length, area or objects with no reference partner are **extra**. Every
  measure reports reference, fresh, matched, missed and extra:
  - `pct` = matched / (reference + extra), so a doubled pipe halves its score;
  - `found_pct` = matched / reference.

  Counts per tree category use min(reference, fresh) as matched, and fresh above the reference as
  extra.
- Kinds are listed from the biggest loss (missed + extra) down.

## Commands

```
python3 -I scripts/scoreboard/score.py freeze --refs REFS --name NAME --model-sha SHA --date DATE --dump REF.json --tc REF.tsv
python3 -I scripts/scoreboard/score.py score  --refs REFS --dump FRESH.json --tc FRESH.tsv --out SCORE.json --label COMMIT
python3 -I scripts/scoreboard/score.py compare OLD-SCORE.json NEW-SCORE.json
python3 -I scripts/scoreboard/score.py adopt  --refs REFS --name NEW --model-sha SHA --date DATE --dump NEW.json --tc NEW.tsv \
                                              --previous-dump LAST-FRESH.json --previous-tc LAST-FRESH.tsv --previous-label COMMIT
python3 -I scripts/scoreboard/score.py table  --expected EXPECTED.tsv --dump FRESH.json [--tc FRESH.tsv] --out TABLE.json
python3 -I scripts/scoreboard/score.py beside OLD-KIT-SCORE.json SCORE.json
```

`score` also takes `--shift DX,DY` and `--levelshift LS.json` (per level, fresh minus reference),
which move the fresh dump onto the reference.

`table` scores a model against a plain table of expected counts and quantities, for a set that has
no reference model. The table is TSV with a header row containing `level` and `kind`, and
optionally `count` and `quantity`:

- `level` `*` means every level.
- `quantity` is in ft for length kinds and in sf for area kinds.
- A `kind` of `tree:<Trade>/<Category>` reads the tree counts.

`beside` prints the old kit scorer's trade percentages beside a new score.

Tests (synthetic dumps only):
`python3 -I -m unittest discover -s scripts/scoreboard -p 'test_*.py'`.
