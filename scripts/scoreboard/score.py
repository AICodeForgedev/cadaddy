#!/usr/bin/env python3
"""Fresh-job scoreboard (Q6831): score a built model's dump against a FROZEN reference.

    python3 -I scripts/scoreboard/score.py freeze  --refs DIR --name NAME --model-sha SHA --date DATE --dump D.json --tc TC.tsv
    python3 -I scripts/scoreboard/score.py adopt   --refs DIR --name NAME --model-sha SHA --date DATE --dump D.json --tc TC.tsv
                                                   --previous-dump P.json --previous-tc P.tsv [--previous-label L]
    python3 -I scripts/scoreboard/score.py score   --refs DIR [--ref NAME] --dump F.json --tc F.tsv --out OUT.json [--label L]
                                                   [--shift DX,DY] [--levelshift LS.json]
    python3 -I scripts/scoreboard/score.py compare OLD.json NEW.json
    python3 -I scripts/scoreboard/score.py table   --expected EXPECTED.tsv --dump F.json [--tc F.tsv] --out OUT.json
    python3 -I scripts/scoreboard/score.py beside  OLD-KIT-SCORE.json NEW.json

The reference never moves under a score:
- `freeze` copies a reference model's dump and tree counts into DIR/NAME/, records the model's
  commit, the date and each file's sha256, and makes the copies read-only. The first frozen
  reference becomes DIR/CURRENT.
- `score` reads DIR/CURRENT (or --ref) and refuses to run if a frozen file no longer hashes as
  recorded. Every output names its reference (name, model sha, date).
- `compare` prints two scores side by side and refuses two scores made against different
  references, so a reference change and a build change are never mixed in one row.
- `adopt` is the only way to a new reference: it freezes the new one, scores the previous build
  against the current and the new reference, prints both rows, logs the step in
  DIR/ADOPTIONS.jsonl and only then points CURRENT at the new reference.

How objects are matched (rules in kinds.json, data not code):
- point kinds (doors, devices, fixtures, ...): one-to-one, a fresh object of the same kind within
  the plan and height tolerance of a reference object's centre. A second fresh object on the same
  spot is an extra.
- length kinds (walls, raceway, pipe, duct, framing members): every piece is sampled on one fixed
  grid along its long axis (sample_in), so a run scores the same whether it is one piece or many.
  A reference sample is matched by at most one fresh sample of the same kind on the same grid
  station within the tolerance; fresh length with no reference partner (a doubled pipe, a run the
  reference doesn't have) is extra.
- area kinds (ceilings, floors, drywall, finishes): plan cells on one fixed grid (area_cell_in),
  inside the object's `outline` when the dump has one, else its bounding box; same one-to-one rule.
- counts (bim.tree categories): matched = min(reference, fresh) per trade, level and category;
  extra = fresh above the reference.

Every measure reports reference, fresh, matched, missed and extra. `pct` = matched / (reference +
extra): extras count against the build. `found_pct` = matched / reference.

`table` scores a dump against a plain TSV of expected counts and quantities per kind and level
(columns level, kind, count, quantity; level `*` = every level; quantity in ft for length kinds and
sf for area kinds; kind `tree:<Trade>/<Category>` reads the tree counts), for sets that have an
answer table but no reference model.

Dumps are JSON maps handle -> {qk (dump set), bb [x0,y0,z0,x1,y1,z1] in inches, level, layer, start,
end ("x,y,z"), outline [[x,y],...], other props}. Tree counts are TSV rows
level, trade, category, count.
"""
import argparse
import collections
import hashlib
import json
import math
import os
import shutil
import stat
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_RULES = os.path.join(HERE, "kinds.json")
SCORER = "scoreboard-2"
MAX_SAMPLES_PER_OBJECT = 200000


class ScoreError(Exception):
    pass


# ---------------------------------------------------------------- rules and loading


def load_rules(path=None):
    with open(path or DEFAULT_RULES, encoding="utf-8") as fh:
        r = json.load(fh)
    for k, v in r.get("kinds", {}).items():
        if v.get("measure") not in ("point", "length", "area"):
            raise ScoreError(f"kind {k}: measure must be point, length or area")
    return r


def trade_of(rules, kind, props):
    k = rules["kinds"].get(kind)
    if k is None:
        return rules.get("other_trade", "Other")
    if "trade" in k:
        return k["trade"]
    tb = k.get("trade_by") or {}
    val = str(props.get(tb.get("field", "")) or "").upper()
    for pat, trade in tb.get("rules", []):
        p = str(pat).upper()
        if (tb.get("match") == "contains" and p in val) or (tb.get("match", "prefix") == "prefix" and val.startswith(p)):
            return trade
    return tb.get("default", rules.get("other_trade", "Other"))


def kind_of(rules, props):
    q = props.get("qk")
    dk = rules.get("dump_kinds", {}).get(q)
    if dk is None:
        return q
    return dk.get("map", {}).get(str(props.get(dk.get("field", ""))))


def _point(v):
    if isinstance(v, str):
        v = v.split(",")
    if not isinstance(v, (list, tuple)) or len(v) < 3:
        return None
    try:
        p = [float(x) for x in v[:3]]
    except (TypeError, ValueError):
        return None
    return p if all(math.isfinite(x) for x in p) else None


class Obj:
    __slots__ = ("handle", "kind", "measure", "level", "trade", "bb", "start", "end", "outline")


def load_dump(path, rules, shift=(0.0, 0.0), levelshift=None):
    """Objects of the dump with a known kind and a bounding box; shift (and the per-level
    levelshift, fresh minus reference) move the dump onto the reference."""
    with open(path, encoding="utf-8") as fh:
        d = json.load(fh)
    out = []
    for h, v in d.items():
        if not isinstance(v, dict):
            continue
        bb = v.get("bb")
        kind = kind_of(rules, v)
        if kind is None or kind not in rules["kinds"] or not isinstance(bb, list) or len(bb) < 6:
            continue
        try:
            bb = [float(x) for x in bb[:6]]
        except (TypeError, ValueError):
            continue
        if not all(math.isfinite(x) for x in bb):
            continue
        lv = v.get("level") or "?"
        ls = (levelshift or {}).get(lv, [0.0, 0.0])
        sx, sy = shift[0] - ls[0], shift[1] - ls[1]
        o = Obj()
        o.handle, o.kind, o.level = str(h), kind, str(lv)
        o.measure = rules["kinds"][kind]["measure"]
        o.trade = trade_of(rules, kind, v)
        o.bb = [bb[0] + sx, bb[1] + sy, bb[2], bb[3] + sx, bb[4] + sy, bb[5]]
        a, b = _point(v.get("start")), _point(v.get("end"))
        o.start = [a[0] + sx, a[1] + sy, a[2]] if a and b else None
        o.end = [b[0] + sx, b[1] + sy, b[2]] if a and b else None
        ol = v.get("outline")
        o.outline = None
        if isinstance(ol, list) and len(ol) >= 3:
            try:
                o.outline = [(float(p[0]) + sx, float(p[1]) + sy) for p in ol]
            except (TypeError, ValueError, IndexError):
                o.outline = None
        out.append(o)
    return out


def load_tree_counts(path):
    c = collections.Counter()
    if not path:
        return c
    with open(path, encoding="utf-8") as fh:
        for line in fh:
            p = line.rstrip("\n").split("\t")
            if len(p) >= 4:
                try:
                    c[(p[1], p[0], p[2])] += int(p[3])
                except ValueError:
                    continue
    return c


# ---------------------------------------------------------------- sampling


def centre(bb):
    return [(bb[0] + bb[3]) / 2, (bb[1] + bb[4]) / 2, (bb[2] + bb[5]) / 2]


def segment(o, plan_axis=False):
    """The piece's centre line: start/end when the dump has them, else the bounding box's long axis
    (with plan_axis, the longer plan axis: a short wall piece is taller than it is long)."""
    if o.start and o.end:
        return o.start, o.end
    bb = o.bb
    d = [bb[3] - bb[0], bb[4] - bb[1], bb[5] - bb[2]]
    ax = (0 if d[0] >= d[1] else 1) if plan_axis else d.index(max(d))
    a, b = centre(bb), centre(bb)
    a[ax], b[ax] = bb[ax], bb[ax + 3]
    return a, b


def length_samples(a, b, step):
    """(axis, station, point, weight in inches) on the fixed grid t = (k + 0.5) * step along the
    segment's long axis, half-open [lo, hi): cutting a run into pieces gives the same samples."""
    d = [b[i] - a[i] for i in range(3)]
    ax = max(range(3), key=lambda i: abs(d[i]))
    ext = abs(d[ax])
    if ext < 1e-9:
        return []
    L = math.sqrt(sum(x * x for x in d))
    w = step * L / ext
    lo, hi = min(a[ax], b[ax]), max(a[ax], b[ax])
    k = math.ceil(lo / step - 0.5)
    out = []
    while (k + 0.5) * step < hi and len(out) < MAX_SAMPLES_PER_OBJECT:
        t = (k + 0.5) * step
        if t >= lo:
            s = (t - a[ax]) / d[ax]
            out.append((ax, k, [a[i] + s * d[i] for i in range(3)], w))
        k += 1
    return out


def _inside(poly, x, y):
    n, ins = len(poly), False
    j = n - 1
    for i in range(n):
        xi, yi = poly[i]
        xj, yj = poly[j]
        if (yi > y) != (yj > y) and x < (xj - xi) * (y - yi) / (yj - yi) + xi:
            ins = not ins
        j = i
    return ins


def area_samples(o, cell):
    """(cell i, cell j, point, weight in sq in) for fixed-grid cells whose centre is inside the
    outline (or, without one, the half-open bounding box)."""
    bb = o.bb
    z = (bb[2] + bb[5]) / 2
    if o.outline:
        xs, ys = [p[0] for p in o.outline], [p[1] for p in o.outline]
        x0, x1, y0, y1 = min(xs), max(xs), min(ys), max(ys)
    else:
        x0, x1, y0, y1 = bb[0], bb[3], bb[1], bb[4]
    out = []
    for i in range(math.ceil(x0 / cell - 0.5), math.ceil(x1 / cell - 0.5)):
        cx = (i + 0.5) * cell
        for j in range(math.ceil(y0 / cell - 0.5), math.ceil(y1 / cell - 0.5)):
            cy = (j + 0.5) * cell
            if o.outline and not _inside(o.outline, cx, cy):
                continue
            out.append((i, j, [cx, cy, z], cell * cell))
            if len(out) >= MAX_SAMPLES_PER_OBJECT:
                return out
    return out


def samples(objs, rules):
    """Per object: (exact key, point, weight). Only samples with the same key may match."""
    step, cell = float(rules.get("sample_in", 6.0)), float(rules.get("area_cell_in", 6.0))
    out = []
    for n, o in enumerate(objs):
        rule = rules["kinds"][o.kind]
        if o.measure == "point":
            out.append(((o.kind,), centre(o.bb), 1.0, n))
        elif o.measure == "length":
            a, b = segment(o, rule.get("axis") == "plan")
            if rule.get("z") == "bottom" and not o.start:
                a[2] = b[2] = o.bb[2]
            for ax, k, p, w in length_samples(a, b, step):
                out.append(((o.kind, ax, k), p, w, n))
        else:
            for i, j, p, w in area_samples(o, cell):
                out.append(((o.kind, i, j), p, w, n))
    return out


def match(ref_s, fresh_s, rules):
    """One-to-one: candidate pairs within the tolerance, nearest first. Returns the matched flags
    of the reference and the fresh samples."""
    tp = float(rules.get("tolerance_in", {}).get("plan", 6.0))
    tz = float(rules.get("tolerance_in", {}).get("z", 3.0))
    cs = max(tp, 1e-6)
    idx = collections.defaultdict(list)
    for r, (key, p, _w, _o) in enumerate(ref_s):
        idx[(key, math.floor(p[0] / cs), math.floor(p[1] / cs))].append(r)
    pairs = []
    for f, (key, p, _w, _o) in enumerate(fresh_s):
        cx, cy = math.floor(p[0] / cs), math.floor(p[1] / cs)
        for i in (-1, 0, 1):
            for j in (-1, 0, 1):
                for r in idx.get((key, cx + i, cy + j), ()):
                    q = ref_s[r][1]
                    dp = math.hypot(q[0] - p[0], q[1] - p[1])
                    dz = abs(q[2] - p[2])
                    if dp <= tp and dz <= tz:
                        pairs.append((dp + dz, r, f))
    pairs.sort()
    rm, fm = [False] * len(ref_s), [False] * len(fresh_s)
    for _d, r, f in pairs:
        if not rm[r] and not fm[f]:
            rm[r] = fm[f] = True
    return rm, fm


# ---------------------------------------------------------------- scoring

UNIT = {"point": ("position", 1.0), "length": ("length_ft", 12.0), "area": ("area_sf", 144.0)}


def _measure(ref=0.0, fresh=0.0, matched=0.0):
    return {"reference": ref, "fresh": fresh, "matched": matched}


def _finish(m):
    ref, fresh, mt = m["reference"], m["fresh"], m["matched"]
    extra = max(0.0, fresh - mt)
    r = {
        "reference": round(ref, 1),
        "fresh": round(fresh, 1),
        "matched": round(mt, 1),
        "missed": round(max(0.0, ref - mt), 1),
        "extra": round(extra, 1),
        "pct": round(100 * mt / (ref + extra), 1) if ref + extra > 0 else None,
        "found_pct": round(100 * mt / ref, 1) if ref > 0 else None,
    }
    return r


def score_dumps(ref_objs, fresh_objs, ref_tc, fresh_tc, rules):
    ref_s, fresh_s = samples(ref_objs, rules), samples(fresh_objs, rules)
    rm, fm = match(ref_s, fresh_s, rules)
    # (trade, level, kind) -> measure sums in the measure's unit
    kinds = collections.defaultdict(_measure)
    for flags, ss, objs, side in ((rm, ref_s, ref_objs, "reference"), (fm, fresh_s, fresh_objs, "fresh")):
        for hit, (_key, _p, w, n) in zip(flags, ss):
            o = objs[n]
            unit = UNIT[o.measure][1]
            m = kinds[(o.trade, o.level, o.kind)]
            m[side] += w / unit
            if hit and side == "reference":
                m["matched"] += w / unit
    rows = collections.defaultdict(lambda: collections.defaultdict(_measure))
    trades = collections.defaultdict(lambda: collections.defaultdict(_measure))
    for (t, lv, k), m in kinds.items():
        name = UNIT[rules["kinds"][k]["measure"]][0]
        for tgt in (rows[(t, lv)][name], trades[t][name]):
            for f in ("reference", "fresh", "matched"):
                tgt[f] += m[f]
    for key in set(ref_tc) | set(fresh_tc):
        t, lv, _cat = key
        a, b = ref_tc.get(key, 0), fresh_tc.get(key, 0)
        for tgt in (rows[(t, lv)]["count"], trades[t]["count"]):
            tgt["reference"] += a
            tgt["fresh"] += b
            tgt["matched"] += min(a, b)
    res = {
        "rows": [dict({"trade": t, "level": lv}, **{n: _finish(m) for n, m in sorted(ms.items())}) for (t, lv), ms in sorted(rows.items())],
        "trades": {t: {n: _finish(m) for n, m in sorted(ms.items())} for t, ms in sorted(trades.items())},
        "kinds": [],
    }
    for (t, lv, k), m in sorted(kinds.items()):
        meas = rules["kinds"][k]["measure"]
        res["kinds"].append(dict({"trade": t, "level": lv, "kind": k, "measure": meas, "unit": UNIT[meas][0]}, **_finish(m)))
    res["kinds"].sort(key=lambda r: -(r["missed"] + r["extra"]) / UNIT_WEIGHT.get(r["unit"], 1.0))
    return res


# A rough common scale so the biggest losses of different units sort together (objects, ft, sf).
UNIT_WEIGHT = {"position": 1.0, "length_ft": 10.0, "area_sf": 25.0}


# ---------------------------------------------------------------- frozen references


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def _ref_dir(refs, name):
    if not name or "/" in name or "\\" in name or name in (".", ".."):
        raise ScoreError(f"bad reference name {name!r}")
    return os.path.join(refs, name)


def current_name(refs):
    p = os.path.join(refs, "CURRENT")
    if not os.path.exists(p):
        raise ScoreError(f"{refs} has no CURRENT reference: freeze one first")
    with open(p, encoding="utf-8") as fh:
        return fh.read().strip()


def _set_current(refs, name):
    tmp = os.path.join(refs, "CURRENT.tmp")
    with open(tmp, "w", encoding="utf-8") as fh:
        fh.write(name + "\n")
    os.replace(tmp, os.path.join(refs, "CURRENT"))


def freeze(refs, name, model_sha, date, dump, tc, make_current=None):
    d = _ref_dir(refs, name)
    if os.path.exists(d):
        raise ScoreError(f"reference {name} already exists: a frozen reference is never replaced")
    os.makedirs(d)
    meta = {"name": name, "model_sha": model_sha, "date": date, "files": {}}
    for role, src in (("dump", dump), ("tree_counts", tc)):
        dst = os.path.join(d, role + (".json" if role == "dump" else ".tsv"))
        shutil.copyfile(src, dst)
        os.chmod(dst, stat.S_IRUSR | stat.S_IRGRP | stat.S_IROTH)
        meta["files"][role] = {"path": os.path.basename(dst), "sha256": sha256(dst)}
    with open(os.path.join(d, "reference.json"), "w", encoding="utf-8") as fh:
        json.dump(meta, fh, indent=1)
    if make_current or (make_current is None and not os.path.exists(os.path.join(refs, "CURRENT"))):
        _set_current(refs, name)
    return meta


def open_reference(refs, name=None):
    """The frozen reference's meta and file paths; refuses one whose files no longer hash as frozen."""
    name = name or current_name(refs)
    d = _ref_dir(refs, name)
    try:
        with open(os.path.join(d, "reference.json"), encoding="utf-8") as fh:
            meta = json.load(fh)
    except FileNotFoundError:
        raise ScoreError(f"no frozen reference {name} in {refs}") from None
    paths = {}
    for role, f in meta.get("files", {}).items():
        p = os.path.join(d, f["path"])
        if sha256(p) != f["sha256"]:
            raise ScoreError(f"reference {name}: {f['path']} changed since it was frozen; adopt a new reference instead")
        paths[role] = p
    return meta, paths


def score_build(refs, dump, tc, rules, ref_name=None, label=None, shift=(0.0, 0.0), levelshift=None):
    meta, paths = open_reference(refs, ref_name)
    res = score_dumps(
        load_dump(paths["dump"], rules),
        load_dump(dump, rules, shift, levelshift),
        load_tree_counts(paths.get("tree_counts")),
        load_tree_counts(tc),
        rules,
    )
    head = {
        "scorer": SCORER,
        "reference": {"name": meta["name"], "model_sha": meta["model_sha"], "date": meta["date"]},
        "label": label,
        "fresh": {"dump_sha256": sha256(dump)},
        "settings": {k: rules.get(k) for k in ("tolerance_in", "sample_in", "area_cell_in")},
        "shift": list(shift),
    }
    head.update(res)
    return head


MEASURES = ("count", "position", "length_ft", "area_sf")


def trade_line(name, t):
    parts = []
    for m in MEASURES:
        v = t.get(m)
        if v and v["reference"] + v["extra"] > 0:
            parts.append(f"{m} {v['pct']}% (found {v['found_pct']}%, extra {v['extra']:g})")
    return f"{name:22s} " + "  ".join(parts)


def print_score(res, out=None):
    out = out or sys.stdout
    r = res["reference"]
    print(f"reference {r['name']} (model {r['model_sha']}, {r['date']})  build {res.get('label') or '-'}", file=out)
    for t, v in res["trades"].items():
        print(trade_line(t, v), file=out)
    print("biggest losses (trade, level, kind: matched / missed / extra):", file=out)
    for k in res["kinds"][:10]:
        print(f"  {k['trade']}, {k['level']}, {k['kind']}: {k['matched']:g} / {k['missed']:g} / {k['extra']:g} {k['unit']}", file=out)


def compare_lines(old, new, across=False):
    ro, rn = old.get("reference"), new.get("reference")
    if ro != rn and not across:
        raise ScoreError(f"scores made against different references ({ro and ro.get('name')} vs {rn and rn.get('name')}): use adopt to compare references")
    lines = [f"{'trade':22s} {'measure':10s} {old.get('label') or 'old':>16s} {new.get('label') or 'new':>16s}  change"]
    for t in sorted(set(old["trades"]) | set(new["trades"])):
        for m in MEASURES:
            a, b = old["trades"].get(t, {}).get(m), new["trades"].get(t, {}).get(m)
            if not a and not b:
                continue
            pa, pb = a and a["pct"], b and b["pct"]
            ch = f"{pb - pa:+.1f}" if pa is not None and pb is not None else ""
            lines.append(f"{t:22s} {m:10s} {str(pa) + '%':>16s} {str(pb) + '%':>16s}  {ch}")
    return lines


def adopt(refs, name, model_sha, date, dump, tc, prev_dump, prev_tc, rules, prev_label=None, out=None):
    """Freeze a new reference, score the previous build against the current one and the new one,
    print both rows, log the step, then make the new reference current."""
    out = out or sys.stdout
    cur = current_name(refs)
    freeze(refs, name, model_sha, date, dump, tc, make_current=False)
    old = score_build(refs, prev_dump, prev_tc, rules, ref_name=cur, label=prev_label)
    new = score_build(refs, prev_dump, prev_tc, rules, ref_name=name, label=prev_label)
    print(f"adopting reference {name} (model {model_sha}, {date}) in place of {cur}; the same build {prev_label or prev_dump} against both:", file=out)
    old_l, new_l = dict(old, label=f"ref {cur}"), dict(new, label=f"ref {name}")
    for line in compare_lines(old_l, new_l, across=True):
        print(line, file=out)
    rec = {"adopted": name, "replaced": cur, "model_sha": model_sha, "date": date, "build": prev_label,
           "against_old": old["trades"], "against_new": new["trades"]}
    with open(os.path.join(refs, "ADOPTIONS.jsonl"), "a", encoding="utf-8") as fh:
        fh.write(json.dumps(rec) + "\n")
    _set_current(refs, name)
    return old, new


# ---------------------------------------------------------------- expected-table mode


def read_expected(path):
    rows = []
    with open(path, encoding="utf-8") as fh:
        head = None
        for line in fh:
            line = line.rstrip("\n")
            if not line.strip() or line.startswith("#"):
                continue
            p = [c.strip() for c in line.split("\t")]
            if head is None:
                head = [c.lower() for c in p]
                for need in ("level", "kind"):
                    if need not in head:
                        raise ScoreError(f"{path}: header needs a {need} column")
                continue
            r = dict(zip(head, p))
            for f in ("count", "quantity"):
                v = r.get(f, "")
                try:
                    r[f] = float(v) if v != "" else None
                except ValueError:
                    raise ScoreError(f"{path}: {f} {v!r} is not a number") from None
            rows.append(r)
    return rows


def _pair(exp, have):
    if exp is None:
        return None
    mt = min(exp, have)
    return _finish({"reference": exp, "fresh": have, "matched": mt})


def score_table(expected_path, dump, tc, rules):
    objs = load_dump(dump, rules)
    tcs = load_tree_counts(tc)
    have_n, have_q = collections.Counter(), collections.Counter()
    for o in objs:
        if o.measure == "point":
            q = 0.0
        elif o.measure == "length":
            a, b = segment(o, rules["kinds"][o.kind].get("axis") == "plan")
            q = math.dist(a, b) / 12.0
        else:
            q = sum(w for _i, _j, _p, w in area_samples(o, float(rules.get("area_cell_in", 6.0)))) / 144.0
        for lv in (o.level, "*"):
            have_n[(lv, o.kind)] += 1
            have_q[(lv, o.kind)] += q
    tree = collections.Counter()
    for (t, lv, cat), n in tcs.items():
        tree[(lv, f"tree:{t}/{cat}")] += n
        tree[("*", f"tree:{t}/{cat}")] += n
    out = []
    for r in read_expected(expected_path):
        key = (r["level"], r["kind"])
        if r["kind"].startswith("tree:"):
            n, q = tree.get(key, 0), None
        else:
            n, q = have_n.get(key, 0), have_q.get(key, 0.0)
        unit = UNIT[rules["kinds"][r["kind"]]["measure"]][0] if r["kind"] in rules["kinds"] else "count"
        out.append({"level": r["level"], "kind": r["kind"], "count": _pair(r.get("count"), n),
                    "quantity": _pair(r.get("quantity"), q) if q is not None else None, "quantity_unit": unit})
    tot = {"reference": 0.0, "fresh": 0.0, "matched": 0.0}
    for r in out:
        c = r["count"]
        if c:
            tot["reference"] += c["reference"]
            tot["fresh"] += c["fresh"]
            tot["matched"] += c["matched"]
    return {"scorer": SCORER, "reference": {"name": os.path.basename(expected_path), "kind": "expected table",
            "sha256": sha256(expected_path)}, "rows": out, "count_total": _finish(tot)}


# ---------------------------------------------------------------- old kit scores beside new ones


def beside_lines(old_kit, new):
    lines = [f"{'trade':22s} {'old count':>10s} {'old pos':>8s} {'old runs':>9s} | {'count':>6s} {'position':>9s} {'length':>7s} {'area':>6s}  (new = matched/(ref+extra))"]

    def p(v):
        return "-" if v is None else f"{v}%"

    for t in sorted(set(old_kit.get("trades", {})) | set(new.get("trades", {}))):
        o = old_kit.get("trades", {}).get(t, {})
        n = new.get("trades", {}).get(t, {})
        lines.append(f"{t:22s} {p(o.get('count_pct')):>10s} {p(o.get('pos_pct')):>8s} {p(o.get('run_pct')):>9s} | "
                     + " ".join(f"{p((n.get(m) or {}).get('pct')):>{w}s}" for m, w in (("count", 6), ("position", 9), ("length_ft", 7), ("area_sf", 6))))
    return lines


# ---------------------------------------------------------------- command line


def _shift(s):
    try:
        a, b = (float(v) for v in s.split(","))
    except ValueError:
        raise argparse.ArgumentTypeError("shift is DX,DY") from None
    return (a, b)


def main(argv=None):
    ap = argparse.ArgumentParser(description="Fresh-job scoreboard against a frozen reference")
    ap.add_argument("--rules", default=DEFAULT_RULES)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for c in ("freeze", "adopt"):
        s = sub.add_parser(c)
        s.add_argument("--refs", required=True)
        s.add_argument("--name", required=True)
        s.add_argument("--model-sha", required=True)
        s.add_argument("--date", required=True)
        s.add_argument("--dump", required=True)
        s.add_argument("--tc", required=True)
        if c == "adopt":
            s.add_argument("--previous-dump", required=True)
            s.add_argument("--previous-tc", required=True)
            s.add_argument("--previous-label")
    s = sub.add_parser("score")
    s.add_argument("--refs", required=True)
    s.add_argument("--ref")
    s.add_argument("--dump", required=True)
    s.add_argument("--tc", required=True)
    s.add_argument("--out", required=True)
    s.add_argument("--label")
    s.add_argument("--shift", type=_shift, default=(0.0, 0.0))
    s.add_argument("--levelshift")
    s = sub.add_parser("compare")
    s.add_argument("old")
    s.add_argument("new")
    s = sub.add_parser("table")
    s.add_argument("--expected", required=True)
    s.add_argument("--dump", required=True)
    s.add_argument("--tc")
    s.add_argument("--out", required=True)
    s = sub.add_parser("beside")
    s.add_argument("old_kit")
    s.add_argument("new")
    a = ap.parse_args(argv)
    try:
        rules = load_rules(a.rules)
        if a.cmd == "freeze":
            m = freeze(a.refs, a.name, a.model_sha, a.date, a.dump, a.tc)
            print(f"frozen {m['name']} (model {m['model_sha']}, {m['date']}); current: {current_name(a.refs)}")
        elif a.cmd == "adopt":
            adopt(a.refs, a.name, a.model_sha, a.date, a.dump, a.tc, a.previous_dump, a.previous_tc, rules, a.previous_label)
        elif a.cmd == "score":
            ls = None
            if a.levelshift:
                with open(a.levelshift, encoding="utf-8") as fh:
                    ls = json.load(fh)
            res = score_build(a.refs, a.dump, a.tc, rules, a.ref, a.label, a.shift, ls)
            with open(a.out, "w", encoding="utf-8") as fh:
                json.dump(res, fh, indent=1)
            print_score(res)
        elif a.cmd == "compare":
            with open(a.old, encoding="utf-8") as f1, open(a.new, encoding="utf-8") as f2:
                print("\n".join(compare_lines(json.load(f1), json.load(f2))))
        elif a.cmd == "table":
            res = score_table(a.expected, a.dump, a.tc, rules)
            with open(a.out, "w", encoding="utf-8") as fh:
                json.dump(res, fh, indent=1)
            for r in res["rows"]:
                c, q = r["count"] or {}, r["quantity"] or {}
                print(f"{r['level']:12s} {r['kind']:28s} count {c.get('fresh', '-')}/{c.get('reference', '-')} {c.get('pct', '-')}%"
                      + (f"  {r['quantity_unit']} {q.get('fresh')}/{q.get('reference')} {q.get('pct')}%" if q else ""))
            print(f"count total {res['count_total']['pct']}% (extra {res['count_total']['extra']:g})")
        elif a.cmd == "beside":
            with open(a.old_kit, encoding="utf-8") as f1, open(a.new, encoding="utf-8") as f2:
                print("\n".join(beside_lines(json.load(f1), json.load(f2))))
    except (ScoreError, OSError, json.JSONDecodeError) as e:
        print(f"score.py: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
