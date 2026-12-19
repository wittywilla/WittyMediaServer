# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""The parity rows (docs/plans/parity/*.md), read so that every row a scenario names is checked to exist."""
import pathlib
import re

ROW = re.compile(r"^\|\s*([A-Z][A-Z0-9]*-[0-9]+)\s*\|(.*)$")


class Row:
    def __init__(self, id, feature, owner, status, page):
        self.id, self.feature, self.owner, self.status, self.page = id, feature, owner, status, page


def load(repo):
    """Every row by id. The PARITY.md index holds a few rows of its own (UPG-*)."""
    root = pathlib.Path(repo) / "docs" / "plans"
    pages = sorted((root / "parity").glob("*.md")) + [root / "PARITY.md"]
    rows = {}
    for page in pages:
        for line in page.read_text(encoding="utf-8").splitlines():
            m = ROW.match(line)
            if not m:
                continue
            cells = [c.strip() for c in line.strip().strip("|").split("|")]
            if len(cells) < 7:
                continue
            # ID | Feature | Options | Go source | Go test | Rust owner | Status | Rust test
            rows[m[1]] = Row(m[1], cells[1], cells[5], cells[6], page.name)
    return rows
