# Splitting `cadaddy-engine` into several crates — plan (Q6213 `enginesplit`)

Status: **plan only, waiting on three design decisions** (below, "Decisions needed"). No code has
moved. Measured on the branch base (buildstages on top of next 934f02f41).

## Why

`cadaddy-engine` is one crate. Every builder, gate and merge rebuilds all of it for a change in
any file, and one rustc of it is the largest single memory user of a build (several GB). The goal
is a set of crates where a change rebuilds only its own crate and those above it, and no single
rustc holds more than about half of today's code.

## The dependency map (measured)

A source scan of `crates/engine/src` at "unit" granularity: a unit is a top-level module of the
crate (`select`, `snap`, `lisp`, …) or a child of `cmd` (`cmd::guided`, `cmd::validate`, …);
`lib.rs` is `ROOT` and `cmd/mod.rs` (the command framework and the registry) is `CMD`. An edge is
any `crate::` / `super::` / `self::` path (use trees included), a bare `child::` path in `lib.rs`
or `cmd/mod.rs`, or a bare sibling path after a glob import of the parent. Test files and
`#[cfg(test)]` modules are counted separately.

- 415 units, 647,848 lines of non-test code (683k with the in-crate tests).
- 2,909 unit-to-unit edges in non-test code.
- **One strongly connected component holds 271 units and 554,864 lines (86 %)**, `ROOT` and `CMD`
  included. With `ROOT` and `CMD` taken out of the graph it still holds **238 units and 535,076
  lines (83 %)**: the command modules call each other in circles, not only through the session
  and the registry.
- The other 162 components are single units above the knot (e.g. `arexport`, `rulemodel`,
  `sheetsout`, `pulllist`, `sequence`): reachable only from the registry.

Typical circles (shortest paths, `ROOT`/`CMD` removed):

- 2D → BIM → 2D: `cmd::draw` → `cmd::curves` → `select` (picking skips generated model objects:
  `wallgen::made_as`) → `cmd::wallgen` → `cmd::guided` → `cmd::modify` (`explode_kind`) →
  `cmd::draw2` → `cmd::draw`.
- 2D → MEP → estimate → job → 2D: `cmd::modify` (`circuitlinks::after_copy`) → `cmd::breakers`
  → `cmd::conduitroute` → `cmd::estimate` → `cmd::bspec` → `cmd::guided` → `cmd::modify`.
- job ↔ validate: `cmd::guided` runs validate steps (`validate`, `validate_gear`,
  `validate_height`) as job stages, and `cmd::validate` reads job state from `cmd::guided` (9
  references).

### The three kinds of upward edge

1. **The session holds command-module state.** `Session` (in `lib.rs`) has fields typed by 39
   command units, e.g. `cmd::wallgen::WallGen` and `Behind`, `cmd::file::{CdySaved, KeptJob,
   KeptKey, DiskId, compare::Comparison}`, `cmd::framing::Cache`, `cmd::verify::IssuesCache`,
   `cmd::bimviews::ShownCache`, `cmd::revise3d::ModelRecords`, `cmd::project::ProjectState`,
   `cmd::buildrec::BuildRecord`, `cmd::ifcmodel::ViewState`, `cmd::actions::Actions`,
   `cmd::hatch::HatchPicks`, `cmd::clipboard::*`, `cmd::props::MatchProps`; and its methods call
   into them (`cmd::wallgen::update_model`, `cmd::layout::default_viewports`,
   `cmd::guided::request_cancel`, …).
2. **Low code calls high follow-ups.** Picking, copying, sheet storage, the sample drawing, LISP,
   sysvars, autosave and grips call into higher modules: `select` → `wallgen::made_as`,
   `modify` → `circuitlinks::after_copy`, `sheetstore` → `wallgen`/`buildrec`/`elemprops`/
   `overrides`, `sysvars` → `file`/`spell`/`names`, `autosave` → `file`, `snap` → `underlay`,
   `layer`/`blocks`/`settings`/`surfaces` → `ask`, `annotate` → `props`, `exchange` → `perceive`.
3. **The job and its readers are woven into the model code, both ways.** The job (`guided`) uses
   140 other units; 44 units use `guided` back (151 references: `inventory` 14, `bspec` 11,
   `sheetcheck` 11, `fashop` 10, `planscale` 9, `readers` 9, `validate` 9, …). The BIM model
   code uses the job's readers and sheet state (`bspec` alone is used by 61 model units; the
   print readers `printcond`, `printmep`, `spec_import`, `readers` by many more), and the job
   calls validate and estimate steps that themselves read the job's state.

## Proposed crates

All in layer 5 of `cargo xtask layers`, ordered with `INTRA_LAYER_ORDER` (earlier may be used by
later); `UI_MIN_LAYER` stays 6. Sizes are today's non-test lines of the units each would hold.

| crate | holds | units | lines |
|---|---|---|---|
| `cadaddy-engine-core` | `Session`, `CommandSpec` and the registry interface, prompts, selection, snaps, sysvars, undo, events, i18n, LISP/Rhai hosts, journal, the shared helpers (`cmd::helpers`, `curves`, `typed_ask`, `ask`, `options`, `names`, `spell`) | 58 | 40,567 |
| `cadaddy-engine-draft` | 2D and 3D drafting commands, file commands, layouts, views, tables, blocks, hatch, dimensions, plotting, IFC/BCF viewing | 104 | 125,389 |
| `cadaddy-engine-bim` | the BIM model and its properties: walls, MEP, trade atoms, framing, rooms, properties, overrides, building spec | 160 | 302,979 |
| `cadaddy-engine-job` | the guided job, print-set and sheet readers, schedules, sheet registration, spec import | 41 | 107,203 |
| `cadaddy-engine-estimate` | estimate, takeoff, BOM, pricing, value engineering, pull lists, 4D | 14 | 24,526 |
| `cadaddy-engine-validate` | validate, verify, review by impact | 26 | 47,184 |
| `cadaddy-engine` (facade) | re-exports the public API unchanged; builds the command list from every crate and installs the hooks | — | small |

Order: core < draft < bim < job < {estimate, validate} < engine. `cadaddy-engine-bim` is the
largest at 47 % of today's lines; it is the next one to split if its rustc is still over half
the memory (the MEP routing and the trade atoms are the natural second cut).

With this order the scan finds **214 upward unit edges (479 references)** that must be cut
(full list in the appendix):

| from → to | unit edges | references |
|---|---|---|
| core → draft | 32 | 57 |
| core → bim | 27 | 31 |
| core → job | 4 | 6 |
| core → validate | 2 | 2 |
| draft → bim | 29 | 48 |
| draft → job | 5 | 11 |
| draft → estimate | 2 | 8 |
| draft → validate | 1 | 1 |
| bim → job | 62 | 185 |
| bim → estimate | 14 | 52 |
| bim → validate | 23 | 51 |
| job → estimate | 4 | 7 |
| job → validate | 5 | 6 |
| estimate ↔ validate | 4 | 14 |

Many of these go away by placing a unit differently (e.g. `bspec` is model data and belongs in
bim, not job; `perceive` likewise). The rest need one of the three mechanisms in "Decisions
needed".

## What rebuilds when an area changes

| change in | today | with the split |
|---|---|---|
| a guided/BIM build stage | all of `cadaddy-engine` (648k lines) | `engine-job` (107k), then estimate, validate, the facade |
| a BIM model module | all of it | `engine-bim` (303k), then job, estimate, validate, facade |
| a 2D command | all of it | `engine-draft` (125k), then bim, job, estimate, validate, facade |
| estimate / takeoff | all of it | `engine-estimate` (25k) and the facade |
| validate | all of it | `engine-validate` (47k) and the facade |
| the session / core | all of it | everything |

A change low in the stack still rebuilds the crates above it, but each rustc is smaller and the
crates above build in parallel where they don't depend on each other (estimate and validate).
The touch-one-file targets of the task are met for estimate and validate and for a job stage; a
2D command or a model module still rebuilds most of the code, only in smaller pieces.

## Decisions needed (asked in the task's QUESTIONS.md)

1. **Session state owned by higher crates.** Either (a) move the plain state types the session
   holds into `engine-core` (they are data; their logic stays where it is), or (b) give `Session`
   a typed extension map (`TypeId` → `Box<dyn Any + Send>`) that each crate reads and writes
   through its own accessor, or (c) a mix: (a) for small data, (b) for caches. Recommended: (c).
2. **Follow-ups from low code to high code.** A table of function pointers in `engine-core`
   (`made_as`, `after_copy`, `request_cancel`, sheet-store notifications, …) that the facade
   fills once, at the same point it builds the command list, before any command runs.
   Recommended. The alternative, moving each follow-up's target down, drags most of the BIM code
   into core.
3. **The job ↔ validate/estimate circle.** Either (a) the job crate sits above validate and
   estimate and the job state they read moves down into `engine-bim` (recommended), or (b) the
   job runs its validate and estimate steps through the command registry (`s.execute(id, …)`)
   instead of direct calls, or (c) validate and estimate stay inside the job crate (fewer crates:
   core, draft, bim, job + facade still makes 4 plus the facade).

Each is a pure structure change (no logic, threshold, order or message changes), but each
changes how the code is written from then on, so it is the owner's call.

## Work order once decided

1. Command registry inverted: `engine-core` keeps `find_command` / `command_specs` reading a list
   the facade installs; the facade builds it in today's order (the order is part of behaviour:
   menu order, alias resolution).
2. Decisions 1 and 2 applied inside the one crate (still one crate: every test passes unchanged).
3. Decision 3 and the unit moves inside the one crate until the scan shows no upward edge.
4. Mechanical moves into the new crates, one crate per commit (redoable if next moves), with
   `pub(crate)` widened only as far as the next crate needs.
5. xtask layers table and `INTRA_LAYER_ORDER`, the wasm set, docs; measurements before/after on
   one machine and commit pair (clean build, peak single-rustc memory, touch-one-file rebuilds
   for a job stage, a 2D command and estimate, release cadaddy-cli with thin LTO).

## Appendix: upward edges with the proposed order

Unit edge, references, first files.

#### bim -> estimate

- `cmd::bimlook` -> `cmd::mepqty` (1): cmd/bimlook.rs
- `cmd::bimwork` -> `cmd::bom` (2): cmd/bimwork/takeoff.rs
- `cmd::bimwork` -> `cmd::bomrefs` (1): cmd/bimwork/takeoff.rs
- `cmd::bimwork` -> `cmd::estimate` (20): cmd/bimwork/bid.rs, cmd/bimwork/priced.rs, cmd/bimwork/takeoff.rs
- `cmd::bimwork` -> `cmd::pricebook` (6): cmd/bimwork/bid.rs, cmd/bimwork/priced.rs
- `cmd::bimwork` -> `cmd::takeoff` (1): cmd/bimwork.rs
- `cmd::bspec` -> `cmd::mepqty` (1): cmd/bspec.rs
- `cmd::conduitroute` -> `cmd::estimate` (1): cmd/conduitroute.rs
- `cmd::conduitroute` -> `cmd::valueeng` (4): cmd/conduitroute.rs
- `cmd::fieldview` -> `cmd::cover` (7): cmd/fieldview.rs
- `cmd::loadcalc` -> `cmd::valueeng` (1): cmd/loadcalc.rs
- `cmd::mepatoms` -> `cmd::valueeng` (2): cmd/mepatoms/build.rs
- `cmd::pipeaccess` -> `cmd::mepqty` (4): cmd/pipeaccess.rs
- `cmd::rfi` -> `cmd::valueeng` (1): cmd/rfi.rs

#### bim -> job

- `cmd::bimlook` -> `cmd::storey` (4): cmd/bimlook.rs
- `cmd::bimviews` -> `cmd::printcond` (1): cmd/bimviews.rs
- `cmd::bimwork` -> `cmd::docsource` (1): cmd/bimwork/bid.rs
- `cmd::bimwork` -> `cmd::guided` (3): cmd/bimwork/bid.rs, cmd/bimwork/takeoff.rs
- `cmd::branchfeed` -> `cmd::printcond` (1): cmd/branchfeed.rs
- `cmd::breakers` -> `cmd::guided` (2): cmd/breakers.rs
- `cmd::bspec` -> `cmd::guided` (11): cmd/bspec.rs
- `cmd::buildings` -> `cmd::printmep` (1): cmd/buildings.rs
- `cmd::buildrec` -> `cmd::guided` (2): cmd/buildrec.rs
- `cmd::caseworklights` -> `cmd::dimreader` (5): cmd/caseworklights.rs
- `cmd::caseworklights` -> `cmd::readers` (1): cmd/caseworklights.rs
- `cmd::circuitcell` -> `cmd::printcond` (1): cmd/circuitcell.rs
- `cmd::civilsvc` -> `cmd::printcond` (1): cmd/civilsvc.rs
- `cmd::conduitroute` -> `cmd::printcond` (43): cmd/conduitroute.rs
- `cmd::crossdisc` -> `cmd::unitmarks` (5): cmd/crossdisc.rs
- `cmd::ductrisers` -> `cmd::guided` (1): cmd/ductrisers.rs
- `cmd::equipdisc` -> `cmd::printcond` (4): cmd/equipdisc.rs
- `cmd::equipsize` -> `cmd::guided` (1): cmd/equipsize.rs
- `cmd::equipsize` -> `cmd::spec_import` (2): cmd/equipsize.rs
- `cmd::fixturefit` -> `cmd::readers` (1): cmd/fixturefit.rs
- `cmd::forms` -> `cmd::inventory` (1): cmd/forms.rs
- `cmd::gearbuild` -> `cmd::printcond` (5): cmd/gearbuild.rs
- `cmd::gearbuild` -> `cmd::printmep` (2): cmd/gearbuild.rs
- `cmd::grids` -> `cmd::dimreader` (3): cmd/grids.rs
- `cmd::hoistway` -> `cmd::spec_import` (1): cmd/hoistway.rs
- `cmd::hoistway` -> `cmd::submittals` (1): cmd/hoistway.rs
- `cmd::identity` -> `cmd::readers` (1): cmd/identity.rs
- `cmd::loadcalc` -> `cmd::printcond` (1): cmd/loadcalc.rs
- `cmd::mep` -> `cmd::guided` (1): cmd/mep.rs
- `cmd::mepatoms` -> `cmd::printcond` (7): cmd/mepatoms/build.rs, cmd/mepatoms/splices.rs
- `cmd::perceive` -> `cmd::pdfplans` (1): cmd/perceive/geometry.rs
- `cmd::pipeaccess` -> `cmd::guided` (1): cmd/pipeaccess.rs
- `cmd::pipeaccess` -> `cmd::spec_import` (1): cmd/pipeaccess.rs
- `cmd::plumbproducts` -> `cmd::spec_import` (2): cmd/plumbproducts.rs
- `cmd::products` -> `cmd::guided` (2): cmd/products.rs
- `cmd::products` -> `cmd::spec_import` (3): cmd/products.rs
- `cmd::products` -> `cmd::submittals` (1): cmd/products.rs
- `cmd::project` -> `cmd::agentready` (1): cmd/project.rs
- `cmd::project` -> `cmd::docsource` (7): cmd/project.rs
- `cmd::propfill` -> `cmd::guided` (1): cmd/propfill.rs
- `cmd::propfill` -> `cmd::printcond` (4): cmd/propfill.rs
- `cmd::propfill` -> `cmd::readers` (2): cmd/propfill.rs
- `cmd::provenance` -> `cmd::fillin` (1): cmd/provenance.rs
- `cmd::provenance` -> `cmd::printcond` (1): cmd/provenance.rs
- `cmd::requirements` -> `cmd::readers` (2): cmd/requirements.rs
- `cmd::schedequip` -> `cmd::printmep` (2): cmd/schedequip.rs
- `cmd::schedequip` -> `cmd::readers` (1): cmd/schedequip.rs
- `cmd::sitework` -> `cmd::guided` (1): cmd/sitework.rs
- `cmd::sitework` -> `cmd::printcond` (1): cmd/sitework.rs
- `cmd::sitework` -> `cmd::sitereg` (5): cmd/sitework.rs
- `cmd::tradeatoms` -> `cmd::agentready` (1): cmd/tradeatoms.rs
- `cmd::tradeatoms` -> `cmd::doccheck` (1): cmd/tradeatoms/details.rs
- `cmd::tradeatoms` -> `cmd::guided` (3): cmd/tradeatoms.rs, cmd/tradeatoms/rooms/accessories/unitfinish.rs
- `cmd::tradeatoms` -> `cmd::spec_import` (2): cmd/tradeatoms/docs.rs
- `cmd::ugcircuit` -> `cmd::printcond` (2): cmd/ugcircuit.rs
- `cmd::ugcircuit` -> `cmd::ugsheets` (4): cmd/ugcircuit.rs
- `cmd::ugplan` -> `cmd::printcond` (4): cmd/ugplan.rs
- `cmd::ugplan` -> `cmd::ugsheets` (4): cmd/ugplan.rs
- `cmd::wallgen` -> `cmd::guided` (1): cmd/wallgen.rs
- `cmd::wallgen` -> `cmd::schedules` (1): cmd/wallgen.rs
- `cmd::wallgen` -> `cmd::windowtypes` (4): cmd/wallgen.rs
- `cmd::walllayout` -> `cmd::dimreader` (4): cmd/walllayout.rs, cmd/walllayout/drawn.rs

#### bim -> validate

- `cmd::arexport` -> `cmd::validate` (1): cmd/arexport.rs
- `cmd::autospec` -> `cmd::verify` (1): cmd/autospec.rs
- `cmd::bimlook` -> `cmd::validate` (4): cmd/bimlook.rs
- `cmd::bimlook` -> `cmd::validate_prescreen` (4): cmd/bimlook.rs
- `cmd::bimlook` -> `cmd::validate_rules` (1): cmd/bimlook.rs
- `cmd::bimlook` -> `cmd::verify` (1): cmd/bimlook.rs
- `cmd::ceilings` -> `cmd::verify` (1): cmd/ceilings.rs
- `cmd::conduitroute` -> `cmd::validate_conduit` (10): cmd/conduitroute.rs
- `cmd::gearbuild` -> `cmd::validate_gear` (2): cmd/gearbuild.rs
- `cmd::gearspace` -> `cmd::validate_gear` (2): cmd/gearspace.rs
- `cmd::hostfollow` -> `cmd::validate` (2): cmd/hostfollow.rs
- `cmd::mep` -> `cmd::verify` (2): cmd/mep.rs
- `cmd::projrules` -> `cmd::validate_height` (2): cmd/projrules.rs
- `cmd::projrules` -> `cmd::validate_kind` (2): cmd/projrules.rs
- `cmd::projrules` -> `cmd::validate_prescreen` (2): cmd/projrules.rs
- `cmd::projrules` -> `cmd::validate_register` (2): cmd/projrules.rs
- `cmd::projrules` -> `cmd::validate_rules` (2): cmd/projrules.rs
- `cmd::propfill` -> `cmd::validate` (3): cmd/propfill.rs
- `cmd::propfill` -> `cmd::validate_height` (1): cmd/propfill.rs
- `cmd::roomfit` -> `cmd::validate` (2): cmd/roomfit.rs
- `cmd::scope` -> `cmd::validate_height` (1): cmd/scope.rs
- `cmd::stairs` -> `cmd::verify` (1): cmd/stairs.rs
- `cmd::walllayout` -> `cmd::validate` (2): cmd/walllayout/faces.rs

#### core -> bim

- `ROOT` -> `cmd::bimlook` (1): lib.rs
- `ROOT` -> `cmd::bimviews` (1): lib.rs
- `ROOT` -> `cmd::bspec` (1): lib.rs
- `ROOT` -> `cmd::buildrec` (1): lib.rs
- `ROOT` -> `cmd::ceilfinish` (1): lib.rs
- `ROOT` -> `cmd::drywall` (1): lib.rs
- `ROOT` -> `cmd::fidelity` (1): lib.rs
- `ROOT` -> `cmd::framing` (1): lib.rs
- `ROOT` -> `cmd::hostfollow` (1): lib.rs
- `ROOT` -> `cmd::mepatoms` (1): lib.rs
- `ROOT` -> `cmd::project` (1): lib.rs
- `ROOT` -> `cmd::project_hub` (1): lib.rs
- `ROOT` -> `cmd::relevel` (1): lib.rs
- `ROOT` -> `cmd::revise3d` (1): lib.rs
- `ROOT` -> `cmd::tradeatoms` (1): lib.rs
- `ROOT` -> `cmd::wallgen` (1): lib.rs
- `ROOT` -> `cmd::wordrules` (1): lib.rs
- `lisp` -> `cmd::wallgen` (1): lisp/drawing.rs
- `sample` -> `cmd::wallgen` (3): sample/bim.rs
- `select` -> `cmd::wallgen` (1): select.rs
- `sheetstore` -> `cmd::buildrec` (2): sheetstore.rs
- `sheetstore` -> `cmd::elemprops` (1): sheetstore.rs
- `sheetstore` -> `cmd::overrides` (1): sheetstore.rs
- `sheetstore` -> `cmd::wallgen` (2): sheetstore.rs
- `specread` -> `cmd::bimlook` (1): specread.rs
- `specread` -> `cmd::fidelity` (1): specread.rs
- `viewstate` -> `cmd::bimlook` (1): viewstate.rs

#### core -> draft

- `ROOT` -> `cmd::actions` (1): lib.rs
- `ROOT` -> `cmd::annotate` (1): lib.rs
- `ROOT` -> `cmd::blocks` (1): lib.rs
- `ROOT` -> `cmd::classic` (1): lib.rs
- `ROOT` -> `cmd::clip_partners` (1): lib.rs
- `ROOT` -> `cmd::clipboard` (1): lib.rs
- `ROOT` -> `cmd::constraints` (1): lib.rs
- `ROOT` -> `cmd::file` (1): lib.rs
- `ROOT` -> `cmd::groups` (1): lib.rs
- `ROOT` -> `cmd::hatch` (1): lib.rs
- `ROOT` -> `cmd::ifcmodel` (1): lib.rs
- `ROOT` -> `cmd::ifcref` (1): lib.rs
- `ROOT` -> `cmd::layout` (1): lib.rs
- `ROOT` -> `cmd::render` (1): lib.rs
- `ROOT` -> `cmd::rhai_cmd` (1): lib.rs
- `ROOT` -> `cmd::table` (1): lib.rs
- `ROOT` -> `cmd::view` (1): lib.rs
- `agent` -> `cmd::file` (2): agent.rs
- `assoc` -> `cmd::array` (1): assoc.rs
- `assoc` -> `cmd::hatch` (1): assoc.rs
- `autosave` -> `cmd::file` (11): autosave.rs, autosave/store.rs
- `blockedit` -> `cmd::blocks` (2): blockedit.rs
- `cmd::curves` -> `cmd::blocks` (1): cmd/curves.rs
- `cmd::options` -> `cmd::file` (4): cmd/options.rs
- `fields` -> `cmd::file` (1): fields.rs
- `fields` -> `cmd::inquiry` (4): fields.rs
- `grips` -> `cmd::mleader_edit` (2): grips.rs
- `lisp` -> `cmd::blocks` (2): lisp/drawing.rs
- `lisp` -> `cmd::file` (3): lisp/drawing.rs
- `lisp` -> `cmd::qselect` (1): lisp/drawing.rs
- `sysvars` -> `cmd::annoscale` (1): sysvars.rs
- `sysvars` -> `cmd::file` (4): sysvars.rs

#### core -> job

- `ROOT` -> `cmd::docsource` (1): lib.rs
- `ROOT` -> `cmd::guided` (1): lib.rs
- `cmd::jobtemp` -> `cmd::sheetcheck` (3): cmd/jobtemp.rs
- `snap` -> `cmd::underlay` (1): snap.rs

#### core -> validate

- `ROOT` -> `cmd::validate` (1): lib.rs
- `ROOT` -> `cmd::verify` (1): lib.rs

#### draft -> bim

- `cmd::blocks` -> `cmd::merge` (2): cmd/blocks/insert_file.rs
- `cmd::clipboard` -> `cmd::circuitlinks` (1): cmd/clipboard.rs
- `cmd::clipboard` -> `cmd::merge` (2): cmd/clipboard.rs
- `cmd::dimcheck` -> `cmd::bimlook` (1): cmd/dimcheck.rs
- `cmd::dimcheck` -> `cmd::bspec` (5): cmd/dimcheck.rs
- `cmd::dimcheck` -> `cmd::elemprops` (1): cmd/dimcheck.rs
- `cmd::dimcheck` -> `cmd::perceive` (1): cmd/dimcheck.rs
- `cmd::dimcheck` -> `cmd::propfill` (1): cmd/dimcheck.rs
- `cmd::exchange` -> `cmd::merge` (2): cmd/exchange.rs
- `cmd::exchange` -> `cmd::perceive` (4): cmd/exchange.rs
- `cmd::file` -> `cmd::bimlook` (1): cmd/file.rs
- `cmd::file` -> `cmd::elemprops` (1): cmd/file.rs
- `cmd::file` -> `cmd::furniture` (1): cmd/file.rs
- `cmd::file` -> `cmd::overrides` (1): cmd/file.rs
- `cmd::file` -> `cmd::revise3d` (1): cmd/file.rs
- `cmd::ifcref` -> `cmd::bspec` (1): cmd/ifcref.rs
- `cmd::ifcref` -> `cmd::wallgen` (2): cmd/ifcref.rs
- `cmd::labels` -> `cmd::gear` (2): cmd/labels.rs, cmd/labels/read.rs
- `cmd::labels` -> `cmd::perceive` (1): cmd/labels/read.rs
- `cmd::layer` -> `cmd::merge` (1): cmd/layer.rs
- `cmd::modify` -> `cmd::circuitlinks` (2): cmd/modify.rs
- `cmd::sequence` -> `cmd::bspec` (4): cmd/sequence.rs
- `cmd::sequence` -> `cmd::pipeaccess` (1): cmd/sequence.rs
- `cmd::sequence` -> `cmd::wallgen` (1): cmd/sequence.rs
- `cmd::sheetsout` -> `cmd::bspec` (1): cmd/sheetsout.rs
- `cmd::sheetsout` -> `cmd::propuse` (4): cmd/sheetsout.rs, cmd/sheetsout/model.rs
- `cmd::tours` -> `cmd::wallgen` (1): cmd/tours.rs
- `cmd::view` -> `cmd::bimlook` (1): cmd/view/view3d.rs
- `cmd::walkpub` -> `cmd::wallgen` (1): cmd/walkpub.rs

#### draft -> estimate

- `cmd::sequence` -> `cmd::estimate` (1): cmd/sequence.rs
- `cmd::sequence` -> `cmd::fourd` (7): cmd/sequence.rs

#### draft -> job

- `cmd::dgn` -> `cmd::underlay` (3): cmd/dgn.rs
- `cmd::dimspot` -> `cmd::dimreader` (2): cmd/dimspot.rs
- `cmd::exchange` -> `cmd::guided` (2): cmd/exchange.rs
- `cmd::sheetsout` -> `cmd::symtable` (3): cmd/sheetsout/views.rs
- `cmd::sheetsout` -> `cmd::ugsheets` (1): cmd/sheetsout.rs

#### draft -> validate

- `cmd::ifcmodel` -> `cmd::verify` (1): cmd/ifcmodel.rs

#### estimate -> validate

- `cmd::valueeng` -> `cmd::validate_value` (2): cmd/valueeng.rs, cmd/valueeng/scope.rs

#### job -> estimate

- `cmd::agentready` -> `cmd::estimate` (1): cmd/agentready.rs
- `cmd::calibrate` -> `cmd::estimate` (1): cmd/calibrate.rs
- `cmd::guided` -> `cmd::valueeng` (1): cmd/guided.rs
- `cmd::wholejob` -> `cmd::estimate` (4): cmd/wholejob.rs

#### job -> validate

- `cmd::agentready` -> `cmd::validate_run` (2): cmd/agentready.rs
- `cmd::guided` -> `cmd::validate` (1): cmd/guided.rs
- `cmd::guided` -> `cmd::validate_gear` (1): cmd/guided.rs
- `cmd::guided` -> `cmd::validate_height` (1): cmd/guided.rs
- `cmd::printfp` -> `cmd::validate_register` (1): cmd/printfp.rs

#### validate -> estimate

- `cmd::review_impact` -> `cmd::estimate` (5): cmd/review_impact.rs
- `cmd::validate_conduit` -> `cmd::valueeng` (1): cmd/validate_conduit.rs
- `cmd::validate_value` -> `cmd::valueeng` (6): cmd/validate_value.rs
