#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""The 0.10.0 release gate of go-left.py: python3 -m unittest discover -s scripts/rust -p 'test_*.py'"""

import contextlib
import importlib.util
import io
import os
import pathlib
import sys
import unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("go_left", HERE / "go-left.py")
go_left = importlib.util.module_from_spec(spec)
spec.loader.exec_module(go_left)


def page(*rows: str) -> str:
    head = "## Required before 0.10.0\n\n| ID | Check | Owner | Status | Covered by |\n|---|---|---|---|---|\n"
    return head + "".join(row + "\n" for row in rows) + "\n## Where it stands\n"


DONE = "| GATE-001 | a | web | done | ci.yml web |"
DROPPED = "| GATE-002 | b | system | dropped | the owner's OK |"
TODO = "| GATE-003 | c | core | todo |  |"
EMPTY = "| GATE-004 | d | core | done |  |"


def release(text: str, go_files: list[str]) -> int:
    """go-left.py --release as if the ledger read `text` and these were the Go files left."""
    read = pathlib.Path.read_text

    def read_text(path, *args, **kwargs):
        return text if path.name == "GO-REMOVAL.md" else read(path, *args, **kwargs)

    quiet = io.StringIO()
    with mock.patch.object(go_left, "here", lambda: go_files), mock.patch.object(pathlib.Path, "read_text", read_text), \
            mock.patch.object(sys, "argv", ["go-left.py", "--release"]), \
            mock.patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": os.devnull}), \
            contextlib.redirect_stdout(quiet), contextlib.redirect_stderr(quiet):
        return go_left.main()


class ReleaseGate(unittest.TestCase):
    def test_an_open_row_fails_the_release(self):
        self.assertEqual(release(page(DONE, TODO), []), 1)
        self.assertEqual(release(page(DONE, EMPTY), []), 1)

    def test_closed_rows_and_no_go_pass(self):
        self.assertEqual(release(page(DONE, DROPPED), []), 0)

    def test_go_left_still_fails_it(self):
        self.assertEqual(release(page(DONE), ["internal/x/x.go"]), 1)

    def test_the_table_cannot_be_deleted(self):
        self.assertTrue(go_left.open_checks("## Where it stands\n"))
        self.assertTrue(go_left.open_checks(page()))

    def test_the_real_page_has_its_table(self):
        real = (HERE.parent.parent / "docs/plans/GO-REMOVAL.md").read_text(encoding="utf-8")
        self.assertIn("\n| GATE-001 |", real)


if __name__ == "__main__":
    unittest.main()
