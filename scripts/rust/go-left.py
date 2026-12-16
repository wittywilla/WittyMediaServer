#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Counts the Go files left, which 0.10.0-alpha takes to none (docs/plans/PARITY.md).

    scripts/rust/go-left.py            this repository: fails if there are more than go-left.json allows
    scripts/rust/go-left.py --release  fails unless there are none
    scripts/rust/go-left.py --all      every repository in go-left.json, as GitHub has it on its default branch

The ceiling only comes down: lower it in go-left.json whenever Go files are deleted, so they can't come back.
"""

import json
import pathlib
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent


def here() -> list[str]:
    out = subprocess.run(["git", "ls-files", "*.go"], cwd=ROOT, capture_output=True, text=True, check=True).stdout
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
    by_folder: dict[str, int] = {}
    for f in files:
        top = f.split("/")[0]
        by_folder[top] = by_folder.get(top, 0) + 1
    for top, count in sorted(by_folder.items(), key=lambda kv: -kv[1]):
        print(f"{count:6d}  {top}")
    print(f"{len(files):6d} Go files left; at most {ceiling} allowed")
    summary = pathlib.Path(__import__("os").environ.get("GITHUB_STEP_SUMMARY", "/dev/null"))
    with summary.open("a") as s:
        s.write(f"**Go files left:** {len(files)} (ceiling {ceiling}, and none at 0.10.0-alpha)\n")
    if len(files) > ceiling:
        print("More Go than allowed. 0.10.0-alpha replaces Go with Rust: write it in Rust instead.", file=sys.stderr)
        return 1
    if len(files) < ceiling and "--release" not in sys.argv:
        print(f"Fewer than the ceiling: lower it to {len(files)} in scripts/rust/go-left.json, so they can't come back.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
