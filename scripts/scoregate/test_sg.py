"""Tests for the merge-batch score gate (synthetic rows, dumps and git repos only).
Run: python3 -I -m unittest discover -s scripts/scoregate -p 'test_*.py'"""
import json, os, shutil, subprocess, sys, tempfile, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sg  # noqa: E402

RULES = sg.load_rules()
SG = [sys.executable, "-I", os.path.join(os.path.dirname(os.path.abspath(__file__)), "sg.py")]


def measure(ref, matched, extra=0.0):
    return {"reference": ref, "fresh": matched + extra, "matched": matched, "missed": ref - matched, "extra": extra,
            "pct": round(100.0 * matched / (ref + extra), 1), "found_pct": round(100.0 * matched / ref, 1)}


class Compare(unittest.TestCase):
    def test_a_drop_of_more_than_two_points_holds_the_batch(self):
        old = {"hotel/Trade A/position/pct": 40.0}
        held, _ = sg.compare(old, {"hotel/Trade A/position/pct": 37.9}, RULES)
        self.assertEqual([h[0] for h in held], ["hotel/Trade A/position/pct"])

    def test_two_points_or_less_passes(self):
        old = {"hotel/Trade A/position/pct": 40.0, "hotel/Trade A/count/pct": 50.0}
        held, lines = sg.compare(old, {"hotel/Trade A/position/pct": 38.0, "hotel/Trade A/count/pct": 49.5}, RULES)
        self.assertEqual(held, [])
        self.assertTrue(any(l.startswith("worse") for l in lines))

    def test_a_rise_never_holds(self):
        held, _ = sg.compare({"hotel/T/length_ft/pct": 10.0}, {"hotel/T/length_ft/pct": 60.0}, RULES)
        self.assertEqual(held, [])

    def test_set_count_more_than_ten_percent_worse_holds(self):
        old = {"sets/setA/walls": 100.0, "sets/setA/rooms": 40.0}
        held, _ = sg.compare(old, {"sets/setA/walls": 89.0, "sets/setA/rooms": 37.0}, RULES)
        self.assertEqual([h[0] for h in held], ["sets/setA/walls"])  # rooms -7.5 % passes

    def test_a_not_placed_share_that_rises_holds(self):
        old = {"sets/setA/devices_not_placed_share": 15.0}
        held, _ = sg.compare(old, {"sets/setA/devices_not_placed_share": 20.5}, RULES)
        self.assertEqual(len(held), 1)
        held, _ = sg.compare(old, {"sets/setA/devices_not_placed_share": 19.0}, RULES)
        self.assertEqual(held, [])
        held, _ = sg.compare(old, {"sets/setA/devices_not_placed_share": 2.0}, RULES)
        self.assertEqual(held, [])

    def test_more_devices_read_is_not_a_drop(self):
        # the job finds 40 more devices: 40 more placed... and 15 more it cannot place. Not a regression.
        def row(placed, not_placed):
            return sg.set_numbers("s", None, f"devices onto the plans: {placed} placed, {not_placed} not placeable\n", None, RULES)
        held, lines = sg.compare(row(209, 39), row(249, 54), RULES)
        self.assertEqual(held, [], lines)
        self.assertTrue(any("recorded only" in l for l in lines))
        held, _ = sg.compare(row(209, 39), row(160, 88), RULES)  # placed falls, share jumps: held on both
        self.assertEqual({h[0] for h in held}, {"sets/s/devices_placed", "sets/s/devices_not_placed_share"})

    def test_small_counts_compare_by_absolute_change(self):
        held, _ = sg.compare({"sets/s/doors": 2.0}, {"sets/s/doors": 1.0}, RULES)
        self.assertEqual(held, [])  # 1 of 2 is -50 % but only one door
        held, _ = sg.compare({"sets/s/doors": 3.0}, {"sets/s/doors": 0.0}, RULES)
        self.assertEqual(len(held), 1)

    def test_a_number_that_vanishes_holds(self):
        held, _ = sg.compare({"hotel/T/count/pct": 50.0, "sets/s/walls": 30.0}, {"hotel/T/count/pct": 50.0}, RULES)
        self.assertEqual([h[0] for h in held], ["sets/s/walls"])

    def test_a_new_number_is_reported_not_held(self):
        held, lines = sg.compare({}, {"hotel/T/count/pct": 1.0}, RULES)
        self.assertEqual(held, [])
        self.assertTrue(lines[0].startswith("new"))

    def test_only_limits_the_compare_to_the_held_numbers(self):
        old = {"hotel/A/count/pct": 50.0, "hotel/B/count/pct": 50.0}
        new = {"hotel/A/count/pct": 40.0, "hotel/B/count/pct": 40.0}
        held, _ = sg.compare(old, new, RULES, only=["hotel/B/*"])
        self.assertEqual([h[0] for h in held], ["hotel/B/count/pct"])

    def test_compare_exit_code(self):
        with tempfile.TemporaryDirectory() as d:
            a, b = os.path.join(d, "a.json"), os.path.join(d, "b.json")
            for path, v in ((a, 50.0), (b, 40.0)):
                with open(path, "w") as f:
                    json.dump({"hotel/T/count/pct": v}, f)
            self.assertEqual(subprocess.run(SG + ["compare", a, b], capture_output=True).returncode, 2)
            self.assertEqual(subprocess.run(SG + ["compare", a, a], capture_output=True).returncode, 0)


class Rows(unittest.TestCase):
    def test_hotel_numbers_from_a_score(self):
        score = {"trades": {"Trade A": {"count": measure(100, 80), "position": measure(50, 10, 10)},
                            "Trade B": {"count": {"reference": 0.0, "fresh": 3.0, "matched": 0.0, "missed": 0.0, "extra": 3.0, "pct": 0.0, "found_pct": 0.0}}}}
        n = sg.hotel_numbers(score, RULES)
        self.assertEqual(n["hotel/Trade A/count/pct"], 80.0)
        self.assertEqual(n["hotel/Trade A/position/pct"], round(100 * 10 / 60, 1))
        self.assertEqual(n["hotel/Trade A/position/found_pct"], 20.0)
        self.assertNotIn("hotel/Trade B/count/pct", n)  # nothing in the reference: nothing to hold on

    def test_set_numbers_from_tree_log_and_report(self):
        tree = {"levels": [
            {"name": "L1", "trades": [{"name": "Architecture", "categories": [{"name": "Walls", "count": 10}, {"name": "Doors", "count": 3}]},
                                      {"name": "Electrical", "categories": [{"name": "Conduit", "count": 4}, {"name": "Light Fixtures", "count": 6}]}]},
            {"name": "L2", "trades": [{"name": "Architecture", "categories": [{"name": "Walls", "count": 5}]},
                                      {"name": "Plumbing", "categories": [{"name": "Pipe", "count": 7}]}]}]}
        log = "x\n  devices onto the plans: 62 placed, 28 not placeable\ny\n"
        report = {"placement": {"left_out": [{"what": "mep_runs", "count": 17}, {"what": "other", "count": 5},
                                             {"what": "mep_runs", "count": 2}]}}
        n = sg.set_numbers("setA", tree, log, report, RULES)
        self.assertEqual(n["sets/setA/walls"], 15.0)
        self.assertEqual(n["sets/setA/doors"], 3.0)
        self.assertEqual(n["sets/setA/rooms"], 0.0)
        self.assertEqual(n["sets/setA/mep_runs"], 11.0)
        self.assertEqual(n["sets/setA/luminaires"], 6.0)
        self.assertEqual(n["sets/setA/devices_placed"], 62.0)
        self.assertEqual(n["sets/setA/devices_not_placed"], 28.0)
        self.assertEqual(n["sets/setA/mep_runs_left_out"], 19.0)
        self.assertEqual(n["sets/setA/devices_not_placed_share"], round(100 * 28 / 90, 1))
        self.assertEqual(n["sets/setA/mep_runs_left_out_share"], round(100 * 19 / 30, 1))

    def test_a_set_that_gave_no_model_has_no_numbers(self):
        self.assertEqual(sg.set_numbers("s", None, None, None, RULES), {})

    def test_json_objects_skips_log_text(self):
        objs = sg.json_objects('note {not json\n{"a": 1}\nmore\n{"b": {"c": 2}}')
        self.assertEqual(objs, [{"a": 1}, {"b": {"c": 2}}])


class Declared(unittest.TestCase):
    DONE = ("# DONE\n- EXPECTED DROP: hotel/Plumbing/count/*, sets/*/mep_runs -- doubled pipes removed, the extras were wrong\n"
            "EXPECTED DROP: hotel/Structure/*\n")

    def test_a_stated_drop_with_a_reason_is_let_through(self):
        d = sg.declared(self.DONE, ["hotel/Plumbing/count/pct", "sets/setA/mep_runs"])
        self.assertEqual(set(d), {"hotel/Plumbing/count/pct", "sets/setA/mep_runs"})
        self.assertIn("doubled pipes", d["sets/setA/mep_runs"])

    def test_no_reason_no_pass(self):
        self.assertEqual(sg.declared(self.DONE, ["hotel/Structure/count/pct"]), {})

    def test_other_numbers_are_not_covered(self):
        self.assertEqual(sg.declared(self.DONE, ["hotel/Electrical/position/pct"]), {})

    def test_em_dash_and_because(self):
        txt = "EXPECTED DROP: hotel/A/* — walls now cut\nEXPECTED DROP: sets/s/walls because overbuilt walls removed"
        self.assertEqual(len(sg.declared(txt, ["hotel/A/count/pct", "sets/s/walls"])), 2)


class Bisect(unittest.TestCase):
    def run_bisect(self, n, first_bad, unbuildable=()):
        good, bad, skipped, tries = -1, n - 1, set(), []
        while True:
            i = sg.next_probe(n, good, bad, skipped)
            if i is None:
                return bad, tries
            tries.append(i)
            if i in unbuildable:
                skipped.add(i)
            elif i >= first_bad:
                bad = i
            else:
                good = i

    def test_finds_the_first_branch_that_drops(self):
        for n in range(1, 9):
            for first in range(n):
                bad, tries = self.run_bisect(n, first)
                self.assertEqual(bad, first, (n, first))
                self.assertLessEqual(len(tries), 3)  # 8 branches: three rebuilds at most

    def test_an_unbuildable_state_is_skipped(self):
        bad, _ = self.run_bisect(5, 2, unbuildable={2})
        self.assertEqual(bad, 3)  # 2 cannot be told apart: the caller names 3 and lists 2 as suspect
        bad, _ = self.run_bisect(5, 1, unbuildable={2})
        self.assertEqual(bad, 1)


def read(path):
    with open(path) as f:
        return f.read()


def git(d, *a):
    return subprocess.run(["git", "-C", d, "-c", "user.name=t", "-c", "user.email=t@example.invalid", *a],
                          capture_output=True, text=True, check=True).stdout.strip()


class Bounds(unittest.TestCase):
    def test_branches_in_landing_order_through_picks_merges_and_batch_fixes(self):
        with tempfile.TemporaryDirectory() as d:
            git(d, "init", "-q", "-b", "trunk")

            def commit(name, msg):
                with open(os.path.join(d, name), "a") as f:
                    f.write(msg + "\n")
                git(d, "add", name)
                git(d, "commit", "-q", "-m", msg)
                return git(d, "rev-parse", "HEAD")

            base = commit("base.txt", "base")
            for b, files in (("fix-alpha", ["a1", "a2"]), ("fix-beta", ["b1"]), ("fix-gamma", ["g1"])):
                git(d, "checkout", "-q", "-b", b, base)
                for f in files:
                    commit(f, f"{b} {f}")
            git(d, "checkout", "-q", "trunk")
            for c in git(d, "rev-list", "--reverse", f"{base}..fix-alpha").split():
                git(d, "cherry-pick", "-x", c)
            git(d, "merge", "--no-ff", "-q", "-m", "Merge fix-gamma (batch)", "fix-gamma")
            git(d, "cherry-pick", "-x", "fix-beta")
            fix = commit("fmt.txt", "Batch fix: test expects the new value (fix-alpha)")
            out, unknown = sg.bounds(d, base, "trunk", ["fix-alpha", "fix-beta", "fix-gamma", "fix-not-in-batch"])
            self.assertEqual([b for b, _ in out], ["fix-alpha", "fix-gamma", "fix-beta"])
            first_parent = git(d, "rev-list", "--first-parent", "--reverse", f"{base}..trunk").split()
            self.assertEqual(out[0][1], first_parent[1])  # after alpha's second pick
            self.assertEqual(out[1][1], first_parent[2])  # the gamma merge
            self.assertEqual(out[2][1], fix)              # the last branch's state is the head, with the batch fixes
            self.assertEqual(unknown, [fix])


class Board(unittest.TestCase):
    def test_last_accepted_row_and_growing_columns(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "SCOREBOARD.tsv")
            self.assertEqual(sg.board_last(p), (None, {}))
            sg.board_append(p, "b0-base", "c0", "baseline", {"hotel/T/count/pct": 50.0})
            sg.board_append(p, "b1", "c1", "accepted", {"hotel/T/count/pct": 51.0, "sets/s/walls": 9.0})
            sg.board_append(p, "b2", "c2", "held", {"hotel/T/count/pct": 40.0, "sets/s/walls": 9.0}, note="held: fix-x\tat c")
            c, nums = sg.board_last(p)
            self.assertEqual(c, "c1")
            self.assertEqual(nums, {"hotel/T/count/pct": 51.0, "sets/s/walls": 9.0})
            head = read(p).splitlines()[0].split("\t")
            self.assertEqual(head[:5], sg.FIXED)
            self.assertEqual(len(read(p).splitlines()), 4)

    def test_held_note_and_ticket_name_the_branch_and_numbers(self):
        lines = ["HOLD  hotel/T/count/pct: 50 -> 40 (-10.0 points, limit 2)"]
        note = sg.held_note("fix-x", "mb-1", "aaa", "bbb", "ccc", lines, "Q1")
        self.assertIn("fix-x (Q1)", note)
        self.assertIn(lines[0], note)
        t = sg.rework_ticket("fix-x", "Q1", lines)
        for key in ("TITLE:", "ORIGINAL: Q1 fix-x", "BASE: branch fix-x", "MUST:", "DONE WHEN:"):
            self.assertIn(key, t)


FAKE_ROW = """import json, os, sys
table = json.load(open(os.environ["FAKE_TABLE"]))
sha, out = sys.argv[1], sys.argv[2]
if sha not in table:
    sys.exit(1)
with open(out, "w") as f:
    json.dump(table[sha], f)
"""


@unittest.skipUnless(shutil.which("bash") and subprocess.run(["bash", "-c", "[ ${BASH_VERSINFO[0]} -ge 4 ]"]).returncode == 0,
                     "needs bash 4+")
class GateFlow(unittest.TestCase):
    """scoregate.sh gate end to end on a synthetic batch, rows from a fake (no build, no job)."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        d = self.d = self.tmp.name
        self.repo = os.path.join(d, "repo")
        os.makedirs(self.repo)
        git(self.repo, "init", "-q", "-b", "trunk")

        def commit(name, msg):
            with open(os.path.join(self.repo, name), "a") as f:
                f.write(msg + "\n")
            git(self.repo, "add", name)
            git(self.repo, "commit", "-q", "-m", msg)
            return git(self.repo, "rev-parse", "HEAD")

        self.base = commit("base.txt", "base")
        for b in ("fix-alpha", "fix-beta", "fix-gamma"):
            git(self.repo, "checkout", "-q", "-b", b, self.base)
            commit(b + ".txt", b)
        git(self.repo, "checkout", "-q", "trunk")
        self.state = {}
        for b in ("fix-alpha", "fix-beta", "fix-gamma"):
            git(self.repo, "cherry-pick", "-x", b)
            self.state[b] = git(self.repo, "rev-parse", "HEAD")
        self.home = os.path.join(d, "home")
        os.makedirs(self.home)
        self.fake = os.path.join(d, "fake_row.py")
        with open(self.fake, "w") as f:
            f.write("#!" + sys.executable + "\n" + FAKE_ROW)
        os.chmod(self.fake, 0o755)

    def tearDown(self):
        self.tmp.cleanup()

    def gate(self, table, done=None):
        with open(os.path.join(self.d, "table.json"), "w") as f:
            json.dump(table, f)
        for b, text in (done or {}).items():
            os.makedirs(os.path.join(self.home, "finished", b), exist_ok=True)
            with open(os.path.join(self.home, "finished", b, "DONE.md"), "w") as f:
                f.write(text)
        env = dict(os.environ, HOME=self.home, SG_HOME=os.path.join(self.d, "sg"), SCOREGATE_DRY="1",
                   SCOREGATE_FAKE_ROW=self.fake, FAKE_TABLE=os.path.join(self.d, "table.json"))
        script = os.path.join(os.path.dirname(os.path.abspath(__file__)), "scoregate.sh")
        r = subprocess.run(["bash", script, "gate", "mb-test", self.repo, self.base, "trunk",
                            "fix-alpha", "fix-beta", "fix-gamma"], env=env, capture_output=True, text=True)
        out = os.path.join(self.d, "sg", "dryrun")
        verdict = read(os.path.join(out, "mb-test", "VERDICT")).strip()
        return r.returncode, verdict, out

    def rows(self, after_beta):
        good = {"hotel/T/position/pct": 40.0, "sets/s/walls": 100.0}
        return {self.base: good, self.state["fix-alpha"]: good,
                self.state["fix-beta"]: after_beta, self.state["fix-gamma"]: after_beta}

    def test_a_batch_that_keeps_its_numbers_lands(self):
        good = {"hotel/T/position/pct": 40.0, "sets/s/walls": 100.0}
        rc, verdict, out = self.gate(self.rows(dict(good, **{"hotel/T/position/pct": 41.0})))
        self.assertEqual(rc, 0)
        self.assertTrue(verdict.startswith("PASS"), verdict)
        c, nums = sg.board_last(os.path.join(out, "SCOREBOARD.tsv"))
        self.assertEqual(c, self.state["fix-gamma"])

    def test_a_drop_is_held_and_bisected_to_its_branch(self):
        rc, verdict, out = self.gate(self.rows({"hotel/T/position/pct": 33.0, "sets/s/walls": 100.0}))
        self.assertEqual(rc, 2)
        self.assertTrue(verdict.startswith("HOLD fix-beta " + self.state["fix-beta"]), verdict)
        note = read(os.path.join(out, "mb-test", "MERGE-BLOCKED.md"))
        self.assertIn("hotel/T/position/pct: 40 -> 33", note)
        self.assertTrue(os.path.exists(os.path.join(out, "mb-test", "rework-fix-beta.md")))
        self.assertFalse(os.path.exists(os.path.join(self.home, "finished", "fix-beta", "MERGE-BLOCKED.md")))  # dry run
        _, rows = sg.board_read(os.path.join(out, "SCOREBOARD.tsv"))
        self.assertEqual([r["status"] for r in rows], ["baseline", "held"])

    def test_a_stated_drop_is_let_through(self):
        done = {"fix-beta": "EXPECTED DROP: hotel/T/position/* -- doubled devices removed\n"}
        rc, verdict, _ = self.gate(self.rows({"hotel/T/position/pct": 33.0, "sets/s/walls": 100.0}), done)
        self.assertEqual(rc, 0, verdict)
        self.assertIn("fix-beta", verdict)

    def test_a_stated_drop_does_not_cover_another_number(self):
        done = {"fix-beta": "EXPECTED DROP: hotel/T/position/* -- doubled devices removed\n"}
        rc, verdict, _ = self.gate(self.rows({"hotel/T/position/pct": 33.0, "sets/s/walls": 80.0}), done)
        self.assertEqual(rc, 2)
        self.assertTrue(verdict.startswith("HOLD fix-beta"), verdict)

    def test_a_state_that_does_not_build_is_skipped(self):
        table = self.rows({"hotel/T/position/pct": 33.0, "sets/s/walls": 100.0})
        del table[self.state["fix-alpha"]]
        table[self.state["fix-beta"]] = table[self.base]  # the drop comes with gamma
        rc, verdict, _ = self.gate(table)
        self.assertEqual(rc, 2)
        self.assertTrue(verdict.startswith("HOLD fix-gamma"), verdict)


if __name__ == "__main__":
    unittest.main()
