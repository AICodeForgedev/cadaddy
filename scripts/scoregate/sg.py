#!/usr/bin/env python3
"""Merge-batch score gate helpers (Q6832). scoregate.sh drives the builds and jobs; this file holds the logic:

  row      flatten one build's checks (hotel score.json, set job outputs) into one row of numbers
  compare  hold a row that is worse than the last accepted row (thresholds in gate.json)
  bounds   the batch's branches in landing order and the commit after each one (for the bisect)
  bisect   next commit to try, given what is known good / bad (prefix bisect over the branches)
  declared does a branch's DONE.md state the expected drop of these numbers, with a reason
  board    SCOREBOARD.tsv: append a row, read the last accepted row
  held     write the held branch's note (MERGE-BLOCKED.md) and rework ticket

Standard library only. No job data in here: set names, paths and the hotel job come from the caller.
"""
import argparse, fnmatch, json, os, re, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))


def read_text(path, errors="strict"):
    with open(path, errors=errors) as f:
        return f.read()


def write_text(path, text):
    with open(path, "w") as f:
        f.write(text)


def load_json(path):
    with open(path) as f:
        return json.load(f)


def dump_json(obj, path):
    with open(path, "w") as f:
        json.dump(obj, f, indent=1, sort_keys=True)


def load_rules(path=None):
    return load_json(path or os.path.join(HERE, "gate.json"))


def json_objects(text):
    """Every top-level JSON object in a CLI output (the CLI prints one object per command)."""
    dec, i, out = json.JSONDecoder(), 0, []
    while i < len(text):
        j = text.find("{", i)
        if j < 0:
            break
        try:
            o, k = dec.raw_decode(text, j)
        except ValueError:
            i = j + 1
            continue
        out.append(o)
        i = k
    return out


# ---------------------------------------------------------------- rows

def hotel_numbers(score, rules):
    """score.py score output -> {hotel/<trade>/<measure>/<field>: value}."""
    out = {}
    fields = rules["hotel"]["fields"]
    for trade, measures in sorted(score.get("trades", {}).items()):
        for measure, m in sorted(measures.items()):
            if not isinstance(m, dict) or not m.get("reference"):
                continue  # nothing to find: no number to hold on
            for f in fields:
                if isinstance(m.get(f), (int, float)):
                    out[f"hotel/{trade}/{measure}/{f}"] = float(m[f])
    return out


def tree_totals(tree):
    """bim.tree object -> {(trade, category): count} summed over levels."""
    c = {}
    for lv in tree.get("levels", []):
        for t in lv.get("trades", []):
            for k in t.get("categories", []):
                key = (t.get("name"), k.get("name"))
                c[key] = c.get(key, 0) + int(k.get("count", 0))
    return c


def set_numbers(name, tree, log_text, report, rules):
    """One small set's numbers: tree counts, job log lines and the job report's left-out MEP pieces."""
    out = {}
    totals = tree_totals(tree) if tree else {}
    for metric, spec in rules["sets"]["metrics"].items():
        v = None
        if "tree" in spec:
            v = sum(totals.get(tuple(p), 0) for p in spec["tree"]) if tree else None
        elif "log" in spec:
            hits = re.findall(spec["log"], log_text or "")
            v = sum(int(h) for h in hits) if hits else (0 if log_text else None)
        elif "left_out" in spec:
            if report is not None:
                lo = (report.get("placement") or {}).get("left_out") or []
                v = sum(int(x.get("count", 0)) for x in lo if x.get("what") in spec["left_out"])
        if v is not None:
            out[f"sets/{name}/{metric}"] = float(v)
    for metric, spec in rules["sets"]["metrics"].items():
        if "share" in spec:  # percent of part in part + rest, e.g. devices not placed of all devices read
            part, rest = (out.get(f"sets/{name}/{k}") for k in spec["share"])
            if part is not None and rest is not None:
                out[f"sets/{name}/{metric}"] = round(100.0 * part / (part + rest), 1) if part + rest else 0.0
    return out


def job_report(job_out_text):
    """The job.report object (the one with 'inventory' or 'not_built') from run-job.sh's job.out."""
    for o in json_objects(job_out_text or ""):
        if isinstance(o, dict) and ("inventory" in o or "not_built" in o or "completeness" in o):
            return o
    return None


# ---------------------------------------------------------------- compare

def worse(metric, old, new, rules):
    """How much worse new is than old, in the unit of its threshold, and the threshold. None when not comparable."""
    if metric.startswith("hotel/"):
        return old - new, rules["hotel"]["drop_points"], "points"
    if metric.startswith("sets/"):
        s = rules["sets"]
        spec = s["metrics"].get(metric.rsplit("/", 1)[-1], {})
        sign = -1.0 if spec.get("better", "higher") == "lower" else 1.0
        d = sign * (old - new)  # > 0 = worse
        if spec.get("record"):
            return d, float("inf"), "count, recorded only"
        if "share" in spec:
            return d, s["share_drop_points"], "points"
        if abs(old) < s["min_base"]:
            return d, s["min_base_abs"], "count"
        return 100.0 * d / abs(old), s["drop_pct"], "%"
    return None


def compare(old, new, rules, only=None):
    """Return (held, lines). held = [(metric, old, new, worse_by, unit)] past threshold. Metrics only in new are reported, never held."""
    held, lines = [], []
    for m in sorted(set(old) | set(new)):
        if only is not None and not any(fnmatch.fnmatchcase(m, p) for p in only):
            continue
        if m not in new:
            if m.startswith("sets/") and rules["sets"]["metrics"].get(m.rsplit("/", 1)[-1], {}).get("record"):
                lines.append(f"gone  {m}: {old[m]:g} (recorded only)")
                continue
            held.append((m, old[m], None, None, "missing"))
            lines.append(f"HOLD  {m}: {old[m]:g} -> (missing: the check did not run or the number vanished)")
            continue
        if m not in old:
            lines.append(f"new   {m}: {new[m]:g}")
            continue
        w = worse(m, old[m], new[m], rules)
        if w is None:
            continue
        by, limit, unit = w
        tag = "HOLD " if by > limit + 1e-9 else ("worse" if by > 1e-9 else ("better" if by < -1e-9 else "same "))
        if tag == "HOLD ":
            held.append((m, old[m], new[m], by, unit))
        if tag != "same ":
            lines.append(f"{tag} {m}: {old[m]:g} -> {new[m]:g} ({-by:+.1f} {unit}, limit {limit:g})")
    return held, lines


# ---------------------------------------------------------------- batch structure

def git(repo, *a):
    return subprocess.run(["git", "-C", repo, *a], capture_output=True, text=True, check=True).stdout.strip()


def branch_ref(repo, b):
    for r in (f"refs/heads/{b}", f"refs/remotes/hub/{b}", f"refs/remotes/s2hub/{b}", f"refs/remotes/origin/{b}"):
        if subprocess.run(["git", "-C", repo, "rev-parse", "-q", "--verify", r], capture_output=True).returncode == 0:
            return r
    return None


def is_ancestor(repo, a, b):
    return subprocess.run(["git", "-C", repo, "merge-base", "--is-ancestor", a, b], capture_output=True).returncode == 0


def commit_branch(repo, sha, branches, refs):
    """Which batch branch a first-parent commit of the batch brings in: a merge names it or has its tip as
    second parent; a cherry-pick -x names its source commit. Batch fixes (fmt, clippy, test expectations) -> None."""
    parents = git(repo, "rev-list", "--parents", "-n", "1", sha).split()[1:]
    msg = git(repo, "log", "-1", "--format=%B", sha)
    if len(parents) >= 2:
        for b in branches:
            r = refs.get(b)
            if r and (git(repo, "rev-parse", r) == parents[1] or is_ancestor(repo, parents[1], r)):
                return b
        subj = msg.splitlines()[0] if msg else ""
        for b in sorted(branches, key=len, reverse=True):
            if re.search(r"(?<![\w-])" + re.escape(b) + r"(?![\w-])", subj):
                return b
        return None
    for src in re.findall(r"\(cherry picked from commit ([0-9a-f]{7,40})\)", msg):
        for b in branches:
            r = refs.get(b)
            if r and subprocess.run(["git", "-C", repo, "cat-file", "-e", src + "^{commit}"], capture_output=True).returncode == 0 \
                    and is_ancestor(repo, src, r):
                return b
    return None


def bounds(repo, base, head, branches):
    """[(branch, commit)] in landing order: commit = the batch state just after that branch's last commit.
    The last branch's state is the batch head (it carries the batch fixes). Commits of no branch are listed as ('', sha)
    so the caller can see them; they never end a bisect step on their own."""
    refs = {b: branch_ref(repo, b) for b in branches}
    commits = git(repo, "rev-list", "--first-parent", "--reverse", f"{base}..{head}").split()
    last, order, unknown = {}, [], []
    for i, c in enumerate(commits):
        b = commit_branch(repo, c, branches, refs)
        if b is None:
            unknown.append(c)
            continue
        if b not in last:
            order.append(b)
        last[b] = i
    out = [(b, commits[last[b]]) for b in order]
    if out:
        out[-1] = (out[-1][0], commits[-1] if commits else head)
    return out, unknown


def next_probe(n, good, bad, skipped):
    """Prefix bisect over n states (0..n-1; state -1 = base, known good; state n-1 = batch head, known bad).
    good < bad. Returns the index to try next, or None when bad is the first bad state (good + 1 == bad,
    or every state between them could not be built)."""
    cand = [i for i in range(good + 1, bad) if i not in skipped]
    if not cand:
        return None
    mid = (good + bad) // 2
    return min(cand, key=lambda i: (abs(i - mid), i))


# ---------------------------------------------------------------- declared drops

DECL = re.compile(r"(?im)^\s*[-*]?\s*EXPECTED DROP:\s*(?P<what>.+?)\s+(?:--|—|because)\s+(?P<why>\S.*)$")


def declared(done_text, metrics):
    """The metrics (of those given) a DONE.md declares as an expected drop, each with its reason.
    Form: `EXPECTED DROP: <metric glob>[, <glob>...] -- <why>` (or an em dash, or 'because'). No reason, no pass."""
    out = {}
    for m in DECL.finditer(done_text or ""):
        globs = [g.strip().strip("`") for g in m.group("what").split(",") if g.strip()]
        why = m.group("why").strip()
        for metric in metrics:
            if any(fnmatch.fnmatchcase(metric, g) for g in globs):
                out.setdefault(metric, why)
    return out


# ---------------------------------------------------------------- scoreboard

FIXED = ["date", "batch", "commit", "status", "note"]


def board_read(path):
    if not os.path.exists(path):
        return [], []
    with open(path) as f:
        lines = [l.rstrip("\n") for l in f if l.strip()]
    if not lines:
        return [], []
    head = lines[0].split("\t")
    rows = [dict(zip(head, l.split("\t"))) for l in lines[1:]]
    return head, rows


def board_append(path, batch, commit, status, numbers, note=""):
    head, rows = board_read(path)
    metrics = sorted(set(h for h in head if h not in FIXED) | set(numbers))
    head = FIXED + metrics
    row = {"date": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "batch": batch, "commit": commit,
           "status": status, "note": note.replace("\t", " ").replace("\n", " ")}
    row.update({k: f"{v:g}" for k, v in numbers.items()})
    rows.append(row)
    tmp = path + ".tmp"
    with open(tmp, "w") as f:
        f.write("\t".join(head) + "\n")
        for r in rows:
            f.write("\t".join(r.get(h, "") for h in head) + "\n")
    os.replace(tmp, path)


def board_last(path, statuses=("accepted", "baseline")):
    """The last accepted (or baseline) row: (commit, {metric: value})."""
    _, rows = board_read(path)
    for r in reversed(rows):
        if r.get("status") in statuses:
            nums = {k: float(v) for k, v in r.items() if k not in FIXED and v not in ("", None)}
            return r.get("commit"), nums
    return None, {}


# ---------------------------------------------------------------- held-branch notes

def held_note(branch, batch, base, head, probe, held_lines, qid):
    t = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    return (f"# MERGE-BLOCKED - {branch}{' (' + qid + ')' if qid else ''}, score gate, batch {batch}, {t}\n\n"
            f"Held by the merge-batch score gate (~/merger/scoregate): the batch lowered measured numbers past the gate's\n"
            f"limits, and the bisect over the batch's branches put the first drop at this branch.\n"
            f"Batch base {base}, batch head {head}; the state just after this branch: {probe}.\n\n"
            "Numbers (last accepted row -> with this branch):\n```\n" + "\n".join(held_lines) + "\n```\n\n"
            "If the drop is intended, say so in DONE.md with a line\n"
            "`EXPECTED DROP: <metric>[, <metric>...] -- <why>` (metric names as above; * globs allowed) and the gate lets it through.\n")


def rework_ticket(branch, qid, held_lines):
    return (f"TITLE: make {branch} keep the batch score (the merge-batch score gate held it: measured numbers dropped)\n"
            f"ORIGINAL: {qid or '?'} {branch}\n"
            f"BASE: branch {branch} (merge current next into it first)\n"
            "TYPE: patch\nSIZE: small\n"
            "KEEP: everything else in the branch.\n"
            "MUST:\n"
            "1. The numbers below come back within the gate's limits (hotel: 2 points; small sets: 10 %) on current next + this branch,\n"
            "   measured with ~/merger/scoregate/scoregate.sh row <commit> on S2; or, if the drop is right, DONE.md states it with an\n"
            "   `EXPECTED DROP: <metric> -- <why>` line. First failure:\n" + "".join(f"   {l}\n" for l in held_lines) +
            "DONE WHEN: the merger batch includes it and the score gate passes it - so it is queued again automatically.\n")


# ---------------------------------------------------------------- CLI

def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sp = p.add_subparsers(dest="cmd", required=True)
    a = sp.add_parser("row", help="one build's numbers")
    a.add_argument("--rules"); a.add_argument("--out", required=True)
    a.add_argument("--hotel", help="score.json of the hotel job")
    a.add_argument("--set", nargs=2, action="append", default=[], metavar=("NAME", "DIR"),
                   help="a set's run-job.sh out dir (tree.json, job.err, job.out)")
    a = sp.add_parser("compare"); a.add_argument("--rules"); a.add_argument("old"); a.add_argument("new")
    a.add_argument("--only", nargs="*"); a.add_argument("--json")
    a = sp.add_parser("last"); a.add_argument("board"); a.add_argument("--out", required=True)
    a = sp.add_parser("append"); a.add_argument("board"); a.add_argument("--batch", required=True)
    a.add_argument("--commit", required=True); a.add_argument("--status", required=True)
    a.add_argument("--row", required=True); a.add_argument("--note", default="")
    a = sp.add_parser("bounds"); a.add_argument("repo"); a.add_argument("base"); a.add_argument("head")
    a.add_argument("branches", nargs="+")
    a = sp.add_parser("probe"); a.add_argument("n", type=int); a.add_argument("good", type=int); a.add_argument("bad", type=int)
    a.add_argument("--skipped", nargs="*", type=int, default=[])
    a = sp.add_parser("declared"); a.add_argument("done"); a.add_argument("metrics", nargs="+")
    a = sp.add_parser("held"); a.add_argument("--branch", required=True); a.add_argument("--batch", required=True)
    a.add_argument("--base", required=True); a.add_argument("--head", required=True); a.add_argument("--probe", required=True)
    a.add_argument("--compare-json", required=True); a.add_argument("--qid", default="")
    a.add_argument("--note-out", required=True); a.add_argument("--ticket-out", required=True)
    o = p.parse_args(argv)

    if o.cmd == "row":
        rules = load_rules(o.rules); nums = {}
        if o.hotel:
            nums.update(hotel_numbers(load_json(o.hotel), rules))
        for name, d in o.set:
            tree = None
            tp = os.path.join(d, "tree.json")
            if os.path.exists(tp):
                objs = json_objects(read_text(tp))
                tree = next((x for x in objs if isinstance(x, dict) and "levels" in x), None)
            log = read_text(os.path.join(d, "job.err"), "replace") if os.path.exists(os.path.join(d, "job.err")) else None
            rep = job_report(read_text(os.path.join(d, "job.out"), "replace")) if os.path.exists(os.path.join(d, "job.out")) else None
            nums.update(set_numbers(name, tree, log, rep, rules))
        dump_json(nums, o.out)
        print(f"{len(nums)} numbers -> {o.out}")
    elif o.cmd == "compare":
        rules = load_rules(o.rules)
        held, lines = compare(load_json(o.old), load_json(o.new), rules, o.only)
        print("\n".join(lines) if lines else "no number moved")
        print(f"VERDICT {'HOLD' if held else 'PASS'} ({len(held)} past the limits)")
        if o.json:
            dump_json({"held": [list(h) for h in held], "lines": [l for l in lines if l.startswith("HOLD")]}, o.json)
        return 2 if held else 0
    elif o.cmd == "last":
        c, nums = board_last(o.board)
        if c is None:
            print("none"); return 1
        dump_json(nums, o.out); print(c)
    elif o.cmd == "append":
        board_append(o.board, o.batch, o.commit, o.status, load_json(o.row), o.note)
    elif o.cmd == "bounds":
        out, unknown = bounds(o.repo, o.base, o.head, o.branches)
        for b, c in out:
            print(f"{b}\t{c}")
        for c in unknown:
            print(f"#batch-commit\t{c}", file=sys.stderr)
        missing = [b for b in o.branches if b not in {x for x, _ in out}]
        if missing:
            print("#not-in-batch\t" + " ".join(missing), file=sys.stderr)
    elif o.cmd == "probe":
        r = next_probe(o.n, o.good, o.bad, set(o.skipped))
        print("done" if r is None else r)
    elif o.cmd == "declared":
        txt = read_text(o.done) if os.path.exists(o.done) else ""
        d = declared(txt, o.metrics)
        for m, why in d.items():
            print(f"{m}\t{why}")
        return 0 if d and set(d) == set(o.metrics) else 1
    elif o.cmd == "held":
        cj = load_json(o.compare_json)
        lines = cj.get("lines", [])
        write_text(o.note_out, held_note(o.branch, o.batch, o.base, o.head, o.probe, lines, o.qid))
        write_text(o.ticket_out, rework_ticket(o.branch, o.qid, lines))
    return 0


if __name__ == "__main__":
    sys.exit(main())
