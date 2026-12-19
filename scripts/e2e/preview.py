#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Merges one group of the open branches pinned in preview.json into this checkout, for a preview run.

Usage: preview.py GROUP [OUT.json]. Each branch of the group is fetched at its pinned commit and merged in order. One that conflicts is left out (the merge is
undone) and listed, so the rest still go in. Writes what happened to the file given (JSON), which e2e.py --preview
puts in the report. Run it only in a throwaway checkout (CI's, or a worktree of your own)."""
import json
import pathlib
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent


def git(*args, check=True):
    r = subprocess.run(["git", *args], capture_output=True, text=True)
    if check and r.returncode != 0:
        raise RuntimeError(f"git {' '.join(args)}: {r.stderr.strip()}")
    return r


def made(path):
    """Files made from others, whose conflicts settle themselves: the lock file and contract-generated code."""
    return path.endswith("Cargo.lock") or ".generated." in path


def workspace_error():
    r = subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps", "--offline"], capture_output=True,
                       text=True)
    if r.returncode == 0:
        return None
    lines = [x.strip() for x in r.stderr.splitlines() if x.strip()]
    return " ".join(lines[:6])[-400:]


def main():
    group = sys.argv[1]
    out = pathlib.Path(sys.argv[2]) if len(sys.argv) > 2 else None
    pins = json.loads((HERE / "preview.json").read_text())
    done = {"group": group, "base": git("rev-parse", "HEAD").stdout.strip(), "merged": [], "left out": []}
    ident = ["-c", "user.name=e2e preview", "-c", "user.email=e2e-preview@localhost"]
    for b in (b for b in pins["branches"] if group in b["groups"]):
        entry = {k: b[k] for k in ("branch", "rev", "owner", "gives") if k in b}
        try:
            git("fetch", "-q", "origin", b["rev"])
            before = git("rev-parse", "HEAD").stdout.strip()
            r = git(*ident, "merge", "--no-edit", "-q", "FETCH_HEAD", check=False)
            conflicts = git("diff", "--name-only", "--diff-filter=U", check=False).stdout.split()
            if r.returncode != 0 and conflicts and all(made(c) for c in conflicts):
                # Only files made from others: the lock file (cargo settles it; the preview builds unlocked) and code
                # generated from the contract, which is made again from the merged contract.
                git("checkout", "--ours", "--", *conflicts)
                regenerated = any(".generated." in c for c in conflicts)
                if regenerated:
                    g = subprocess.run(["cargo", "run", "-q", "-p", "wms-contract"], capture_output=True, text=True)
                    if g.returncode != 0:
                        git("merge", "--abort", check=False)
                        raise RuntimeError("the generated code couldn't be made again: " + g.stderr.strip()[-300:])
                git("add", "-A")
                git(*ident, "commit", "--no-edit", "-q")
                entry["note"] = ("generated code made again from the merged contract" if regenerated
                                 else "Cargo.lock conflict settled by cargo")
                r = None
            if r is not None and r.returncode != 0:
                git("merge", "--abort", check=False)
                entry["why"] = "conflicts in " + ", ".join(conflicts[:8]) if conflicts else r.stderr.strip()[-400:]
                done["left out"].append(entry)
            else:
                # A merge git calls clean can still break the workspace (both sides adding the same dependency in
                # different places: a duplicate key). Then that branch is left out too.
                broken = workspace_error()
                if broken:
                    git("reset", "-q", "--hard", before)
                    entry["why"] = "merges, but the workspace doesn't load: " + broken
                    done["left out"].append(entry)
                else:
                    done["merged"].append(entry)
        except RuntimeError as e:
            entry["why"] = str(e)[-400:]
            done["left out"].append(entry)
        print(f"{b['branch']}@{b['rev'][:9]}: {'merged' if entry not in done['left out'] else entry['why']}")
    if out:
        out.write_text(json.dumps(done, indent=2) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
