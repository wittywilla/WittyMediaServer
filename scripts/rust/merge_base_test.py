# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""python3 scripts/rust/merge_base_test.py"""
import importlib.util
import json
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("merge_base", pathlib.Path(__file__).with_name("merge-base.py"))
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)

HEAD = "# Page\n\n| ID | Feature | Go source | Status | Rust test |\n|---|---|---|---|---|\n"


def page(*rows, tail="\nEnd.\n"):
    return HEAD + "".join(f"| {r} |\n" for r in rows) + tail


class Rows(unittest.TestCase):
    def test_neighbouring_rows_changed_on_each_side(self):
        old = page("AAA-001 | a | x.go | todo | ", "AAA-002 | b | x.go | todo | ")
        got, clean = m.merge_parity(old, page("AAA-001 | a | x.go | done | t1", "AAA-002 | b | x.go | todo | "),
                                    page("AAA-001 | a | x.go | todo | ", "AAA-002 | b | x.go | partial | t2"))
        self.assertTrue(clean)
        self.assertEqual(got, page("AAA-001 | a | x.go | done | t1", "AAA-002 | b | x.go | partial | t2"))

    def test_the_same_row_takes_the_further_status_and_both_tests(self):
        got, clean = m.merge_parity(page("AAA-001 | a | x.go | todo | "), page("AAA-001 | a | x.go | partial | t1"),
                                    page("AAA-001 | a | x.go | done | t2"))
        self.assertTrue(clean)
        self.assertEqual(got, page("AAA-001 | a | x.go | done | t1; t2"))

    def test_a_status_taken_back_on_one_side_stays_back(self):
        old = page("AAA-001 | a | x.go | done | t")
        got, clean = m.merge_parity(old, page("AAA-001 | a | x.go | partial | t"), old)
        self.assertTrue(clean)
        self.assertEqual(got, page("AAA-001 | a | x.go | partial | t"))

    def test_rows_added_on_both_sides_are_all_kept(self):
        one = "AAA-001 | a | x.go | todo | "
        got, clean = m.merge_parity(page(one), page(one, "AAA-002 | b | | todo | "), page(one, "AAA-003 | c | | todo | "))
        self.assertTrue(clean)
        self.assertEqual(got, page(one, "AAA-002 | b | | todo | ", "AAA-003 | c | | todo | "))

    def test_two_rows_with_one_new_id_are_a_conflict(self):
        one = "AAA-001 | a | x.go | todo | "
        got, clean = m.merge_parity(page(one), page(one, "AAA-002 | b | | todo | "), page(one, "AAA-002 | c | | todo | "))
        self.assertFalse(clean)
        self.assertIn(m.OURS, got)
        self.assertIn("| AAA-002 | c |", got)

    def test_two_wordings_and_dropped_against_done_are_conflicts(self):
        for ours, theirs in (("AAA-001 | b | x.go | todo | ", "AAA-001 | c | x.go | todo | "),
                             ("AAA-001 | a | x.go | done | t", "AAA-001 | a | x.go | dropped | t")):
            got, clean = m.merge_parity(page("AAA-001 | a | x.go | todo | "), page(ours), page(theirs))
            self.assertFalse(clean)
            self.assertIn(m.THEIRS, got)

    def test_a_deleted_row_goes_unless_the_other_side_changed_it(self):
        one, two = "AAA-001 | a | x.go | todo | ", "AAA-002 | b | x.go | todo | "
        self.assertEqual(m.merge_parity(page(one, two), page(one), page(one, two)), (page(one), True))
        self.assertFalse(m.merge_parity(page(one, two), page(one), page(one, "AAA-002 | b | x.go | done | t"))[1])

    def test_a_bar_inside_a_cell_is_text(self):
        got, clean = m.merge_parity(page(r"AAA-001 | a \| b | x.go | todo | "), page(r"AAA-001 | a \| b | x.go | done | "),
                                    page(r"AAA-001 | a \| b | x.go | todo | t"))
        self.assertTrue(clean)
        self.assertEqual(got, page(r"AAA-001 | a \| b | x.go | done | t"))


class Map(unittest.TestCase):
    def merge(self, old, ours, theirs):
        text, clean = m.merge_map(*(json.dumps(v, indent=2) for v in (old, ours, theirs)))
        return (json.loads(text) if clean else text), clean

    def test_entries_from_both_sides(self):
        self.assertEqual(self.merge({}, {"a": "dropped X"}, {"b": "compat"}), ({"a": "dropped X", "b": "compat"}, True))

    def test_covered_stands_over_planned(self):
        done = {"covered-by": "f + t"}
        self.assertEqual(self.merge({}, {"a": {"planned": "p"}}, {"a": done}), ({"a": done}, True))

    def test_a_deletion_is_kept(self):
        self.assertEqual(self.merge({"a": 1, "b": 2}, {"a": 1}, {"a": 1, "b": 2}), ({"a": 1}, True))

    def test_two_answers_are_a_conflict(self):
        text, clean = self.merge({}, {"a": "compat", "b": 1}, {"a": "dropped X", "b": 1})
        self.assertFalse(clean)
        self.assertEqual(text, '{\n<<<<<<< ours\n  "a": "compat",\n=======\n  "a": "dropped X",\n>>>>>>> theirs\n  "b": 1\n}\n')


class Pages(unittest.TestCase):
    def test_the_tables_never_clash(self):
        def p(words, n):
            return f"{words}\n<!-- parity-counts -->\n{n}\n<!-- /parity-counts -->\nend\n"
        self.assertEqual(m.merge_page(p("w", 1), p("w", 2), "new page\n"), ("new page\n", True))
        self.assertEqual(m.merge_page(p("w", 1), p("mine", 2), p("w", 3)), (p("mine", 3), True))


class Git(unittest.TestCase):
    def test_a_real_merge(self):
        with tempfile.TemporaryDirectory() as d:
            def git(*args):
                subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.org", *args], cwd=d, check=True,
                               capture_output=True)
            rows = pathlib.Path(d, "docs/plans/parity/a.md")
            rows.parent.mkdir(parents=True)

            def commit(text):
                rows.write_bytes(text.encode())
                git("add", "-A")
                git("commit", "-qm", "x")
            git("init", "-qb", "base")
            git("config", "user.name", "t")
            git("config", "user.email", "t@example.org")
            made = pathlib.Path(d, "crates/wms-diag/data/license-texts.json.gz")
            made.parent.mkdir(parents=True)
            made.write_bytes(b"\x1f\x8b\xff old")
            commit(page("AAA-001 | é | x.go | todo | ", "AAA-002 | b | x.go | todo | "))
            git("switch", "-qc", "mine")
            made.write_bytes(b"\x1f\x8b\xff mine")
            commit(page("AAA-001 | é | x.go | done | t1", "AAA-002 | b | x.go | todo | "))
            git("switch", "-q", "base")
            made.write_bytes(b"\x1f\x8b\xff base")
            commit(page("AAA-001 | é | x.go | todo | ", "AAA-002 | b | x.go | done | t2"))
            git("switch", "-q", "mine")
            # No cargo on the path: the generators are left for later, and it says so.
            only_git = pathlib.Path(d, ".git", "bin")
            only_git.mkdir()
            (only_git / "git").symlink_to(shutil.which("git"))
            r = subprocess.run([sys.executable, spec.origin, "base"], cwd=d, capture_output=True, text=True,
                               env={"PATH": f"{only_git}:/usr/bin:/bin"} if not shutil.which("cargo", path="/usr/bin:/bin")
                               else None)
            self.assertIn("--generate", r.stderr, r.stdout)
            self.assertEqual(made.read_bytes(), b"\x1f\x8b\xff base")
            self.assertEqual(rows.read_bytes().decode(),
                             page("AAA-001 | é | x.go | done | t1", "AAA-002 | b | x.go | done | t2"))


if __name__ == "__main__":
    unittest.main()
