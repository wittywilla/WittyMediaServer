#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Tests of parity-counts.py: python3 scripts/rust/parity_counts_test.py"""
import importlib.util
import pathlib
import unittest

spec = importlib.util.spec_from_file_location("parity_counts", pathlib.Path(__file__).with_name("parity-counts.py"))
counts = importlib.util.module_from_spec(spec)
spec.loader.exec_module(counts)

BEFORE = "| LIB-001 | One | todo |\n| LIB-002 | Two | done |\n| LIB-B003 | More | done |\n"


class Gone(unittest.TestCase):
    def test_rows_that_stay_or_change_their_words_are_not_gone(self):
        self.assertEqual(counts.gone(BEFORE, BEFORE.replace("Two", "A better two").replace("todo", "done")), [])

    def test_a_row_joined_into_another_is_named_there(self):
        joined = "| LIB-001 | One and two (with LIB-002) | done |\n| LIB-B003 | More | done |\n"
        self.assertEqual(counts.gone(BEFORE, joined), [])

    def test_a_row_nobody_names_is_gone(self):
        self.assertEqual(counts.gone(BEFORE, "| LIB-001 | One | todo |\n"), ["LIB-002", "LIB-B003"])

    def test_words_outside_the_rows_do_not_count(self):
        self.assertEqual(counts.gone(BEFORE, BEFORE.replace("| LIB-002 | Two | done |", "LIB-002 was dropped")),
                         ["LIB-002"])

    def test_a_longer_number_is_another_row(self):
        self.assertEqual(counts.gone("| LIB-100 | One | todo |", "| LIB-1000 | One | todo |"), ["LIB-100"])


if __name__ == "__main__":
    unittest.main()
