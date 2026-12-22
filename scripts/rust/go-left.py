#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Counts the Go files left, which 0.10.0-alpha takes to none (docs/plans/PARITY.md).

    scripts/rust/go-left.py            this repository: fails if there are more than go-left.json allows
    scripts/rust/go-left.py --release  fails unless there are none and every check in GO-REMOVAL.md's "Required
                                       before 0.10.0" is closed (every tag but a 0.9 one: dated testing and nightly builds too)
    scripts/rust/go-left.py --added BASE  also fails if this branch adds a .go file that BASE doesn't have
    scripts/rust/go-left.py --all      every repository in go-left.json, as GitHub has it on its default branch

The ceiling only comes down: lower it in go-left.json whenever Go files are deleted, so they can't come back. The
summary counts them by folder, with the session that deletes each (scripts/rust/go-removal.json, and
docs/plans/GO-REMOVAL.md for the plan).
"""

import fnmatch
import json
import os
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent


def here() -> list[str]:
    out = subprocess.run(["git", "ls-files", "*.go"], cwd=ROOT, capture_output=True, text=True, check=True).stdout
    return [line for line in out.splitlines() if line]


def folder(path: str) -> str:
    """internal/library, pkg/sdui, cmd/wittymediaserver: two levels where the first is only a grouping."""
    parts = path.split("/")
    return "/".join(parts[:2]) if len(parts) > 2 else parts[0] if len(parts) > 1 else path


def owner_of(path: str, rules: list) -> str:
    return next(owner for glob, owner in rules if fnmatch.fnmatch(path, glob))


def added_since(base: str) -> list[str]:
    out = subprocess.run(["git", "diff", "--name-only", "--diff-filter=A", f"{base}...HEAD", "--", "*.go"],
                         cwd=ROOT, capture_output=True, text=True, check=True).stdout
    return [line for line in out.splitlines() if line]


def on_github(repo: str) -> int:
    out = subprocess.run(
        ["gh", "api", f"repos/{repo}/git/trees/HEAD?recursive=1", "--jq", '[.tree[] | select(.path | endswith(".go"))] | length'],
        capture_output=True,
        text=True,
    )
    if out.returncode != 0:
        raise SystemExit(f"{repo}: GitHub didn't answer: {out.stderr.strip()}")
    return int(out.stdout)


def open_checks(page: str) -> list[str]:
    """What still stands between the page's "Required before 0.10.0" table and the release, a line each. A row is
    closed when it's `done` and names what covers it, or `dropped`. No table at all is itself a failure."""
    section = re.search(r"^## Required before 0\.10\.0$(.*?)(?=^## |\Z)", page, re.M | re.S)
    rows = [line for line in section[1].splitlines() if line.startswith("| GATE-")] if section else []
    if not rows:
        return ['docs/plans/GO-REMOVAL.md has no "Required before 0.10.0" rows: they are closed, never deleted']
    out = []
    for line in rows:
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) != 5:
            out.append(f"{cells[0]}: the row doesn't have its five cells")
            continue
        ident, what, owner, status, covered = cells
        if status == "dropped" or status == "done" and covered:
            continue
        why = "done, but Covered by names nothing" if status == "done" else status or "no status"
        out.append(f"{ident} ({owner}, {why}): {what}")
    return out


def main() -> int:
    plan = json.loads((HERE / "go-left.json").read_text())
    if "--all" in sys.argv:
        total = 0
        for repo in plan["repositories"]:
            count = on_github(repo)
            total += count
            print(f"{count:6d}  {repo}")
        print(f"{total:6d}  in all")
        return 0
    files = here()
    ceiling = 0 if "--release" in sys.argv else plan["ceiling"]
    rules = json.loads((HERE / "go-removal.json").read_text())["rules"]
    by_folder: dict[str, int] = {}
    owners: dict[str, str] = {}
    for f in files:
        by_folder[folder(f)] = by_folder.get(folder(f), 0) + 1
        owners.setdefault(folder(f), owner_of(f, rules))
    for top, count in sorted(by_folder.items(), key=lambda kv: (-kv[1], kv[0])):
        print(f"{count:6d}  {top}  ({owners[top]})")
    print(f"{len(files):6d} Go files left; at most {ceiling} allowed")
    added = added_since(sys.argv[sys.argv.index("--added") + 1]) if "--added" in sys.argv else []
    by_owner: dict[str, int] = {}
    for f in files:
        by_owner[owner_of(f, rules)] = by_owner.get(owner_of(f, rules), 0) + 1
    summary = pathlib.Path(os.environ.get("GITHUB_STEP_SUMMARY", "/dev/null"))
    with summary.open("a") as s:
        s.write(f"**Go files left:** {len(files)} (ceiling {ceiling}; none may be left at 0.10.0)\n\n")
        s.write("By who deletes them: " + ", ".join(f"{o} {n}" for o, n in sorted(by_owner.items(), key=lambda kv: -kv[1]))
                + ". The plan is docs/plans/GO-REMOVAL.md.\n\n")
        s.write("| Folder | Go files | Deleted by |\n|---|---:|---|\n")
        s.writelines(f"| {top} | {n} | {owners[top]} |\n"
                     for top, n in sorted(by_folder.items(), key=lambda kv: (-kv[1], kv[0])))
        if added:
            s.write("\n**Go files added by this change (not allowed):** " + ", ".join(f"`{a}`" for a in added) + "\n")
    waiting = open_checks((ROOT / "docs/plans/GO-REMOVAL.md").read_text(encoding="utf-8")) if "--release" in sys.argv else []
    if waiting:
        print(f"{len(waiting)} check(s) required before 0.10.0 are open (docs/plans/GO-REMOVAL.md):\n  "
              + "\n  ".join(waiting), file=sys.stderr)
        with summary.open("a") as s:
            s.write("\n**Required before 0.10.0, still open:**\n\n" + "".join(f"- {w}\n" for w in waiting))
    if added:
        print("This change adds Go files, and 0.10.0 removes Go: write it in Rust instead.\n  " + "\n  ".join(added),
              file=sys.stderr)
        return 1
    if len(files) > ceiling:
        print("More Go than allowed. 0.10.0-alpha replaces Go with Rust: write it in Rust instead.", file=sys.stderr)
        return 1
    if waiting:
        return 1
    if len(files) < ceiling and "--release" not in sys.argv:
        print(f"Fewer than the ceiling: lower it to {len(files)} in scripts/rust/go-left.json, so they can't come back.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
