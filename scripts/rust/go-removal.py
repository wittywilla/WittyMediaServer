#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""The Go-removal ledger (docs/plans/GO-REMOVAL.md). No Go is left; what the Go server gave is listed in
docs/plans/GO-INVENTORY.json, and this matches it against the Rust server (rust-inventory.py): every route, setting,
flag, environment variable, host API call, job and event either has its Rust replacement, a parity row marked dropped,
or is unmatched.

    python3 scripts/rust/go-removal.py                   prints the table by owner
    python3 scripts/rust/go-removal.py --unmatched OWNER   lists that owner's unmatched entries
    python3 scripts/rust/go-removal.py --planned OWNER     abilities being built (planned in Rust's contract or in the map)
    python3 scripts/rust/go-removal.py --rows OWNER        the parity rows todo or partial in that owner's part

A match that the names alone can't make is written by its owner in docs/plans/go-inventory-map.json:
    {"route GET /api/themes": "route GET /api/v2/themes"}   the Rust entry that replaces it
    {"setting foo.bar": "dropped LAY-005"}                   a parity row marked dropped, with the owner's OK
"""
import fnmatch
import json
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent
INVENTORY = ROOT / "docs/plans/GO-INVENTORY.json"
MAP = ROOT / "docs/plans/go-inventory-map.json"
PARITY = ROOT / "docs/plans/parity"
ROW = re.compile(r"^\|\s*([A-Z][A-Z0-9]{1,5}-\d{3,4})\s*\|")
GO_PATH = re.compile(r"\b((?:internal|pkg|cmd|web|themes|scripts)/[\w./-]+?\.go)\b")
OUTCOMES = ["covered", "same", "planned", "dropped", "unmatched"]
# Tables and columns are how Go kept its data, not what a person can do: listed for reference ("is that data kept
# somewhere?"), never counted as a gap, so no one rebuilds Go's schema to tick a box.
SHAPES = {"table", "column"}
# Likewise Go's own goroutines and loops (what a person sees of them is its task, task-type:, or its parity row), and
# the operating system's variables, which every program reads.
SHAPE_JOBS = ("bg:", "loop:", "periodic:", "task:")  # task: is a task's title; its kind (task-type:) is the ability
OS_ENV = {"HOME", "PATH", "APPDATA", "LOCALAPPDATA", "PROGRAMDATA", "PROGRAMFILES", "PROGRAMFILES(X86)", "USERPROFILE",
          "TMPDIR", "TEMP", "TMP", "SYSTEMROOT", "WINDIR", "USER", "USERNAME", "SHELL", "LANG", "LC_ALL", "TERM",
          "DISPLAY", "WAYLAND_DISPLAY", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_RUNTIME_DIR",
          "XDG_STATE_HOME", "XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE", "COMSPEC", "PATHEXT", "HOSTNAME", "LOGNAME",
          "SUDO_USER", "SNAP", "FLATPAK_ID", "APPIMAGE", "CONTAINER", "INVOCATION_ID", "NOTIFY_SOCKET", "LISTEN_FDS",
          "LISTEN_PID", "COMPUTERNAME", "PROCESSOR_ARCHITECTURE", "NUMBER_OF_PROCESSORS", "OS"}


def shape(kind, key):
    return kind in SHAPES or (kind == "job" and key.startswith(SHAPE_JOBS)) or (kind == "env" and key in OS_ENV)
KINDS = ["route", "setting", "table", "column", "flag", "env", "hostcall", "job", "event", "capability"]


def rules():
    return json.loads((HERE / "go-removal.json").read_text())


def owner_of(path, rs):
    return next(owner for glob, owner in rs if fnmatch.fnmatch(path, glob))


def cells(line):
    return [c.strip().replace("\0", "|") for c in line.strip().strip("|").replace("\\|", "\0").split("|")]


def parity_rows():
    """Every parity row: (id, status, the Go files its Go source names, its feature text)."""
    out = []
    for page in sorted(PARITY.glob("*.md")):
        head = None
        for line in page.read_text(encoding="utf-8").splitlines():
            if line.startswith("| ID |"):
                head = cells(line) if "Go source" in line else None
            elif head and ROW.match(line):
                row = cells(line)
                get = lambda name: row[head.index(name)] if len(row) > head.index(name) else ""
                status = (get("Status").split() or ["todo"])[0].strip("`").lower()
                paths = sorted(set(GO_PATH.findall(get("Go source"))))
                out.append((row[0], status, paths, get("Feature")))
    return out


# ---------------------------------------------------------------- matching the inventory


def norm(kind, key):
    """The form two inventories are compared in: routes without /api or /api/v2 and with {} for every parameter,
    host calls without the case of their first letter, flags without the program's name."""
    if kind == "route":
        method, _, path = key.partition(" ")
        path = re.sub(r"\{[^}]*\}|:\w+", "{}", path).rstrip("/")
        path = re.sub(r"^/api(/v2)?(?=/|$)", "", path) or "/"
        return f"{method} {path}"
    if kind == "hostcall":
        return key[:1].lower() + key[1:]
    if kind == "flag":
        return key.split(" ", 1)[-1]
    if kind == "job":
        return key.split(":", 1)[-1] if key.startswith("task-type:") else key
    if kind == "setting":
        # Go's dataDir and Rust's config file's data-dir are one setting; where Rust keeps it is no matter.
        key = key.split(":", 1)[-1] if key.startswith(("config:", "stored:")) else key
        return re.sub(r"[-_]", "", key).lower()
    return key


def rust_inventory():
    out = subprocess.run([sys.executable, str(HERE / "rust-inventory.py")], cwd=ROOT, capture_output=True, text=True)
    if out.returncode != 0:
        raise SystemExit(f"rust-inventory.py failed:\n{out.stderr[-2000:]}")
    return json.loads(out.stdout)


# Go that exists only so old things keep working: importers of 0.9 data, database migrations, old API aliases, old
# client and module support. 0.10.0 keeps no backwards compatibility, so these are dropped, never counted as gaps.
COMPAT_FILE = re.compile(r"(migrat|legacy|compat|deprecat|import(er)?s?[_.]|upgrade|oldclient|v1alias|alias)", re.I)
COMPAT_KEY = re.compile(r"(/legacy|/compat|/v1/|migrat|deprecat|legacy|compat)", re.I)
NO_COMPAT = "dropped: no backwards compatibility in 0.10.0"


def route_owner(key, route_rules):
    """Go registers every route in one file, so a route is owned by what it serves: the longest path rule it is under."""
    path = key.split(" ", 1)[-1]
    hits = [(len(prefix), owner) for prefix, owner in route_rules if path == prefix or path.startswith(prefix + "/")]
    return max(hits)[1] if hits else None


def match(go, rust, rows, manual, rs, route_rules=(), job_rules=None, bridges=None):
    job_rules = job_rules or {}
    bridges = {k: v for k, v in (bridges or {}).items() if k != "why"}
    caps = {}
    """What became of each ability the Go server had. Outcomes:
    (A host call the module host declares and doesn't answer is unmatched until it answers and a test calls it.)
    covered    its owner named the Rust feature that gives the same ability or better, and the test that proves it
               (go-inventory-map.json: {"covered-by": "<feature> + <test>", "differs": "<how>"});
    same       Rust has the same route, key or name (renamed or redesigned things are covered, not same);
    planned    Rust's contract has it and doesn't answer it yet;
    dropped    a parity row marked dropped with the owner's OK, or only there for compatibility (0.10.0 keeps none);
    unmatched  nothing gives that ability yet: it would be lost.
    Matching never asks for Go's shape: the Rust side may merge, rename or replace it (with SDUI, say)."""
    by_kind = {}
    for e in rust["entries"]:
        if e.get("answered") is False:  # declared in the Host API, not answered: unmatched until a test calls it
            continue
        # Other names one entry answers to: a setting's stored key, a host call's route on the module host.
        aliases = [e.get("storedAs")] if e.get("storedAs") else []
        if e["kind"] == "hostcall" and e.get("method") and e.get("path"):
            aliases.append(f"{e['method']} /host{e['path']}")
        for k in {norm(e["kind"], e["key"]), *(norm(e["kind"], x) for x in aliases)}:
            by_kind.setdefault(e["kind"], {})[k] = e
    dropped_text = [(rid, feature) for rid, status, _, feature in rows if status == "dropped"]
    known_rows = {rid: status for rid, status, _, _ in rows}
    result = []
    for e in go["entries"]:
        kind, key = e["kind"], e["key"]
        if shape(kind, key):
            continue
        where = e["where"][0] if isinstance(e["where"], list) else e["where"]
        path = where.split(":")[0]
        got = {"kind": kind, "key": key, "where": where, "owner": route_owner(key, route_rules) if kind == "route" else None}
        got["owner"] = got["owner"] or job_rules.get(key) if kind == "job" else got["owner"]
        got["owner"] = got["owner"] or owner_of(path, rs)
        said = manual.get(f"{kind} {key}")
        bridge = next(((pre, b) for pre, b in bridges.items() if path.startswith(pre)), None)
        if bridge:
            # A 0.9 module bridge's wire call: compatibility, dropped. The ability it stood for is a capability below.
            pre, b = bridge
            cap = next((c for c, wires in b["capabilities"].items() if key in wires), "anything else it answered")
            caps.setdefault((b["module"], cap), {"where": where, "owner": b["owner"]})
            got["outcome"], got["by"] = "dropped", f"0.9 module bridge; its ability is capability {b['module']}: {cap}"
        elif isinstance(said, dict) and said.get("planned"):
            # Being built: {"planned": "<owner>: <what will give it>", "by": "<parity row>"}. Not lost, so Go that gave
            # it may go, but listed (--planned) until a covered-by line replaces it. The row must be open, so a plan
            # can't hide an ability no one is building.
            rid = said.get("by", "")
            if known_rows.get(rid) in ("todo", "partial"):
                got["outcome"], got["by"] = "planned", f"{said['planned']} ({rid})"
            else:
                got["outcome"] = "unmatched"
                got["by"] = f"planned by {rid or 'no row'}, which isn't a parity row todo or partial"
        elif isinstance(said, dict) and said.get("covered-by"):
            ok = " + " in said["covered-by"]
            got["outcome"] = "covered" if ok else "unmatched"
            got["by"] = said["covered-by"] + ("" if ok else " (names no test)")
            if said.get("differs"):
                got["differs"] = said["differs"]
        elif isinstance(said, str) and said.startswith("dropped "):
            rid = said.split()[1]
            got["outcome"] = "dropped" if known_rows.get(rid) == "dropped" else "unmatched"
            got["by"] = rid if known_rows.get(rid) == "dropped" else f"{rid} isn't marked dropped"
        elif said == "compat" or COMPAT_FILE.search(path.rsplit("/", 1)[-1]) or COMPAT_KEY.search(key):
            got["outcome"], got["by"] = "dropped", NO_COMPAT
        else:
            hit = by_kind.get(kind, {}).get(norm(kind, key))
            if not hit and kind == "route" and key.startswith("ANY "):
                bare = norm(kind, key).split(" ", 1)[1]
                hit = next((v for k2, v in by_kind.get("route", {}).items() if k2.split(" ", 1)[1] == bare), None)
            if hit:
                got["outcome"] = "planned" if hit.get("status") == "planned" else "same"
                got["by"] = f"{hit['kind']} {hit['key']}"
            else:
                text = key.split(" ", 1)[-1] if kind == "route" else key
                rid = next((rid for rid, feature in dropped_text if f"`{key}`" in feature or f"`{text}`" in feature), None)
                got["outcome"] = "dropped" if rid else "unmatched"
                if rid:
                    got["by"] = rid
        result.append(got)
    for (module, cap), at in caps.items():
        key = f"{module}: {cap}"
        said = manual.get(f"capability {key}")
        got = {"kind": "capability", "key": key, "where": at["where"], "owner": at["owner"], "outcome": "unmatched"}
        if isinstance(said, dict) and said.get("covered-by"):
            ok = " + " in said["covered-by"]
            got["outcome"] = "covered" if ok else "unmatched"
            got["by"] = said["covered-by"] + ("" if ok else " (names no test)")
            if said.get("differs"):
                got["differs"] = said["differs"]
        result.append(got)
    return result


# ---------------------------------------------------------------- the table


def table(matched, owners):
    L = ["### The Go server's inventory, matched against Rust", "",
         "| Owner | Entries | Covered | Same in Rust | Planned in Rust | Dropped | Unmatched |",
         "|---|---:|---:|---:|---:|---:|---:|"]
    for owner in owners:
        ms = [m for m in matched if m["owner"] == owner]
        if ms:
            c = {o: sum(1 for m in ms if m["outcome"] == o) for o in OUTCOMES}
            L.append(f"| {owner} | {len(ms)} | " + " | ".join(str(c[o]) for o in OUTCOMES) + " |")
    c = {o: sum(1 for m in matched if m["outcome"] == o) for o in OUTCOMES}
    L.append(f"| **All** | **{len(matched)}** | " + " | ".join(f"**{c[o]}**" for o in OUTCOMES) + " |")
    L += ["", "By kind: " + ", ".join(
        f"{k} {sum(1 for m in matched if m['kind'] == k and m['outcome'] == 'unmatched')} unmatched of "
        f"{sum(1 for m in matched if m['kind'] == k)}" for k in KINDS if any(m['kind'] == k for m in matched)) + "."]
    return "\n".join(L)


def main():
    rs = rules()
    rows = parity_rows()
    manual = json.loads(MAP.read_text()) if MAP.exists() else {}
    matched = match(json.loads(INVENTORY.read_text()), rust_inventory(), rows, manual, rs["rules"],
                    rs.get("routeRules", []), rs.get("jobRules", {}), rs.get("bridges", {}))
    for flag, outcome in (("--unmatched", "unmatched"), ("--planned", "planned")):
        if flag in sys.argv:
            owner = sys.argv[sys.argv.index(flag) + 1]
            for m in matched:
                if m["outcome"] == outcome and m["owner"] == owner:
                    print(f"{m['kind']:9} {m['key']:60} {m['where']}" + (f"  {m['by']}" if m.get("by") else ""))
            return 0
    if "--rows" in sys.argv:
        # The parity rows still todo or partial whose Go source is in this owner's folders: done when built and
        # marked done (or dropped with the owner's OK) on their parity page, never in go-inventory-map.json.
        owner = sys.argv[sys.argv.index("--rows") + 1]
        for rid, status, paths, feature in rows:
            mine = sorted({p for p in paths if owner_of(p, rs["rules"]) == owner})
            if status in ("todo", "partial") and mine:
                print(f"{rid:10} {status:8} {', '.join(mine)[:70]:70} {feature[:80]}")
        return 0
    print(table(matched, list(rs["owners"])))
    return 0


if __name__ == "__main__":
    sys.exit(main())
