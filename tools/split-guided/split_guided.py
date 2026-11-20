#!/usr/bin/env python3
"""Split crates/engine/src/cmd/guided.rs into one file per job stage (Q6833 part 1).

A mechanical move: every top-level item keeps its text, comments and order; only these change
so the moved code still compiles where it now lives:
  * visibility, one module down: a private item (or field, or inherent method) becomes
    `pub(super)` (= visible in `guided`, as before), `pub(super)` becomes `pub(in crate::cmd)`;
  * paths that start with `super::` gain one more `super::`;
  * inline test modules become files (their body dedented by one level, string literals kept).
`guided.rs` keeps the job driver, declares the stage modules and glob-imports them back, so
every `guided::name` path in the crate still resolves.

Which file an item goes to is data: layout.tsv (`module <TAB> kind <TAB> name`). An item the
layout does not list (new on a newer `next`) goes with the item before it; a new test goes to
the stage whose functions it calls most. Run it again on a newer, still unsplit guided.rs and
the same layout gives the same files.

  python3 -I tools/split-guided/split_guided.py [--root DIR] [--layout FILE] [--dry-run]
  python3 -I tools/split-guided/split_guided.py --update-layout   # add new items to layout.tsv
"""

import argparse
import os
import re
import subprocess
import sys

sys.dont_write_bytecode = True  # no __pycache__ in the repository
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import rustitems as ri  # noqa: E402

GUIDED = "crates/engine/src/cmd/guided.rs"
LAYOUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "layout.tsv")
DRIVER = "driver"
MAX_LINES = 8000
# What each stage file holds (its `//!` line).
ABOUT = {
    "sheet_index": "Sheet index, sheet types and levels: what each sheet of the set is.",
    "view_scales": "Scales and view rectangles: each sheet's scale, views and their regions.",
    "registration": "Registration and placement of trade sheets and enlarged views onto the floor plans.",
    "typical_units": "Typical rooms and units: stamping a typical view's contents into every room it applies to.",
    "walls_rooms": "Walls and rooms: rooms traced, numbered and named, building shells, storeys and wall types.",
    "devices_marks": "Devices and marks: the device census, symbols, marks and their placement.",
    "keynote_steps": "Keynotes: keynote lists read and applied to the model.",
    "schedule_tables": "Schedules and tables: fixture, panel and legend tables read off the sheets.",
    "mep_runs": "MEP runs: MEP read, gear and equipment, feeders, routes, site work and underground.",
    "plumbing_runs": "Plumbing: fixtures, water and drain, stacks, risers and fixture legs.",
    "mech_runs": "Mechanical: typical-unit mechanical items, ducts and dampers.",
    "model_build": "The model build stage (`bim.build` with the job's steps) and its checks.",
    "model_documents": "Documented objects: objects from the documents placed at their hosts, and the structural documents.",
    "questions": "Questions and checkpoints: checkpoint files, answers, their effects and learned rules.",
    "reports": "Reports: job status, report, warnings, summaries and the takeoff/estimate/clash stages.",
}
VIS_RANK = {"": 0, "pub(super)": 1, "pub(in crate::cmd)": 2, "pub(crate)": 3, "pub": 4}
ALWAYS_DRIVER = {"use", "macro_call", "static", "preamble", "tail"}


def norm_vis(v):
    return v.replace(" ", "").replace("pub(in", "pub(in ")


def lowered(vis):
    """The visibility an item needs one module further down to stay visible as before."""
    v = norm_vis(vis)
    if v in ("", "pub(self)"):
        return "pub(super)"
    if v == "pub(super)":
        return "pub(in crate::cmd)"
    if v in ("pub", "pub(crate)") or v.startswith("pub(in crate::"):
        return v
    raise SystemExit(f"split_guided: cannot lower visibility {vis!r}")


def keyed(items):
    """(key, item) with `kind:name#n` keys, n counting repeats of the same kind and name."""
    seen, out = {}, []
    for it in items:
        base = f"{it.kind}\t{it.name}"
        n = seen.get(base, 0) + 1
        seen[base] = n
        out.append((base if n == 1 else f"{base}#{n}", it))
    return out


def read_layout(path):
    layout = {}
    if not os.path.exists(path):
        return layout
    with open(path, encoding="utf-8") as f:
        lines = f.read().splitlines()
    for line in lines:
        line = line.rstrip("\n")
        if not line or line.startswith("#"):
            continue
        module, kind, name = line.split("\t", 2)
        layout[f"{kind}\t{name}"] = module
    return layout


# ─── Edits on moved items ───────────────────────────────────────────────────────


def vis_edit(toks, i):
    """Edit (start, end, text) lowering the visibility at token `i`, or None."""
    vs, ve = ri.vis_span(toks, i)
    if vs == ve:
        return (toks[i].start, toks[i].start, "pub(super) ")
    old = " ".join(t.text for t in toks[vs:ve]).replace("( ", "(").replace(" )", ")")
    new = lowered(old)
    if norm_vis(old) == new:
        return None
    return (toks[vs].start, toks[ve - 1].end, new)


def skip_attrs(toks, i):
    while i < len(toks) and toks[i].text == "#":
        i = ri.skip_group(toks, i + 1 if toks[i + 1].text == "[" else i + 2)
    return i


def body_open(toks, i):
    """Index of the first `{` or `(` at depth 0 (angle brackets counted) from `i`."""
    angle = 0
    while i < len(toks):
        t = toks[i].text
        if t == "<":
            angle += 1
        elif t == ">":
            angle -= 1
        elif angle == 0 and t in ("{", "("):
            return i
        elif angle == 0 and t == ";":
            return None
        i += 1
    return None


def field_edits(toks, open_i):
    """Lower the visibility of every field of the struct body opened at `open_i`."""
    edits, close = [], ri.skip_group(toks, open_i) - 1
    i, depth, angle, at_start = open_i + 1, 0, 0, True
    while i < close:
        t = toks[i]
        if at_start:
            i = skip_attrs(toks, i)
            if i >= close:
                break
            e = vis_edit(toks, i)
            if e:
                edits.append(e)
            at_start = False
            continue
        if t.kind == "punct" and t.text in ri.OPEN:
            depth += 1
        elif t.kind == "punct" and t.text in ri.CLOSE:
            depth -= 1
        elif t.text == "<":
            angle += 1
        elif t.text == ">":
            angle -= 1
        elif t.text == "," and depth == 0 and angle == 0:
            at_start = True
        i += 1
    return edits


def member_edits(toks, open_i):
    """Lower the visibility of every fn/const/type in the impl body opened at `open_i`."""
    edits, close = [], ri.skip_group(toks, open_i) - 1
    i = open_i + 1
    while i < close:
        start = skip_attrs(toks, i)
        if start >= close:
            break
        vs, ve = ri.vis_span(toks, start)
        j = ve
        while toks[j].text in ("const", "async", "unsafe", "extern", "default") or toks[j].kind == "lit":
            if toks[j].text == "const" and toks[j + 1].text not in ("fn", "async", "unsafe", "extern"):
                break
            j += 1
        if toks[j].text in ("fn", "const", "type"):
            e = vis_edit(toks, start)
            if e:
                edits.append(e)
        # to the end of this member
        k, depth = start, 0
        while k < close:
            t = toks[k]
            if t.kind == "punct" and t.text in ri.OPEN:
                depth += 1
            elif t.kind == "punct" and t.text in ri.CLOSE:
                depth -= 1
                if depth == 0 and t.text == "}":
                    k += 1
                    if toks[k].text == ";":
                        k += 1
                    break
            elif depth == 0 and t.text == ";":
                k += 1
                break
            k += 1
        i = k
    return edits


def moved_text(src, it, all_toks):
    """The item's text as it reads one module down."""
    toks = ri.between(all_toks, it.item_start, it.end)
    code = [t for t in toks if t.kind != "comment"]
    edits = []
    h = skip_attrs(code, 0)
    e = vis_edit(code, h)
    if e and it.kind not in ("impl",):
        edits.append(e)
    if it.kind == "struct":
        kw = next(i for i in range(h, len(code)) if code[i].text == "struct")
        o = body_open(code, kw + 2)
        if o is not None:
            edits += field_edits(code, o)
    if it.kind == "impl" and " for " not in f" {it.name} ":
        kw = next(i for i in range(h, len(code)) if code[i].text == "impl")
        o = body_open(code, kw + 1)
        edits += member_edits(code, o)
    text = src[it.start : it.end]
    base = it.start
    for s, e2, new in sorted(edits, key=lambda x: x[0], reverse=True):
        text = text[: s - base] + new + text[e2 - base :]
    return text


def imported_names(kitems):
    """Names guided.rs brings in with its own `use` items (last segment or `as` name)."""
    out = set()
    for _, it in kitems:
        if it.kind != "use":
            continue
        code = [t.text for t in it.toks]
        for i, t in enumerate(code):
            if t in ("{", ",", "::") or i == 0:
                continue
            if code[i - 1] in ("::", "{", ",", "as") and i + 1 < len(code) and code[i + 1] in (",", "}", ";"):
                out.add(t)
    return out


def reached(all_toks, it, depth=1):
    """Names the item reaches in `cmd` by a path starting with `super::` (depth 1) or, for a
    test function, `super::super::` (depth 2)."""
    code = [t for t in ri.between(all_toks, it.item_start, it.end) if t.kind != "comment"]
    out = set()
    for i, t in enumerate(code):
        if t.text != "super" or (i > 0 and code[i - 1].text == "::"):
            continue
        j, d = i, 0
        while j + 1 < len(code) and code[j].text == "super" and code[j + 1].text == "::":
            d += 1
            j += 2
        if d != depth or j >= len(code):
            continue
        if code[j].kind == "ident":
            out.add(code[j].text)
        elif code[j].text == "{":  # `use super::{a, b::c, d as e}`
            end, k, lvl, first = ri.skip_group(code, j), j + 1, 1, True
            while k < end:
                t2 = code[k].text
                if t2 in ("{", "("):
                    lvl += 1
                elif t2 in ("}", ")"):
                    lvl -= 1
                elif t2 == "," and lvl == 1:
                    first = True
                elif first and lvl == 1 and code[k].kind == "ident":
                    if t2 != "self":
                        out.add(t2)
                    first = False
                k += 1
    return out


# ─── Inline modules to files ────────────────────────────────────────────────────


def dedent(text, toks, base, by=4):
    """Text one indent level out, leaving lines that start inside a literal alone."""
    protected = []
    for t in toks:
        if t.kind == "lit" and "\n" in t.text:
            protected.append((t.start - base, t.end - base))
    out, pos = [], 0
    for line in text.split("\n"):
        inside = any(s < pos < e for s, e in protected)
        if not inside and line.startswith(" " * by):
            out.append(line[by:])
        elif not inside and line.strip() == "":
            out.append("")
        else:
            out.append(line)
        pos += len(line) + 1
    return "\n".join(out)


def mod_body(src, it, toks):
    """(head, body) of an inline module item: head = its text up to `mod name`, body = inside
    the braces, dedented."""
    code = [t for t in ri.between(toks, it.item_start, it.end) if t.kind != "comment"]
    o = next(i for i, t in enumerate(code) if t.text == "{")
    open_t, close_t = code[o], code[ri.skip_group(code, o) - 1]
    head = src[it.start : open_t.start].rstrip()
    inner_toks = ri.between(toks, open_t.end, close_t.start)
    body = dedent(src[open_t.end : close_t.start], inner_toks, open_t.end)
    return head, body.strip("\n") + "\n"


# ─── Assignment ─────────────────────────────────────────────────────────────────


def assign(keyed_items, layout):
    """Module of every item; unlisted items follow the one before them. Returns (modules, new)."""
    out, new, prev = [], [], DRIVER
    for key, it in keyed_items:
        if it.kind in ALWAYS_DRIVER:
            m = DRIVER
        elif it.kind == "mod":
            m = DRIVER
        elif key in layout:
            m = layout[key]
        else:
            m = prev
            new.append((key, m))
        out.append(m)
        if it.kind not in ALWAYS_DRIVER:
            prev = m
    return out, new


def named(toks):
    """(calls, types): the functions a test calls and the type names it uses."""
    code = [t for t in toks if t.kind != "comment"]
    calls, types = set(), set()
    for i, t in enumerate(code):
        if t.kind != "ident":
            continue
        nxt = code[i + 1].text if i + 1 < len(code) else ""
        if t.text[:1].isupper():
            types.add(t.text)
        elif nxt in ("(", "::"):
            calls.add(t.text)
    return calls, types


def test_part(it, toks, owner, order):
    """The stage whose functions a test calls most (ties: earlier stage; no calls: its types);
    'driver' if none."""
    calls, types = named(ri.between(toks, it.item_start, it.end))
    counts = {}
    for names in (calls, types):  # the types only when it calls no stage function
        for name in names:
            m = owner.get(name)
            if m:
                counts[m] = counts.get(m, 0) + 1
        if counts:
            break
    if not counts:
        return DRIVER
    return max(counts, key=lambda m: (counts[m], -order.index(m)))


# ─── Main ───────────────────────────────────────────────────────────────────────


def split(root, layout_path, dry_run=False, update_layout=False, fmt=True, max_lines=MAX_LINES):
    path = os.path.join(root, GUIDED)
    with open(path, encoding="utf-8") as f:
        src = f.read()
    if "\nmod sheet_index;" in src or len(src.splitlines()) < max_lines:
        raise SystemExit(f"split_guided: {GUIDED} looks split already")
    toks = ri.lex(src)
    items = ri.items(src, toks)
    if "".join(src[i.start : i.end] for i in items) != src:
        raise SystemExit("split_guided: items do not join back to the file")
    layout = read_layout(layout_path)
    kitems = keyed(items)
    modules, new = assign(kitems, layout)
    order = [m for m in ABOUT]
    unknown = sorted({m for m in modules if m != DRIVER and m not in ABOUT})
    if unknown:
        raise SystemExit(f"split_guided: layout names unknown modules {unknown}")

    # Names each stage defines (for placing tests).
    owner = {}
    for (key, it), m in zip(kitems, modules):
        if m != DRIVER and it.kind in ("fn", "struct", "enum", "const", "type"):
            owner[it.name] = m

    files = {}  # relative path -> text
    base = GUIDED[: -len(".rs")]
    stage_text = {m: [] for m in ABOUT}
    stage_vis = {m: 0 for m in ABOUT}
    driver = []
    test_mods = []  # (head, name, body)
    reach, test_reach = set(), set()  # cmd names the moved code reaches through `super::`
    for (key, it), m in zip(kitems, modules):
        if it.kind == "mod" and "{" in src[it.item_start : it.end]:
            head, body = mod_body(src, it, toks)
            test_mods.append((it.name, body))
            driver.append(head + ";")
            continue
        if m == DRIVER:
            driver.append(src[it.start : it.end])
            continue
        stage_text[m].append(moved_text(src, it, toks))
        if it.cfg_test:
            test_reach |= reached(toks, it)
        else:
            reach |= reached(toks, it)
        stage_vis[m] = max(stage_vis[m], VIS_RANK[lowered(it.vis)] if it.kind != "impl" else 1)

    # Test modules: one file each; `tests` itself split by stage.
    new_tests = []
    for name, body in test_mods:
        if name != "tests":
            files[f"{base}/{name}.rs"] = body
            continue
        btoks = ri.lex(body)
        bitems = ri.items(body, btoks)
        keep, parts = [], {}
        for it in bitems:
            if it.is_test_fn:
                key = f"test\t{it.name}"
                part = layout.get(key)
                if part is None:
                    part = "tests/" + test_part(it, btoks, owner, order + [DRIVER])
                    new_tests.append((key, part))
                parts.setdefault(part, []).append(body[it.start : it.end])
                test_reach |= reached(btoks, it, depth=2)
            else:
                keep.append(body[it.start : it.end])
        # Parts after the leading `use` items of the tests module.
        lead = 0
        for it in bitems:
            if it.kind in ("preamble", "use"):
                lead += 1
            else:
                break
        pnames = sorted(p.split("/", 1)[1] for p in parts)
        pdecl = "\n" + "".join(f"\nmod {p};" for p in pnames) + "\n"
        files[f"{base}/tests.rs"] = "".join(keep[:lead]) + pdecl + "".join(keep[lead:])
        for p in pnames:
            text = "".join(parts["tests/" + p]).lstrip("\n")
            files[f"{base}/tests/{p}.rs"] = f"use super::*;\n\n{text}"
        new.extend(new_tests)

    used = sorted(m for m in ABOUT if stage_text[m])
    decl = ["\n\n// ─── Job stages (one file per stage under cmd/guided/, tools/split-guided) ─────\n"]
    for m in used:
        decl.append(f"\nmod {m};")
    decl.append("\n")
    # `super::<name>` in a stage file names `guided::<name>`; import those `cmd` items here so
    # the paths reach what they reached inside guided.rs, and no function body changes.
    defined = {it.name for k, it in kitems} | imported_names(kitems)
    test_reach -= reach
    clash = sorted((reach | test_reach) & defined)
    if clash:
        raise SystemExit(f"split_guided: `super::` paths name items guided defines too: {clash}")
    if reach:
        decl.append("\n\n// The `cmd` items the stage files reach as `super::<name>`, as they did from guided.rs.")
        decl.append(f"\nuse super::{{{', '.join(sorted(reach))}}};")
    if test_reach:
        decl.append("\n// The ones only test code reaches that way.\n#[cfg(test)]")
        decl.append(f"\nuse super::{{{', '.join(sorted(test_reach))}}};")
    decl.append("\n")
    glob_vis = {0: "", 1: "", 2: "pub(super) ", 3: "pub(crate) ", 4: "pub "}
    for m in used:
        decl.append(f"\n{glob_vis[stage_vis[m]]}use self::{m}::*;")
    # After the last leading `use` item (before the first non-use item past the preamble).
    first = next(i for i, (k, it) in enumerate(kitems) if it.kind not in ("preamble", "use"))
    n_lead = sum(1 for (k, it), m in zip(kitems[:first], modules[:first]))
    driver_text = "".join(driver[:n_lead]) + "".join(decl) + "".join(driver[n_lead:])
    files[GUIDED] = driver_text
    for m in used:
        body = "".join(stage_text[m]).lstrip("\n")
        files[f"{base}/{m}.rs"] = f"//! {ABOUT[m]}\n\nuse super::*;\n\n{body}"

    report = []
    for rel, text in sorted(files.items()):
        n = text.count("\n")
        report.append((rel, n))
    for rel, n in report:
        flag = "  OVER" if n > max_lines else ""
        print(f"{n:7d}  {rel}{flag}")
    for key, m in new:
        print(f"new item -> {m}: {key.replace(chr(9), ' ')}", file=sys.stderr)
    if update_layout:
        with open(layout_path, "a", encoding="utf-8") as f:
            for key, m in new:
                f.write(f"{m}\t{key}\n")
    if any(n > max_lines for _, n in report):
        print(f"split_guided: a file is over {max_lines} lines; move items in layout.tsv", file=sys.stderr)
        if not dry_run:
            return 1
    if dry_run:
        return 0
    for rel, text in files.items():
        p = os.path.join(root, rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w", encoding="utf-8") as f:
            f.write(text)
    if fmt:
        # Layout only: dedented test code and longer signatures re-wrap at the workspace width.
        subprocess.run(["rustfmt", "--edition", "2024", "--config-path", root, path], check=True)
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--root", default=".", help="repository root (default: .)")
    ap.add_argument("--layout", default=LAYOUT)
    ap.add_argument("--dry-run", action="store_true", help="print the line counts only")
    ap.add_argument("--update-layout", action="store_true", help="append new items to the layout")
    ap.add_argument("--no-fmt", action="store_true", help="leave the files as cut (no rustfmt)")
    a = ap.parse_args()
    sys.exit(split(a.root, a.layout, a.dry_run, a.update_layout, not a.no_fmt))


if __name__ == "__main__":
    main()
