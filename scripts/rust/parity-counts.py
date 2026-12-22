#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Counts the parity rows in docs/plans/parity/*.md by status and prints the totals.

The totals are not kept in git: every branch that changed a row would conflict with every other.

    python3 scripts/rust/parity-counts.py           # prints the totals
    python3 scripts/rust/parity-counts.py --check   # also fails when docs/plans/PARITY.md doesn't link every area's
                                                    # page once, or a row's status isn't one of the known ones

In CI the totals also go to the run's summary.
"""

import os
import re
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
INDEX = ROOT / "docs/plans/PARITY.md"
AREAS = ROOT / "docs/plans/parity"
STATUSES = ["done", "partial", "todo", "dropped"]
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
    # The areas' titles and their order are the page's own links.
    links = re.findall(r"^- \[([^\]]+)\]\(parity/([^)]+\.md)\)$", INDEX.read_text(encoding="utf-8"), re.M)
    counts = table({name: title for title, name in links})
    print(counts)
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as f:
            f.write("## Parity rows\n\n" + re.sub(r"\]\(parity/[^)]+\)", "]", counts).replace("[", "").replace("]", "")
                    + "\n")
    if "--check" in sys.argv:
        linked, pages = sorted(name for _, name in links), sorted(p.name for p in AREAS.glob("*.md"))
        if linked != pages:
            sys.exit(f"docs/plans/PARITY.md must link every area's page once: {sorted(set(linked) ^ set(pages)) or linked}")


if __name__ == "__main__":
    main()
