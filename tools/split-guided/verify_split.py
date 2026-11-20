#!/usr/bin/env python3
"""Prove a guided.rs split moved code and changed nothing else (Q6833).

Compares the unsplit guided.rs (from a git revision) with the split files in the working tree,
item by item: every top-level item (and every item of every test module) must appear exactly
once, with the same tokens and the same comments. Only visibility markers (`pub`, `pub(..)`) are
left out of the comparison, since the split lowers them on purpose; whitespace and trailing commas are not
compared (rustfmt re-wraps the moved code), nor braces rustfmt drops round a one-line closure
body (those items are listed). The lines the split adds (the `mod`/`use` declarations and
each file's `use super::*;`) are listed and must be of those shapes only.

  python3 -I tools/split-guided/verify_split.py --base <rev> [--root DIR]
"""

import argparse
import collections
import os
import subprocess
import sys

sys.dont_write_bytecode = True  # no __pycache__ in the repository
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import rustitems as ri  # noqa: E402

GUIDED = "crates/engine/src/cmd/guided.rs"
DIR = "crates/engine/src/cmd/guided"


def normal(toks):
    """Token texts without visibility markers; comments by their trimmed lines."""
    out, i = [], 0
    while i < len(toks):
        t = toks[i]
        if t.text == "pub" and t.kind == "ident":
            i += 1
            if i < len(toks) and toks[i].text == "(" and i + 1 < len(toks) and toks[i + 1].text in ("crate", "super", "self", "in"):
                i = ri.skip_group(toks, i)
            continue
        if t.text == "," and i + 1 < len(toks) and toks[i + 1].text in (")", "]", "}", ">"):
            i += 1  # a trailing comma: rustfmt adds one when it wraps a list
            continue
        if t.kind == "comment":
            out.extend(line.strip() for line in t.text.split("\n"))
        else:
            out.append(t.text)
        i += 1
    return tuple(out)


def strip_braces(toks):
    return tuple(t for t in toks if t not in ("{", "}"))


def item_keys(src, scope):
    """(scope, kind, name, tokens) of the items of one source, inline modules opened."""
    toks = ri.lex(src)
    out = []
    for it in ri.items(src, toks):
        if it.kind in ("preamble", "tail"):
            # comments before the first item / after the last: compared as text lines
            body = tuple(line.strip() for line in src[it.start : it.end].split("\n") if line.strip())
            if body:
                out.append((scope, it.kind, "", body))
            continue
        span = ri.between(toks, it.start, it.end)
        code = [t for t in span if t.kind != "comment"]
        if it.kind == "mod" and any(t.text == "{" for t in code):
            o = next(i for i, t in enumerate(code) if t.text == "{")
            close = ri.skip_group(code, o) - 1
            head = [t for t in span if t.start < code[o].start]
            out.append((scope, "mod", it.name, normal(head)))
            inner = src[code[o].end : code[close].start]
            out.extend(item_keys(inner, f"{scope}::{it.name}"))
            continue
        out.append((scope, it.kind, it.name, normal(span)))
    return out


def split_keys(root):
    """Items of the split files, with test-part modules folded back into `tests`."""
    out, added = [], []

    def read(rel):
        with open(os.path.join(root, rel), encoding="utf-8") as f:
            return f.read()

    def add(rel, scope, file_mods, written_glob=True):
        for key in item_keys(read(rel), scope):
            sc, kind, name, toks = key
            if kind == "mod" and toks[-1:] == (";",) and name in file_mods:
                # `mod name;` the split wrote: its attributes and comments are the original's
                out.append((sc, "mod", name, toks[:-1]))
                continue
            if kind == "mod" and toks[-1:] == (";",):
                out.append(key)
                continue
            glob = toks == ("use", "super", "::", "*", ";") and written_glob
            if kind == "use" and (glob or toks[:3] == ("use", "self", "::")):
                added.append((rel, " ".join(toks)))
                continue
            out.append(key)

    stages, tests = [], []
    for f in sorted(os.listdir(os.path.join(root, DIR))):
        if f.endswith(".rs"):
            stages.append(f[:-3])
    parts = sorted(f[:-3] for f in os.listdir(os.path.join(root, DIR, "tests"))) if os.path.isdir(os.path.join(root, DIR, "tests")) else []
    add(GUIDED, "", set(stages))
    for m in stages:
        if m == "tests":
            add(f"{DIR}/tests.rs", "::tests", set(parts), written_glob=False)
            for p in parts:
                add(f"{DIR}/tests/{p}.rs", "::tests", set())
            continue
        # a stage file's items count as guided's own; a test module file's as that module's
        own = m.endswith("_tests")
        add(f"{DIR}/{m}.rs", f"::{m}" if own else "", set(), written_glob=not own)
    return out, added, stages, parts


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--base", required=True, help="git revision holding the unsplit guided.rs")
    ap.add_argument("--root", default=".")
    a = ap.parse_args()
    before_src = subprocess.run(["git", "-C", a.root, "show", f"{a.base}:{GUIDED}"], capture_output=True, text=True, check=True).stdout
    before = item_keys(before_src, "")
    after, added, stages, parts = split_keys(a.root)
    generated = {("", "mod", m) for m in stages if not m.endswith("_tests") and m != "tests"}
    generated |= {("::tests", "mod", p) for p in parts}
    marks = ("// The `cmd` items the stage files reach", "// The ones only test code reaches that way.")
    extra_use = [
        k for k in after if k[1] == "use" and k[0] == "" and k[2].startswith("super ::") and any(x.startswith(marks) for x in k[3]) and k not in before
    ]
    after = [k for k in after if (k[0], k[1], k[2]) not in generated and k not in extra_use]
    # the split's file headers (`//! what this stage holds`) are new preamble text
    after = [k for k in after if not (k[1] == "preamble" and k[3][:1] and k[3][0].startswith("//!") and k[0] == "" and k not in before)]
    b, c = collections.Counter(before), collections.Counter(after)
    missing, new = b - c, c - b
    # rustfmt drops the braces round a closure body that now fits one line: the same tokens
    # but for `{` `}` pairs is layout, listed by name.
    unbraced = []
    for k in sorted(missing):
        same = [n for n in new if n[:3] == k[:3] and strip_braces(n[3]) == strip_braces(k[3])]
        if same and missing[k] and new[same[0]]:
            missing[k] -= 1
            new[same[0]] -= 1
            unbraced.append(k)
    missing, new = +missing, +new
    print(f"items before: {sum(b.values())}, after: {sum(c.values())} (+{len(generated)} module declarations, "
          f"{len(added)} glob imports, {len(extra_use)} cmd import lines)")
    for k in unbraced:
        print(f"layout only (rustfmt dropped a closure's braces): {k[0]} {k[1]} {k[2]}")
    for k in sorted(missing)[:20]:
        print(f"MISSING or changed: {k[0]} {k[1]} {k[2]}")
    for k in sorted(new)[:20]:
        print(f"NEW or changed:     {k[0]} {k[1]} {k[2]}")
    if missing or new:
        print(f"split_guided verify: FAIL ({sum(missing.values())} missing, {sum(new.values())} new)")
        return 1
    print("split_guided verify: OK, every item moved with the same tokens and comments")
    return 0


if __name__ == "__main__":
    sys.exit(main())
