#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Counts the parity rows in docs/plans/parity/*.md and writes the totals into docs/plans/PARITY.md.

The totals sit between the markers `<!-- parity-counts -->` and `<!-- /parity-counts -->`, so they are
never written by hand and can't go stale: `--check` fails when the page doesn't match the rows, and runs
on every pull request.

    python3 scripts/rust/parity-counts.py           # rewrites the totals
    python3 scripts/rust/parity-counts.py --check   # fails if they are out of date
"""

import re
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
INDEX = ROOT / "docs/plans/PARITY.md"
AREAS = ROOT / "docs/plans/parity"
STATUSES = ["done", "partial", "todo", "dropped"]
BEGIN, END = "<!-- parity-counts -->", "<!-- /parity-counts -->"
ROW = re.compile(r"^\|\s*[A-Z][A-Z0-9]{1,5}-\d{3,4}\s*\|")
# A page's "Beyond Go" rows: what the Rust server offers that 0.9 never did (LIB-B001). Counted apart from parity.
BEYOND = re.compile(r"^\|\s*[A-Z][A-Z0-9]{1,5}-B\d{3}\s*\|")


def cells(line):
    # A `\|` inside a cell is text, not a column.
    return [c.strip().replace("\0", "|") for c in line.strip().strip("|").replace("\\|", "\0").split("|")]


def count(page, beyond=None):
    """The rows of one page by status, and by owner, read through the Status and Rust owner columns. With a Counter
    for beyond, the page's Beyond Go rows are counted there by status."""
    statuses, owners, status_at, owner_at = Counter(), Counter(), None, None
    beyond_status = None
    for line in page.read_text(encoding="utf-8").splitlines():
        if line.startswith("| ID |"):
            head = cells(line)
            if "Beyond Go" in head:
                beyond_status, status_at = head.index("Status"), None
            else:
                status_at, owner_at, beyond_status = head.index("Status"), head.index("Rust owner"), None
        elif BEYOND.match(line) and beyond_status is not None:
            if beyond is not None:
                row = cells(line)
                beyond[row[beyond_status].split()[0].strip("`").lower() if len(row) > beyond_status else "todo"] += 1
        elif ROW.match(line) and status_at is not None:
            row = cells(line)
            status = row[status_at].split()[0].strip("`").lower() if len(row) > status_at and row[status_at] else "todo"
            if status not in STATUSES:
                sys.exit(f"{page.name}: {row[0]} has the status {row[status_at]!r}, which isn't one of {STATUSES}")
            statuses[status] += 1
            owners[row[owner_at] if len(row) > owner_at else ""] += 1
    return statuses, owners


def table(title_of):
    lines = ["| Area | Rows | done | partial | todo | dropped | Beyond Go |", "|---|---:|---:|---:|---:|---:|---:|"]
    total, beyond_total = Counter(), Counter()
    for page in sorted(AREAS.glob("*.md"), key=lambda p: list(title_of).index(p.name) if p.name in title_of else 999):
        beyond = Counter()
        statuses, _ = count(page, beyond)
        total.update(statuses)
        beyond_total.update(beyond)
        title = title_of.get(page.name, page.stem)
        n = sum(statuses.values())
        lines.append(f"| [{title}](parity/{page.name}) | {n:,} | " + " | ".join(f"{statuses[s]:,}" for s in STATUSES)
                     + f" | {beyond_word(beyond)} |")
    lines.append(f"| **All** | **{sum(total.values()):,}** | " + " | ".join(f"**{total[s]:,}**" for s in STATUSES)
                 + f" | **{beyond_word(beyond_total)}** |")
    return "\n".join(lines)


def beyond_word(c):
    """Beyond Go rows: how many, and how many of them are done."""
    n = sum(c.values())
    return f"{n} ({c['done']} done)" if n else "0"


def main():
    text = INDEX.read_text(encoding="utf-8")
    if BEGIN not in text or END not in text:
        sys.exit(f"{INDEX.name} has no {BEGIN} … {END} block")
    head, rest = text.split(BEGIN, 1)
    old, tail = rest.split(END, 1)
    # The areas' titles are kept from the page's own links.
    title_of = {m.group(2): m.group(1) for m in re.finditer(r"\[([^\]]+)\]\(parity/([^)]+\.md)\)", old)}
    new = "\n" + table(title_of) + "\n"
    if "--check" in sys.argv:
        if new != old:
            sys.exit("docs/plans/PARITY.md's counts are out of date: run python3 scripts/rust/parity-counts.py")
        print("parity counts are up to date")
        return
    INDEX.write_text(head + BEGIN + new + END + tail, encoding="utf-8")


if __name__ == "__main__":
    main()
