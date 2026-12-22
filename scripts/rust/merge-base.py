#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Merges the base branch into the current one, joining parity rows and Go-map entries one by one instead of by line.

    python3 scripts/rust/merge-base.py                    merges origin/rust-server-0.10
    python3 scripts/rust/merge-base.py origin/other       merges another branch

A branch made before this script runs the base's copy:

    git fetch -q origin && git show origin/rust-server-0.10:scripts/rust/merge-base.py > /tmp/merge-base.py
    python3 /tmp/merge-base.py

What it joins, against the commit both branches come from:

- docs/plans/parity/*.md: each row by its ID and each cell apart. A cell that one side changed takes that change. When
  both changed the status, the further one stands (todo, partial, done); when both changed the tests or sources, both
  are named. A row added on one side is kept, and so is a deletion.
- docs/plans/go-inventory-map.json: each entry by its name; covered stands over planned.
- docs/plans/PARITY.md and GO-REMOVAL.md: their generated tables are ignored, so only a change of their words can clash.

- Cargo.lock, the contract's output and libraries.json: the base's copy, and then their generators run (they need cargo)
  and the merge commit takes in what they wrote. With conflicts left, settle those first, commit, and run

    python3 scripts/rust/merge-base.py --generate

Anything two people really wrote differently stays a conflict, marked as git marks it. Nothing is configured in the
clone: the settings are given to this one merge.
"""
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

ROW = re.compile(r"^\|\s*([A-Z][A-Z0-9]{1,5}-B?\d{3,4})\s*\|")
GENERATED = re.compile(r"<!-- (parity-counts|go-removal) -->.*?<!-- /\1 -->\n?", re.S)
STATUS = {"todo": 0, "partial": 1, "done": 2}
# Cells where both sides' words are kept when both changed them, by the column's heading.
JOINED = ("Rust test", "Go test", "Go source")
OURS, MIDDLE, THEIRS = "<<<<<<< ours", "=======", ">>>>>>> theirs"


class Clash(Exception):
    """Two different changes that only a person can choose between."""


def line_merge(old, ours, theirs):
    """git's own merge of three texts: the result, and whether it is clean."""
    with tempfile.TemporaryDirectory() as d:
        names = []
        for name, text in (("ours", ours), ("old", old), ("theirs", theirs)):
            p = pathlib.Path(d, name)
            p.write_bytes(text.encode())
            names.append(str(p))
        r = subprocess.run(["git", "merge-file", "-p", "-L", "ours", "-L", "old", "-L", "theirs", *names],
                           capture_output=True)
        if r.returncode < 0 or r.returncode > 127:
            sys.exit(f"git merge-file: {r.stderr.decode()}")
        return r.stdout.decode(), r.returncode == 0


def pick(old, ours, theirs):
    """The three-way choice for one value; Clash when both changed it differently."""
    if ours == theirs or theirs == old:
        return ours
    if ours == old:
        return theirs
    raise Clash


def cells(line):
    # A `\|` inside a cell is text, not a column.
    return [c.strip() for c in re.split(r"(?<!\\)\|", line.strip())[1:-1]]


def merge_row(old, ours, theirs, head):
    try:
        return pick(old, ours, theirs)
    except Clash:
        pass
    a, b = cells(ours), cells(theirs)
    o = cells(old) if old else None
    if o is None or not len(o) == len(a) == len(b) == len(head):
        raise Clash
    out = []
    for name, x, y, z in zip(head, o, a, b):
        try:
            out.append(pick(x, y, z))
        except Clash:
            sy, sz = (STATUS.get(v.split()[0].strip("`").lower() if v else "") for v in (y, z))
            if name == "Status" and sy is not None and sz is not None and sy != sz:
                out.append(y if sy > sz else z)
            elif name in JOINED:
                # One side may have added to what the other wrote.
                out.append(y if z in y else z if y in z else f"{y}; {z}")
            else:
                raise
    return "| " + " | ".join(out) + " |"


def rows_apart(text):
    """The page with each row replaced by a short token, the rows by ID, and each row's column headings."""
    lines, rows, heads, head = [], {}, {}, []
    for line in text.split("\n"):
        if line.startswith("| ID |"):
            head = cells(line)
        m = ROW.match(line)
        if m:
            if m[1] in rows:
                raise ValueError(f"{m[1]} is on the page twice")
            rows[m[1]], heads[m[1]] = line, head
            line = f"\x01{m[1]}"
        lines.append(line)
    return "\n".join(lines), rows, heads


def join_added(text, old_ids):
    """Conflicts between rows that each side added or removed are settled: every row either side added is kept, and one
    that either side removed goes. A conflict with any other line in it stays."""
    out, clean, lines, i = [], True, text.split("\n"), 0
    while i < len(lines):
        if lines[i] != OURS:
            out.append(lines[i])
            i += 1
            continue
        mid = lines.index(MIDDLE, i)
        end = lines.index(THEIRS, mid)
        a, b = lines[i + 1:mid], lines[mid + 1:end]
        if all(line.startswith("\x01") for line in a + b):
            kept = a + [line for line in b if line not in a]
            out += [line for line in kept if line[1:] not in old_ids or (line in a and line in b)]
        else:
            out += lines[i:end + 1]
            clean = False
        i = end + 1
    return "\n".join(out), clean


def merge_parity(old, ours, theirs):
    try:
        (so, ro, _), (sa, ra, heads), (sb, rb, _) = (rows_apart(t) for t in (old, ours, theirs))
    except ValueError:
        return line_merge(old, ours, theirs)
    text, _ = line_merge(so, sa, sb)
    text, clean = join_added(text, set(ro))
    out = []
    for line in text.split("\n"):
        if not line.startswith("\x01"):
            out.append(line)
            continue
        rid = line[1:]
        a, b = ra.get(rid), rb.get(rid)
        if a is None or b is None:
            out.append(a or b)
            continue
        try:
            out.append(merge_row(ro.get(rid), a, b, heads[rid]))
        except Clash:
            out += [OURS, a, MIDDLE, b, THEIRS]
            clean = False
    # A row one side deleted and the other changed is a question, not a deletion.
    for rid, was in ro.items():
        for gone, kept in ((ra, rb), (rb, ra)):
            if rid not in gone and rid in kept and kept[rid] != was:
                print(f"{rid}: deleted on one side and changed on the other", file=sys.stderr)
                clean = False
    return "\n".join(out), clean


def rank(entry):
    if isinstance(entry, dict):
        return 2 if "covered-by" in entry else 1 if "planned" in entry else 0
    return 0


def merge_map(old, ours, theirs):
    o, a, b = (json.loads(t) if t.strip() else {} for t in (old, ours, theirs))
    out, clashes = {}, {}
    for key in [*a, *(k for k in b if k not in a)]:
        x, y, z = o.get(key), a.get(key), b.get(key)
        try:
            v = pick(x, y, z)
        except Clash:
            if y is not None and z is not None and rank(y) and rank(z) and rank(y) != rank(z):
                v = y if rank(y) > rank(z) else z
            else:
                clashes[key] = (y, z)
                v = f"\x01{len(clashes) - 1}"
        if v is not None:
            out[key] = v
    if list(o) == sorted(o) and list(a) == sorted(a):
        out = dict(sorted(out.items()))
    text = json.dumps(out, indent=2, ensure_ascii=False)
    for n, (key, (y, z)) in enumerate(clashes.items()):
        name = json.dumps(key, ensure_ascii=False)
        at = f"  {name}: {json.dumps(chr(1) + str(n), ensure_ascii=False)}"
        i = text.index(at)
        comma = "," if text[i + len(at):i + len(at) + 1] == "," else ""
        sides = ["" if v is None else "  " + (f"{name}: " + json.dumps(v, indent=2, ensure_ascii=False)
                                              ).replace("\n", "\n  ") + comma + "\n" for v in (y, z)]
        text = text[:i] + f"{OURS}\n{sides[0]}{MIDDLE}\n{sides[1]}{THEIRS}" + text[i + len(at) + len(comma):]
    return text + "\n", not clashes


def merge_page(old, ours, theirs):
    if GENERATED.sub("", ours) == GENERATED.sub("", old):
        return theirs, True
    if GENERATED.sub("", theirs) == GENERATED.sub("", old):
        # Only our side changed the words. The tables are the base's, which may have none.
        table = GENERATED.search(theirs)
        return GENERATED.sub(lambda _: table[0] if table else "", ours), True
    return line_merge(old, ours, theirs)


KINDS = {"parity-rows": merge_parity, "go-map": merge_map, "plan-page": merge_page}
MADE = ["Cargo.lock", "crates/witty-client-api/src/calls.generated.rs",
        "crates/witty-client-api/src/types.generated.rs", "crates/wms-api/src/contract.generated.json",
        "crates/wms-api/src/server.generated.rs", "crates/wms-diag/data/libraries.json",
        "crates/wms-diag/data/license-texts.json.gz",
        "web/src/app/api/client.generated.ts"]
# In this order: the contract's program needs a Cargo.lock that fits, which cargo makes from the base's.
GENERATORS = [["cargo", "metadata", "--format-version", "1"], ["cargo", "run", "-q", "-p", "wms-contract"],
              [sys.executable, "scripts/rust/libraries.py"]]
ATTRIBUTES = """docs/plans/parity/*.md merge=parity-rows
docs/plans/go-inventory-map.json merge=go-map
docs/plans/PARITY.md merge=plan-page
docs/plans/GO-REMOVAL.md merge=plan-page
""" + "".join(f"{f} merge=made\n" for f in MADE)


def driver(kind, old, ours, theirs):
    """Called by git for one file: the result goes into `ours`; the exit code says whether it is clean."""
    if kind == "made":
        # As bytes: one of them is packed.
        pathlib.Path(ours).write_bytes(pathlib.Path(theirs).read_bytes())
        if os.environ.get("MERGE_BASE_MADE"):
            pathlib.Path(os.environ["MERGE_BASE_MADE"]).touch()
        return 0
    text, clean = KINDS[kind](*(pathlib.Path(p).read_bytes().decode() for p in (old, ours, theirs)))
    pathlib.Path(ours).write_bytes(text.encode())
    return 0 if clean else 1


def generate():
    """Makes the generated files again. Says whether it could."""
    if not shutil.which("cargo"):
        print("There is no cargo here. Run `merge-base.py --generate` where there is, before pushing.", file=sys.stderr)
        return False
    os.chdir(subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip())
    for command in GENERATORS:
        print("$", " ".join(command[-2:]), flush=True)
        if subprocess.run(command, stdout=subprocess.DEVNULL).returncode:
            print("That failed: fix it and run `merge-base.py --generate` again.", file=sys.stderr)
            return False
    return True


def commit_made(amend):
    changed = [f for f in MADE if pathlib.Path(f).exists() and subprocess.run(["git", "diff", "--quiet", "--", f]).returncode]
    if changed:
        how = ["--amend", "--no-edit"] if amend else ["-m", "Generated files made again after a merge"]
        subprocess.run(["git", "commit", "-q", *how, "--", *changed], check=True)


def main(args):
    if args[:1] == ["--driver"]:
        return driver(*args[1:5])
    if args == ["--generate"]:
        if not generate():
            return 1
        commit_made(amend=False)
        return 0
    base = args[0] if args else "origin/rust-server-0.10"
    with tempfile.TemporaryDirectory() as d:
        # Copies outside the checkout: the merge itself may change or add this file.
        me, attributes = pathlib.Path(d, "merge-base.py"), pathlib.Path(d, "attributes")
        me.write_bytes(pathlib.Path(__file__).read_bytes())
        attributes.write_text(ATTRIBUTES)
        settings = ["-c", f"core.attributesFile={attributes.as_posix()}"]
        for kind in [*KINDS, "made"]:
            command = f'"{pathlib.Path(sys.executable).as_posix()}" "{me.as_posix()}" --driver {kind} %O %A %B'
            settings += ["-c", f"merge.{kind}.name={kind}", "-c", f"merge.{kind}.driver={command}"]
        note = pathlib.Path(d, "made")
        code = subprocess.run(["git", *settings, "merge", "--no-edit", base],
                              env={**os.environ, "MERGE_BASE_MADE": str(note)}).returncode
        if not note.exists():
            return code
        if code:
            print("Generated files were changed on both sides and hold the base's copy for now. Settle the conflicts, "
                  "commit, then run `merge-base.py --generate`.", file=sys.stderr)
            return code
        if not generate():
            return 1
        commit_made(amend=True)
        return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
