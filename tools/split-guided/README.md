# guided.rs stage split (Q6833)

`crates/engine/src/cmd/guided.rs` was one 60,476-line file that every job fix edited, so
almost every merge batch had a guided.rs conflict. It is now split by job stage into
`crates/engine/src/cmd/guided/*.rs`; `guided.rs` keeps the job driver (job state, the stage
loop, the `job.*` commands) and glob-imports the stage files back, so every `guided::name` path
still resolves. `cargo xtask source-size` keeps every file under `crates/engine/src/cmd` within
8,000 lines (today's other big files are allowed in `xtask/src/srcsize.rs`).

| file | what it holds |
|---|---|
| `split_guided.py` | the split: cuts the unsplit guided.rs by `layout.tsv` and writes the stage files |
| `layout.tsv` | which file each item goes to (`module <TAB> kind <TAB> name`) |
| `verify_split.py` | proves a split moved code only: same items, same tokens and comments |
| `port_branch.sh` | ports an in-flight branch's guided.rs changes onto the split |
| `rustitems.py` | the top-level item segmenter both use |
| `test_split.py` | self-tests on synthetic Rust text |

## What the split changes

Nothing in a function body. Per moved item only:

- visibility, one module down: private becomes `pub(super)` (visible in `guided`, as before),
  `pub(super)` becomes `pub(in crate::cmd)`; the same for struct fields and inherent methods;
- the inline test modules become files (`guided/tests.rs`, and its `#[test]` functions in
  `guided/tests/<stage>.rs`), dedented one level;
- `guided.rs` gains `mod`/`use self::<stage>::*` lines and one `use super::{...}` of the `cmd`
  modules the moved code names as `super::<module>` (so those paths reach what they did).

rustfmt then re-wraps lines (longer signatures, dedented tests); `verify_split.py` compares
tokens, so it ignores layout, trailing commas and the braces rustfmt drops round a one-line
closure body (it lists those items).

## Running it again on a newer next

On a checkout whose guided.rs is still the long one:

    python3 -I tools/split-guided/split_guided.py          # writes guided.rs + guided/
    python3 -I tools/split-guided/verify_split.py --base HEAD
    cargo xtask source-size

An item `layout.tsv` doesn't list (new since) goes to the file of the item before it; a new
test goes to the stage whose functions it calls most. They are printed as `new item -> ...`;
`--update-layout` appends them to `layout.tsv`. A file over 8,000 lines stops the split: move
items to another stage in `layout.tsv`. `--dry-run` prints the line counts only.

## Porting an open branch

A branch cut before the split still edits the long guided.rs. Port it, then merge next as usual:

    tools/split-guided/port_branch.sh s2hub/<branch> <split-commit>    # makes <branch>-split
    git diff <split-commit> <branch>-split --stat                        # the branch's own work

It merges the branch with the unsplit next the split was cut from (conflicts there are the
branch's own, resolve them first), cuts the result with the split's tool and layout, checks it
with `verify_split.py`, and merges the split commit, keeping the ported files. Nothing is pushed.
