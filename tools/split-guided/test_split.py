#!/usr/bin/env python3
"""Self-tests of the guided.rs split tools on synthetic Rust text.

  python3 -I tools/split-guided/test_split.py
"""

import os
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True  # no __pycache__ in the repository
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import rustitems as ri  # noqa: E402
import split_guided as sg  # noqa: E402

SAMPLE = r'''//! A module.

use super::{bad, Thing};

/// A limit.
const MAX: usize = 3;
const ORIGIN: Point = Point { x: 0, y: 0 };

// ─── Types ───

pub(crate) struct Point {
    pub x: i64,
    y: i64,
    map: std::collections::BTreeMap<String, Vec<(i64, i64)>>,
}

struct Pair(pub i64, i64);

impl Point {
    fn len(&self) -> i64 { self.x + self.y }
    pub(super) fn far(&self) -> bool { self.len() > 10 }
    const ZERO: i64 = 0;
}

impl std::fmt::Display for Point {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", '}') }
}

fn quote() -> (char, char, &'static str) {
    ('\'', '\\', r#"a "quoted" { brace"#)
}

fn reach() {
    use super::{plumbing, sitework as sw};
    super::readers::read();
    let _ = 'outer: loop { break 'outer; };
}

#[cfg(test)]
fn only_in_tests() {}

#[cfg(test)]
mod tests {
    use super::*;

    fn helper() -> i64 {
        1
    }

    #[test]
    fn a_test() {
        let s = "line one
    line two keeps its indent";
        assert!(super::super::readers::ok(s, helper()));
    }
}
'''


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


class Segmenter(unittest.TestCase):
    def test_items_join_back_and_are_named(self):
        items = ri.items(SAMPLE)
        self.assertEqual("".join(SAMPLE[i.start : i.end] for i in items), SAMPLE)
        got = [(i.kind, i.name) for i in items if i.kind not in ("preamble", "tail", "use")]
        self.assertEqual(
            got,
            [
                ("const", "MAX"),
                ("const", "ORIGIN"),
                ("struct", "Point"),
                ("struct", "Pair"),
                ("impl", "Point"),
                ("impl", "std fmt Display for Point"),
                ("fn", "quote"),
                ("fn", "reach"),
                ("fn", "only_in_tests"),
                ("mod", "tests"),
            ],
        )

    def test_escaped_chars_raw_strings_and_labels_lex(self):
        toks = ri.lex(r"""('\'', '\\', r#"x"#, 'a, b'{')""")
        self.assertEqual([t.kind for t in toks if t.kind != "punct"], ["lit", "lit", "lit", "lifetime", "lit"])

    def test_cfg_test_is_cfg_test_only(self):
        items = {i.name: i for i in ri.items("#[cfg(test)]\nfn a() {}\n#[cfg(not(test))]\nfn b() {}\n")}
        self.assertTrue(items["a"].cfg_test)
        self.assertFalse(items["b"].cfg_test)


class Moving(unittest.TestCase):
    def moved(self, name):
        toks = ri.lex(SAMPLE)
        it = next(i for i in ri.items(SAMPLE, toks) if i.name == name)
        return sg.moved_text(SAMPLE, it, toks)

    def test_a_struct_and_its_private_fields_go_one_module_down(self):
        text = self.moved("Point")
        self.assertIn("pub(crate) struct Point", text)
        self.assertIn("pub x: i64", text)
        self.assertIn("pub(super) y: i64", text)
        self.assertIn("pub(super) map: std::collections::BTreeMap<String, Vec<(i64, i64)>>", text)
        self.assertIn("pub(super) struct Pair(pub i64, pub(super) i64);", self.moved("Pair"))

    def test_inherent_methods_are_lowered_and_trait_impls_left(self):
        toks = ri.lex(SAMPLE)
        impls = [i for i in ri.items(SAMPLE, toks) if i.kind == "impl"]
        inherent = sg.moved_text(SAMPLE, impls[0], toks)
        self.assertIn("pub(super) fn len", inherent)
        self.assertIn("pub(in crate::cmd) fn far", inherent)
        self.assertIn("pub(super) const ZERO", inherent)
        self.assertEqual(sg.moved_text(SAMPLE, impls[1], toks), SAMPLE[impls[1].start : impls[1].end])

    def test_bodies_are_not_touched(self):
        text = self.moved("reach")
        self.assertIn("    use super::{plumbing, sitework as sw};\n    super::readers::read();", text)

    def test_super_paths_are_collected_for_the_driver(self):
        toks = ri.lex(SAMPLE)
        it = next(i for i in ri.items(SAMPLE, toks) if i.name == "reach")
        self.assertEqual(sg.reached(toks, it), {"plumbing", "sitework", "readers"})

    def test_a_test_module_body_is_dedented_but_its_strings_kept(self):
        toks = ri.lex(SAMPLE)
        it = next(i for i in ri.items(SAMPLE, toks) if i.name == "tests")
        head, body = sg.mod_body(SAMPLE, it, toks)
        self.assertTrue(head.endswith("#[cfg(test)]\nmod tests"))
        self.assertIn("\nfn helper() -> i64 {\n    1\n}\n", body)
        self.assertIn('\n    line two keeps its indent";', body)


class WholeSplit(unittest.TestCase):
    """A synthetic guided.rs cut by a small layout (a 40-line limit stands in for 8,000)."""

    def test_split_then_verify(self):
        filler = "".join(f"\nfn filler_{n}() -> usize {{\n    {n}\n}}\n" for n in range(4))
        src = SAMPLE.replace("#[cfg(test)]\nfn only_in_tests", filler + "\n#[cfg(test)]\nfn only_in_tests")
        with tempfile.TemporaryDirectory() as root:
            path = os.path.join(root, sg.GUIDED)
            os.makedirs(os.path.dirname(path))
            with open(path, "w") as f:
                f.write(src)
            with open(os.path.join(root, "rustfmt.toml"), "w") as f:
                f.write('max_width = 150\nuse_small_heuristics = "Max"\n')
            subprocess.run(["git", "init", "-q", root], check=True)
            subprocess.run(["git", "-C", root, "add", "-A"], check=True)
            ident = ["-c", "user.name=t", "-c", "user.email=t@t"]
            subprocess.run(["git", "-C", root, *ident, "commit", "-q", "-m", "base"], check=True)
            layout = os.path.join(root, "layout.tsv")
            with open(layout, "w") as f:
                f.write("view_scales\tstruct\tPoint\nview_scales\tstruct\tPair\nview_scales\timpl\tPoint\n")
                f.write("reports\tfn\tquote\nreports\tfn\treach\n")
                f.write("tests/reports\ttest\ta_test\n")
            self.assertEqual(sg.split(root, layout, fmt=False, max_lines=40), 0)
            driver = read(path)
            self.assertIn("mod reports;\nmod view_scales;", driver)
            self.assertIn("pub(crate) use self::view_scales::*;", driver)
            self.assertIn("use super::{plumbing, readers, sitework};", driver)
            self.assertIn("#[cfg(test)]\nmod tests;", driver)
            stage = read(os.path.join(root, "crates/engine/src/cmd/guided/view_scales.rs"))
            self.assertTrue(stage.startswith("//! Scales and view rectangles"))
            # `filler_*` follow `reach` (the item before them) into reports
            reports = read(os.path.join(root, "crates/engine/src/cmd/guided/reports.rs"))
            self.assertIn("pub(super) fn filler_3()", reports)
            tests = read(os.path.join(root, "crates/engine/src/cmd/guided/tests.rs"))
            self.assertIn("use super::*;\n\nmod reports;\n", tests)
            part = read(os.path.join(root, "crates/engine/src/cmd/guided/tests/reports.rs"))
            self.assertIn("super::super::readers::ok", part)
            here = os.path.dirname(os.path.abspath(__file__))
            out = subprocess.run(
                [sys.executable, "-I", os.path.join(here, "verify_split.py"), "--root", root, "--base", "HEAD"],
                capture_output=True,
                text=True,
            )
            self.assertEqual(out.returncode, 0, out.stdout + out.stderr)
            # A changed body is caught.
            text = read(os.path.join(root, "crates/engine/src/cmd/guided/reports.rs"))
            with open(os.path.join(root, "crates/engine/src/cmd/guided/reports.rs"), "w") as f:
                f.write(text.replace("    3\n", "    2\n"))
            out = subprocess.run(
                [sys.executable, "-I", os.path.join(here, "verify_split.py"), "--root", root, "--base", "HEAD"],
                capture_output=True,
                text=True,
            )
            self.assertNotEqual(out.returncode, 0)
            self.assertIn("filler_3", out.stdout)


if __name__ == "__main__":
    unittest.main()
