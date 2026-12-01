# CADaddy architecture

> **Last reviewed:** 2026-10-10 · **Last updated:** 2026-10-10 · **Change:** major (first committed architecture doc, written from the code on main at bd2412f) · **Target:** Autodesk AutoCAD 2027

How CADaddy is built today. This describes the code on `main`, not plans; plans live in
[roadmap.md](roadmap.md). Agents: the rules that keep this shape (layering, never-crash,
everything-is-a-command, clean-room) are in [AGENTS.md](../AGENTS.md).

## Workspace

About 57,000 lines of Rust in 12 library crates, 3 apps and `xtask` (counted 2026-10-10).

| Layer | Crate | Lines | What it does |
|---|---|---:|---|
| L0 | `geom` | 2,067 | f64 2D/3D vectors, `Mat3`/`Mat4`, bounds, lines, arcs and bulges, circles, ellipses, (rational) B-splines with fit-point interpolation, line/arc intersections, tessellation, planar region tracing for HATCH/BOUNDARY (`region.rs`) |
| L0 | `dxf` | 571 | Standalone DXF tag reader/writer: ASCII and binary, tag-count limits for hostile input |
| L1 | `color` | 265 | AutoCAD Color Index table, true colour, ByLayer/ByBlock |
| L1 | `doc` | 3,054 | The drawing database: header, symbol tables (layers, linetypes, text/dimension/table/multileader styles), blocks, model space, layouts, constraints; copy-on-write `EntityStore`; our own hatch pattern and linetype library (`library.rs`) |
| L2 | `fonts` | 2,062 | Our single-stroke drafting font, TrueType/OpenType/`.ttc` outlines through `skrifa`, TEXT and MTEXT layout and formatting codes, per-character fallback and FONTALT |
| L2 | `render` | 3,300 | Display lists (polylines, triangles, points tagged with entity handles): linetypes, hatches, gradients, text, block expansion, dimension geometry, paper-space clipping; CPU rasteriser (`tiny-skia`) for PNG, plot preview and tests |
| L2 | `constraints` | 2,504 | Own parametric solver: damped Gauss–Newton / Levenberg–Marquardt (`lm.rs`), 12 geometric and the dimensional constraints, expressions and parameters, AutoConstrain inference |
| L3 | `io` | 5,124 | DXF ⇄ document mapping (`dxf_read.rs`, `dxf_write.rs`, CADaddy xdata in `dxf_ext.rs`), PDF plotting, SVG and PNG export |
| L3 | `dwg` | 149 | DWG through a DXF bridge: the `acadrust` crate (MPL-2.0, unmodified) converts DWG ⇄ DXF bytes; nothing else sees its types. Native only |
| L4 | `mepfix` | 49,000 | The print readers (sheets, arch, structure, ceilings, ducts, pipes, sprinklers, electrical, site…) and the print-set pipeline (`printset.rs`) that the engine's `printset.*` commands and MCP `bim_job import` run, plus the made-up MEP print fixtures and ground truth their tests score against |
| L5 | `engine` | 25,090 | `Session`, the command registry (`cmd/*`), command-line parser and prompt machines, object snaps and polar/ortho (`snap.rs`), selection (`select.rs`), grips (`grips.rs`), associativity (`assoc.rs`), system variables, units, undo, R-tree spatial index (`spatial.rs`) |
| L6 | `ui-egui` | 9,849 | The swappable egui front end: GPU canvas (`gpu.rs`, wgpu), menus and shortcuts (`menus.rs`), command line, palettes, Layer Properties Manager and other dialogs, ViewCube, icons drawn in code, themes, the interface string catalog (`i18n/`, English, Ukrainian and German), JSON control channel (`control.rs`) |
| L6 | `mcp` | 559 | MCP server (JSON-RPC 2.0 over stdio) on a headless session or bridged to a running app |
| app | `cadaddy` | 1,102 | Desktop app (eframe/wgpu; DirectX 12 by default on Windows) |
| app | `cadaddy-cli` | 823 | `info`, `convert`, `run` (scripts), `commands`, `sample`, `mcp` |
| app | `cadaddy-web` | 88 | WASM build of the same UI (DWG through the same bridge, in the page) |
| tool | `xtask` | 1,064 | `ci`, `layers`, `assets`, `wasm`, `parity`, `version`, `stats`, icon generation |

`cargo xtask layers` enforces the layering: nothing below L6 depends on egui, eframe, winit,
wgpu or rfd.

## Data model

- A `Drawing` is header variables, symbol tables, block definitions, model space and paper-space
  layouts. Entities carry a handle, layer, colour, linetype, lineweight, transparency and an
  `EntityKind`: Line, Point, Circle, Arc, Ellipse, LwPolyline, Polyline3d, Spline, Ray, XLine,
  Text, MText, AttDef, Insert (with attributes), Dimension (linear, aligned, angular, diameter,
  radius, ordinate, arc length), Leader, MLeader, Hatch (pattern, solid, gradient), Solid,
  Trace, Face3d, Viewport, Image, Wipeout, Table and Unknown (raw DXF tags).
- There are no 3D solids, surfaces, meshes, regions (ACIS), multilines, tolerance frames or
  underlays in the model yet ([gaps.md](gaps.md)).
- Entity collections are copy-on-write, so undo is a whole-drawing snapshot that costs little.
- Coordinates are f64 world units. 2D work happens in the WCS; there is no UCS yet.

## Commands

Every user-visible action is a `CommandSpec` (`crates/engine/src/cmd/mod.rs`): id = AutoCAD's
command name in lower case, label, menu path, shortcut, aliases, a JSON `run`, an `enabled`
check and an optional interactive prompt machine. 295 engine commands are registered (128 with
interactive prompts, counted from source 2026-10-10), plus about 30 UI-only commands in
`crates/ui-egui/src/menus.rs`. The command line, menus, toolbar, Tool Sets, scripts, CLI, control
channel and MCP all reach the same commands. JSON calls never open dialogs.

## The guided job (prints to model)

`crates/engine/src/cmd/guided.rs` holds the job's state and the stage loop (`advance_stages`);
each stage and each step of the BIM build is a file under `crates/engine/src/cmd/guided/`, glob
imported back so `guided::name` paths hold. A stage's driver calls named steps in order, each a
function with explicit inputs and outputs. The BIM build (`run_bim_build`) is a short driver over a
`BuildCtx` (what its steps hand one another): one `step_<name>` per progress line.

| Stage / step | File(s) |
|---|---|
| job state, stage loop | `guided.rs` |
| `job.*` commands (start and resume, next, answer, mode, sheets, worklist, undo) | `job_commands.rs` |
| import, classify, levels | `classify_levels.rs` (drivers, questions); `sheet_index.rs` (sheet types, sheets loaded); `view_scales.rs` (scales, views) |
| rooms | `rooms_stage.rs` (driver, rooms read and asked); `walls_rooms.rs` (shells, storeys, wall types) |
| devices | `devices.rs` (driver); `device_census.rs` (the census sheet by sheet); `devices_marks.rs` (marks' readers); `circuit_labels.rs`; `legend_tables.rs`; `schedule_tables.rs` |
| MEP read | `mep_runs.rs` |
| BIM build: driver, context, steps | `bim_build.rs` |
| BIM build: spec drafted (MEP onto the plans, water, ceilings, scheduled equipment) | `bim_build_spec.rs`; the sheet placer `arch_placer.rs`, `registration.rs` |
| BIM build: devices placed | `bim_build_devices.rs`; `plan_symbols.rs` (symbol table); `typical_units.rs`, `typical_heights.rs`, `typical_rcp.rs` (typical rooms) |
| BIM build: the model's checks | `bim_build_checks.rs` |
| BIM build: other steps | `model_build.rs` (fire protection, buildings, inventory, scope, products, submittals, identity, architect objects, fill-in) |
| documented objects | `documented_objects.rs` (the step's phases); `model_documents.rs` (hosts, structural documents) |
| keynotes | `keynote_steps.rs` |
| electrical gear | `gear.rs` |
| lighting | `lighting_steps.rs` |
| equipment | `equipment.rs` |
| dampers, typical mechanical | `mech_runs.rs` |
| plumbing | `plumbing_runs.rs`, `plumbing_fixtures.rs`, `plumbing_stacks.rs` |
| site work, finished grade | `site_work.rs` |
| underground | `underground.rs` |
| answers, checkpoints, learned rules | `questions.rs` |
| reports, takeoff/estimate/clash | `reports.rs` |
| unit codes | `unit_codes.rs` |

## Rendering

`render::build` turns a space into a display list once per change; the UI uploads it to wgpu in
batches (`gpu.rs`). Tessellation tolerance follows the view. The R-tree (`spatial.rs`) is patched
per changed store chunk after an edit, so picking stays near 0.001 ms at 200k entities. PNG, PDF,
SVG and plot preview reuse the same display list through the CPU rasteriser or vector writers.

## Files

DXF is the native path: `dxf` parses tags, `io::dxf_read` maps them to the document, and
`io::dxf_write` writes an R2000 (AC1015) DXF. DWG is converted to DXF in memory by `acadrust` and
read through the same path; saving DWG writes our DXF and converts it back. CADaddy-only data
(constraints, associativity details, table flags) travels in xdata under our own application
name. Detail and gaps: [file-format-parity.md](file-format-parity.md).

## Agent control

- **Control channel:** `cadaddy --control PORT` accepts JSON lines (`cmdline.input`,
  `engine.execute`, `ui.screenshot`, `ui.render` …); see [control-protocol.md](control-protocol.md).
- **MCP:** `cadaddy-cli mcp` (headless) or `--connect HOST:PORT` (drive the running app); see
  [mcp.md](mcp.md).
- **CLI:** `cadaddy-cli run --script … --export out.png` for headless batch work. A reader that
  closes stdout early (`… | head`) drops the rest of the output but keeps the work — later
  commands, `--save`, `--export` — and the exit status still reports failures; another stdout
  write error is reported and makes it 1.

## Safety

Production crates deny `unwrap`/`expect`/`panic!` and forbid `unsafe`. `Session::execute` and
interactive input run under `catch_unwind`, restoring the drawing if a panic escapes. Input-sized
allocations are capped (DXF tag counts, DWG size limits, hatch segment and island limits,
`MAX_BLOCK_DEPTH`).

## Revision history

| Date | Change | Summary |
|---|---|---|
| 2026-10-10 | major | First committed architecture doc, measured from the code (crate sizes, entity kinds, command counts) |
| 2026-11-26 | minor | The guided job's stage → file map (Q6212: one file per stage and BIM build step, `run_bim_build` a driver of named steps) |
