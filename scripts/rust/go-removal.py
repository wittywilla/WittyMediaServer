#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""The Go-removal ledger: 0.10.0 leaves no Go in the server. Writes the generated part of docs/plans/GO-REMOVAL.md:

- every Go folder left, with its file count and the session that deletes it (scripts/rust/go-removal.json);
- the parity rows whose Go source is in that folder, by status: the folder goes when none is todo or partial;
- the mechanical inventory (docs/plans/GO-INVENTORY.json, made by go-inventory.py from the last Go commit) matched
  against the Rust server (rust-inventory.py): every route, setting, table, column, flag, environment variable,
  host API call, job and event either has its Rust replacement, a parity row marked dropped, or is unmatched.

    python3 scripts/rust/go-removal.py           rewrites the generated part of GO-REMOVAL.md
    python3 scripts/rust/go-removal.py --check   fails if it is out of date
    python3 scripts/rust/go-removal.py --planned OWNER    abilities being built (planned in Rust's contract or in the map)
    python3 scripts/rust/go-removal.py --rows OWNER       the parity rows todo or partial in that owner's folders
    python3 scripts/rust/go-removal.py --ci BASE  CI: the summary; fails only if this change removes Go that gave an
                                                  ability Rust doesn't have yet (covered or dropped is fine)
    python3 scripts/rust/go-removal.py --unmatched OWNER   lists that owner's unmatched entries

A folder may be deleted only when its rows are done or dropped and it has no unmatched entries. A match that the
names alone can't make is written by its owner in docs/plans/go-inventory-map.json:
    {"route GET /api/themes": "route GET /api/v2/themes"}   the Rust entry that replaces it
    {"setting foo.bar": "dropped LAY-005"}                   a parity row marked dropped, with the owner's OK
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
DOC = ROOT / "docs/plans/GO-REMOVAL.md"
INVENTORY = ROOT / "docs/plans/GO-INVENTORY.json"
MAP = ROOT / "docs/plans/go-inventory-map.json"
PARITY = ROOT / "docs/plans/parity"
BEGIN, END = "<!-- go-removal -->", "<!-- /go-removal -->"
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


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=True).stdout


def folder(path):
    parts = path.split("/")
    return "/".join(parts[:2]) if len(parts) > 2 else parts[0] if len(parts) > 1 else path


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


# ---------------------------------------------------------------- the page


def generated(go_files, rows, matched, rs, owners):
    # A folder shared by owners (internal/server's routes) is one line per owner.
    by_folder = {}
    for f in go_files:
        by_folder.setdefault((folder(f), owner_of(f, rs)), []).append(f)
    row_status = {}
    for rid, status, paths, _ in rows:
        for key in {(folder(p), owner_of(p, rs)) for p in paths}:
            row_status.setdefault(key, {}).setdefault(status, 0)
            row_status[key][status] += 1
    unmatched = {}
    for m in matched:
        if m["outcome"] == "unmatched":
            key = (folder(m["where"].split(":")[0]), m["owner"])
            unmatched[key] = unmatched.get(key, 0) + 1
    n_go = sum(1 for f in go_files if f.endswith(".go"))
    L = ["", f"**{n_go} .go files left** in {len({d for d, _ in by_folder})} folders"
         + (", and go.mod and go.sum" if len(go_files) > n_go else "") + ".", ""]
    if matched:
        L += ["### The inventory, matched against Rust", "",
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
            f"{sum(1 for m in matched if m['kind'] == k)}" for k in KINDS if any(m['kind'] == k for m in matched)) + ".", ""]
    L += ["### Folders", "",
          "A folder is deleted by its owner in the pull request that finishes its last row, or right after. "
          "Rows counts are the parity rows whose Go source is in that folder.", "",
          "| Folder | Go files | Deleted by | Rows todo | partial | done | dropped | Unmatched entries | Ready |",
          "|---|---:|---|---:|---:|---:|---:|---:|---|"]
    for (d, owner), files in sorted(by_folder.items(), key=lambda kv: (-len(kv[1]), kv[0])):
        st = row_status.get((d, owner), {})
        ready = not st.get("todo") and not st.get("partial") and not unmatched.get((d, owner)) and matched
        L.append(f"| `{d}` | {len(files)} | {owner} | {st.get('todo', 0)} | {st.get('partial', 0)} | "
                 f"{st.get('done', 0)} | {st.get('dropped', 0)} | {unmatched.get((d, owner), 0) if matched else '–'} | "
                 f"{'**yes**' if ready else ''} |")
    return "\n".join(L) + "\n"


def inventory_at(rev):
    """The Go inventory of another commit: its Go files (and the SQL beside them) unpacked, read by this
    go-inventory.py."""
    import shutil
    import tempfile
    files = [f for f in git("ls-tree", "-r", "--name-only", rev).splitlines() if f.endswith((".go", ".sql", "go.mod"))]
    with tempfile.TemporaryDirectory() as tmp:
        if files:
            archive = subprocess.run(["git", "archive", rev, "--", *files], cwd=ROOT, capture_output=True, check=True)
            subprocess.run(["tar", "-x", "-C", tmp], input=archive.stdout, check=True)
        (pathlib.Path(tmp) / "scripts/rust").mkdir(parents=True, exist_ok=True)
        shutil.copy(HERE / "go-inventory.py", pathlib.Path(tmp) / "scripts/rust/go-inventory.py")
        subprocess.run(["git", "init", "-q"], cwd=tmp, check=True)  # it names the commit it was made from
        out = subprocess.run([sys.executable, "scripts/rust/go-inventory.py", "--stdout"], cwd=tmp,
                             capture_output=True, text=True)
        if out.returncode != 0:
            raise SystemExit(f"go-inventory.py failed on {rev}:\n{out.stderr[-2000:]}")
        return json.loads(out.stdout)


def ci(base, new, rows, manual, rs, route_rules, job_rules, bridges):
    """The CI check: the numbers in the run's summary, and a failure only when this change removes Go that gave an
    ability Rust doesn't have yet. Any Go may go, from any folder, so long as every ability it removes is covered or
    dropped; deleting a whole folder is the same rule for each of its entries."""
    before, after = inventory_at(base), inventory_at("HEAD")
    now = {(e["kind"], e["key"]) for e in after["entries"]}
    removed = [e for e in before["entries"] if (e["kind"], e["key"]) not in now]
    rust = rust_inventory()
    judged = match({"entries": removed}, rust, rows, manual, rs, route_rules, job_rules, bridges)
    lost = [m for m in judged if m["outcome"] == "unmatched" and m["kind"] != "capability"]
    # A bridge's capability is lost when its last wire call goes and no Rust feature covers it.
    caps_now = {m["key"] for m in match(after, rust, rows, manual, rs, route_rules, job_rules, bridges) if m["kind"] == "capability"}
    lost += [m for m in match(before, rust, rows, manual, rs, route_rules, job_rules, bridges)
             if m["kind"] == "capability" and m["key"] not in caps_now and m["outcome"] == "unmatched"]
    text = DOC.read_text(encoding="utf-8")
    stale = text.split(BEGIN, 1)[1].split(END, 1)[0] != new
    report = ["## Go removal", "", new.split("### Folders")[0].strip(), ""]
    if removed:
        report.append(f"This change removes {len(removed)} Go inventory entries: "
                      f"{len(removed) - len([m for m in lost if m['kind'] != 'capability']) - sum(1 for e in removed if shape(e['kind'], e['key']))} abilities "
                      f"accounted for (in Rust, or dropped), {sum(1 for e in removed if shape(e['kind'], e['key']))} for reference only, "
                      f"{len(lost)} lost.")
    if lost:
        report.append("\n**These abilities would be lost:** give each a covered-by line (Rust feature + test) or a "
                      "dropped row in docs/plans/go-inventory-map.json, or keep its Go until Rust has it.\n")
        report += [f"- {m['owner']}: {m['kind']} `{m['key']}` ({m['where']})" for m in lost[:200]]
    if stale:
        report.append("\n_docs/plans/GO-REMOVAL.md is behind: run `python3 scripts/rust/go-removal.py` when convenient._")
    print("\n".join(report))
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as f:
            f.write("\n".join(report) + "\n")
    return 1 if lost else 0


def main():
    rs = rules()
    go_files = [f for f in git("ls-files", "*.go", "go.mod", "go.sum").splitlines() if f]
    rows = parity_rows()
    manual = json.loads(MAP.read_text()) if MAP.exists() else {}
    matched = []
    if INVENTORY.exists():
        matched = match(json.loads(INVENTORY.read_text()), rust_inventory(), rows, manual, rs["rules"],
                        rs.get("routeRules", []), rs.get("jobRules", {}),
                        rs.get("bridges", {}))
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
    new = generated(go_files, rows, matched, rs["rules"], list(rs["owners"]))
    if "--ci" in sys.argv:
        return ci(sys.argv[sys.argv.index("--ci") + 1], new, rows, manual, rs["rules"], rs.get("routeRules", []),
                  rs.get("jobRules", {}), rs.get("bridges", {}))
    text = DOC.read_text(encoding="utf-8")
    head, rest = text.split(BEGIN, 1)
    old, tail = rest.split(END, 1)
    if "--check" in sys.argv:
        if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
            with open(summary, "a", encoding="utf-8") as f:
                f.write("## Go removal\n" + new.split("### Folders")[0] + "\n")
        if new != old:
            print("docs/plans/GO-REMOVAL.md is out of date: run python3 scripts/rust/go-removal.py", file=sys.stderr)
            return 1
        print("GO-REMOVAL.md is up to date")
        return 0
    DOC.write_text(head + BEGIN + new + END + tail, encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
