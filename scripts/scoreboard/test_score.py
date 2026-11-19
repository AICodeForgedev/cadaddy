"""Tests of the fresh-job scoreboard (Q6831), synthetic dumps only.

    python3 -I -m unittest discover -s scripts/scoreboard -p 'test_*.py'
"""
import contextlib
import importlib.util
import io
import json
import os
import tempfile
import unittest

_SPEC = importlib.util.spec_from_file_location("scoreboard_score", os.path.join(os.path.dirname(os.path.abspath(__file__)), "score.py"))
score = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(score)

RULES = score.load_rules()


def wall(x0, y0, x1, y1, level="Floor A", h=120.0, t=6.0):
    """A wall piece's dump row: bounding box of a straight wall of thickness t from (x0,y0) to (x1,y1)."""
    if abs(y1 - y0) < abs(x1 - x0):
        bb = [min(x0, x1), y0 - t / 2, 0.0, max(x0, x1), y0 + t / 2, h]
    else:
        bb = [x0 - t / 2, min(y0, y1), 0.0, x0 + t / 2, max(y0, y1), h]
    return {"qk": "wall", "bb": bb, "level": level}


def pipe(a, b, system="CW", level="Floor A", r=1.0):
    """A straight pipe's box: its run plus the pipe radius across it (not past its ends)."""
    pad = [0.0 if abs(b[i] - a[i]) > 1e-9 else r for i in range(3)]
    bb = [min(a[i], b[i]) - pad[i] for i in range(3)] + [max(a[i], b[i]) + pad[i] for i in range(3)]
    return {"qk": "pipe", "bb": bb, "level": level, "system": system}


def stick(a, b, level="Floor A"):
    d = pipe(a, b, level=level)
    d.update(qk="conduit", atom="conduit", start=",".join(map(str, a)), end=",".join(map(str, b)))
    del d["system"]
    return d


def device(x, y, z=18.0, level="Floor A"):
    return {"qk": "device", "bb": [x - 1, y - 2, z - 2, x + 1, y + 2, z + 2], "level": level}


def ceiling(x0, y0, x1, y1, z=108.0, level="Floor A", outline=None):
    d = {"qk": "ceiling", "bb": [x0, y0, z, x1, y1, z], "level": level}
    if outline:
        d["outline"] = outline
    return d


def cut(a, b, at):
    """Pieces of the straight run a-b cut at the fractions `at`."""
    fr = [0.0] + list(at) + [1.0]
    return [([a[i] + (b[i] - a[i]) * f0 for i in range(len(a))], [a[i] + (b[i] - a[i]) * f1 for i in range(len(a))]) for f0, f1 in zip(fr, fr[1:])]


def rows(objs):
    return {f"h{n}": o for n, o in enumerate(objs)}


class Work:
    def __init__(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = self.tmp.name

    def file(self, name, data):
        p = os.path.join(self.dir, name)
        with open(p, "w", encoding="utf-8") as fh:
            if isinstance(data, str):
                fh.write(data)
            else:
                json.dump(data, fh)
        return p

    def tc(self, name, counts):
        return self.file(name, "".join(f"{lv}\t{t}\t{c}\t{n}\tx\n" for (lv, t, c), n in counts.items()))

    def refs(self):
        return os.path.join(self.dir, "refs")


def kind_row(res, kind, level="Floor A"):
    rs = [r for r in res["kinds"] if r["kind"] == kind and r["level"] == level]
    return rs[0] if rs else None


def score_pair(ref_objs, fresh_objs, ref_tc=None, fresh_tc=None):
    w = Work()
    rd = w.file("ref.json", rows(ref_objs))
    fd = w.file("fresh.json", rows(fresh_objs))
    rt = w.tc("ref.tsv", ref_tc or {})
    ft = w.tc("fresh.tsv", fresh_tc or {})
    score.freeze(w.refs(), "ref-a", "abc123", "2026-01-01", rd, rt)
    res = score.score_build(w.refs(), fd, ft, RULES, label="build")
    w.tmp.cleanup()
    return res


class LengthMatching(unittest.TestCase):
    def test_wall_cut_in_five_scores_the_same_as_uncut(self):
        whole = [wall(3, 0, 403, 0)]
        five = [wall(a[0], 0, b[0], 0) for a, b in cut([3.0], [403.0], [0.13, 0.31, 0.58, 0.77])]
        self.assertEqual(len(five), 5)
        uncut = kind_row(score_pair(whole, whole), "wall")
        fresh_cut = kind_row(score_pair(whole, five), "wall")
        ref_cut = kind_row(score_pair(five, whole), "wall")
        self.assertEqual(uncut["pct"], 100.0)
        for r in (fresh_cut, ref_cut):
            for f in ("reference", "fresh", "matched", "missed", "extra", "pct"):
                self.assertEqual(r[f], uncut[f], f)

    def test_wall_matched_on_its_base_line_whatever_its_height(self):
        k = kind_row(score_pair([wall(0, 0, 240, 0, h=0.0)], [wall(0, 2, 240, 2, h=124.8)]), "wall")
        self.assertEqual((k["matched"], k["extra"], k["pct"]), (20.0, 0.0, 100.0))

    def test_diagonal_run_cut_scores_the_same(self):
        a, b = [0.0, 0.0, 100.0], [300.0, 170.0, 100.0]
        whole = [stick(a, b)]
        pieces = [stick(p, q) for p, q in cut(a, b, [0.21, 0.5, 0.66])]
        r0 = kind_row(score_pair(whole, whole), "conduit_stick")
        r1 = kind_row(score_pair(whole, pieces), "conduit_stick")
        self.assertEqual(r0["pct"], 100.0)
        self.assertEqual((r1["matched"], r1["extra"], r1["pct"]), (r0["matched"], r0["extra"], r0["pct"]))
        self.assertAlmostEqual(r0["reference"], (300 ** 2 + 170 ** 2) ** 0.5 / 12, delta=0.6)

    def test_doubled_pipe_lowers_the_score(self):
        ref = [pipe([0, 0, 100], [480, 0, 100]), pipe([0, 120, 100], [480, 120, 100])]
        doubled = ref + [pipe([0, 0, 100], [480, 0, 100]), pipe([0, 120, 100], [480, 120, 100])]
        tc_ref = {("Floor A", "Plumbing", "Pipe"): 2}
        tc_dbl = {("Floor A", "Plumbing", "Pipe"): 4}
        once = score_pair(ref, ref, tc_ref, tc_ref)
        twice = score_pair(ref, doubled, tc_ref, tc_dbl)
        k1, k2 = kind_row(once, "pipe"), kind_row(twice, "pipe")
        self.assertEqual(k1["pct"], 100.0)
        self.assertEqual(k2["found_pct"], 100.0)
        self.assertEqual(k2["extra"], k2["reference"])
        self.assertEqual(k2["pct"], 50.0)
        self.assertLess(twice["trades"]["Plumbing"]["length_ft"]["pct"], once["trades"]["Plumbing"]["length_ft"]["pct"])
        self.assertEqual(twice["trades"]["Plumbing"]["count"]["extra"], 2)
        self.assertEqual(twice["trades"]["Plumbing"]["count"]["pct"], 50.0)

    def test_run_off_the_line_is_missed_and_extra(self):
        ref = [pipe([0, 0, 100], [480, 0, 100])]
        off = [pipe([0, 40, 100], [480, 40, 100])]
        k = kind_row(score_pair(ref, off), "pipe")
        self.assertEqual(k["matched"], 0)
        self.assertEqual(k["missed"], 40.0)
        self.assertEqual(k["extra"], 40.0)

    def test_partly_built_run(self):
        ref = [pipe([0, 0, 100], [480, 0, 100])]
        half = [pipe([0, 2, 100], [240, 2, 100])]
        k = kind_row(score_pair(ref, half), "pipe")
        self.assertEqual((k["matched"], k["missed"], k["extra"], k["found_pct"]), (20.0, 20.0, 0.0, 50.0))

    def test_trade_from_rules_data(self):
        res = score_pair([pipe([0, 0, 100], [240, 0, 100], system="FP-WET")], [])
        self.assertIn("Fire Protection", res["trades"])
        self.assertNotIn("Plumbing", res["trades"])


class PointsAndAreas(unittest.TestCase):
    def test_doubled_device_is_extra(self):
        ref = [device(10, 10), device(100, 10)]
        res = score_pair(ref, ref + [device(10.5, 10)])
        k = kind_row(res, "device")
        self.assertEqual((k["matched"], k["missed"], k["extra"]), (2, 0, 1))
        self.assertEqual(k["found_pct"], 100.0)
        self.assertAlmostEqual(k["pct"], 66.7)

    def test_device_too_high_is_missed(self):
        k = kind_row(score_pair([device(10, 10, z=18)], [device(10, 10, z=48)]), "device")
        self.assertEqual((k["matched"], k["missed"], k["extra"]), (0, 1, 1))

    def test_ceiling_cut_in_pieces_scores_as_whole(self):
        whole = [ceiling(0, 0, 240, 180)]
        pieces = [ceiling(0, 0, 97, 180), ceiling(97, 0, 240, 64), ceiling(97, 64, 240, 180)]
        a, b = kind_row(score_pair(whole, whole), "ceiling"), kind_row(score_pair(whole, pieces), "ceiling")
        self.assertEqual(a["pct"], 100.0)
        self.assertEqual((b["matched"], b["extra"], b["pct"]), (a["matched"], a["extra"], a["pct"]))
        self.assertEqual(a["reference"], 300.0)

    def test_doubled_ceiling_and_outline(self):
        ell = [[0, 0], [240, 0], [240, 120], [120, 120], [120, 240], [0, 240]]
        ref = [ceiling(0, 0, 240, 240, outline=ell)]
        k = kind_row(score_pair(ref, ref + ref), "ceiling")
        self.assertEqual(k["reference"], 300.0)
        self.assertEqual(k["extra"], 300.0)
        self.assertEqual(k["pct"], 50.0)
        box = kind_row(score_pair(ref, [ceiling(0, 0, 240, 240)]), "ceiling")
        self.assertEqual(box["extra"], 100.0)


class FrozenReference(unittest.TestCase):
    def setUp(self):
        self.w = Work()
        self.addCleanup(self.w.tmp.cleanup)
        self.ref = self.w.file("ref.json", rows([wall(0, 0, 240, 0), device(10, 10)]))
        self.tc = self.w.tc("ref.tsv", {("Floor A", "Architecture", "Walls"): 1})
        self.fresh = self.w.file("fresh.json", rows([wall(0, 0, 240, 0)]))
        score.freeze(self.w.refs(), "ref-a", "aaa111", "2026-01-01", self.ref, self.tc)

    def test_score_names_its_reference(self):
        res = score.score_build(self.w.refs(), self.fresh, self.tc, RULES)
        self.assertEqual(res["reference"], {"name": "ref-a", "model_sha": "aaa111", "date": "2026-01-01"})

    def test_reference_does_not_move_when_the_source_dump_changes(self):
        before = score.score_build(self.w.refs(), self.fresh, self.tc, RULES)
        # The golden builder rewrites its own dump; the frozen copy is untouched.
        with open(self.ref, "w", encoding="utf-8") as fh:
            json.dump(rows([wall(0, 50, 240, 50)]), fh)
        after = score.score_build(self.w.refs(), self.fresh, self.tc, RULES)
        self.assertEqual(before["trades"], after["trades"])

    def test_tampered_frozen_copy_is_refused(self):
        p = os.path.join(self.w.refs(), "ref-a", "dump.json")
        os.chmod(p, 0o644)
        with open(p, "w", encoding="utf-8") as fh:
            json.dump({}, fh)
        with self.assertRaises(score.ScoreError):
            score.score_build(self.w.refs(), self.fresh, self.tc, RULES)

    def test_reference_is_never_replaced(self):
        with self.assertRaises(score.ScoreError):
            score.freeze(self.w.refs(), "ref-a", "bbb222", "2026-02-01", self.ref, self.tc)

    def test_compare_refuses_two_references(self):
        new_ref = self.w.file("ref2.json", rows([wall(0, 0, 240, 0)]))
        score.freeze(self.w.refs(), "ref-b", "bbb222", "2026-02-01", new_ref, self.tc, make_current=False)
        a = score.score_build(self.w.refs(), self.fresh, self.tc, RULES, ref_name="ref-a")
        b = score.score_build(self.w.refs(), self.fresh, self.tc, RULES, ref_name="ref-b")
        with self.assertRaises(score.ScoreError):
            score.compare_lines(a, b)
        self.assertTrue(any("Architecture" in line for line in score.compare_lines(a, a)))

    def test_adopt_prints_both_rows_then_switches(self):
        new_ref = self.w.file("ref2.json", rows([wall(0, 0, 240, 0)]))
        out = io.StringIO()
        old, new = score.adopt(self.w.refs(), "ref-b", "bbb222", "2026-02-01", new_ref, self.tc, self.fresh, self.tc, RULES, "build-x", out=out)
        text = out.getvalue()
        self.assertIn("ref ref-a", text)
        self.assertIn("ref ref-b", text)
        self.assertEqual(old["trades"]["Electrical"]["position"]["missed"], 1)
        self.assertNotIn("Electrical", new["trades"])
        self.assertEqual(score.current_name(self.w.refs()), "ref-b")
        with open(os.path.join(self.w.refs(), "ADOPTIONS.jsonl"), encoding="utf-8") as fh:
            rec = json.loads(fh.readline())
        self.assertEqual((rec["adopted"], rec["replaced"]), ("ref-b", "ref-a"))

    def test_command_line_score(self):
        out_json = os.path.join(self.w.dir, "s.json")
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            rc = score.main(["score", "--refs", self.w.refs(), "--dump", self.fresh, "--tc", self.tc, "--out", out_json, "--label", "b1"])
        self.assertEqual(rc, 0)
        self.assertIn("reference ref-a", buf.getvalue())
        with open(out_json, encoding="utf-8") as fh:
            self.assertEqual(json.load(fh)["label"], "b1")


class ExpectedTable(unittest.TestCase):
    def test_made_up_table(self):
        w = Work()
        self.addCleanup(w.tmp.cleanup)
        dump = w.file("fresh.json", rows([device(10, 10), device(50, 10), device(90, 10, level="Floor B"),
                                          pipe([0, 0, 100], [240, 0, 100]), pipe([0, 0, 100], [240, 0, 100]),
                                          ceiling(0, 0, 120, 120)]))
        tc = w.tc("fresh.tsv", {("Floor A", "Electrical", "Receptacles"): 2})
        exp = w.file("expected.tsv", "level\tkind\tcount\tquantity\n"
                     "# made-up expectations\n"
                     "Floor A\tdevice\t2\t\n"
                     "*\tdevice\t4\t\n"
                     "Floor A\tpipe\t1\t20\n"
                     "Floor A\tceiling\t1\t100\n"
                     "Floor A\ttree:Electrical/Receptacles\t3\t\n")
        res = score.score_table(exp, dump, tc, RULES)
        by = {(r["level"], r["kind"]): r for r in res["rows"]}
        self.assertEqual(by[("Floor A", "device")]["count"]["pct"], 100.0)
        self.assertEqual(by[("*", "device")]["count"]["missed"], 1)
        p = by[("Floor A", "pipe")]
        self.assertEqual((p["count"]["extra"], p["quantity"]["extra"], p["quantity"]["pct"]), (1.0, 20.0, 50.0))
        self.assertEqual(by[("Floor A", "ceiling")]["quantity"]["pct"], 100.0)
        self.assertEqual(by[("Floor A", "tree:Electrical/Receptacles")]["count"]["missed"], 1)
        self.assertEqual(res["count_total"]["extra"], 1.0)

    def test_bad_table_is_an_error(self):
        w = Work()
        self.addCleanup(w.tmp.cleanup)
        exp = w.file("expected.tsv", "kind\tcount\ndevice\t2\n")
        dump = w.file("fresh.json", {})
        with self.assertRaises(score.ScoreError):
            score.score_table(exp, dump, None, RULES)


if __name__ == "__main__":
    unittest.main()
