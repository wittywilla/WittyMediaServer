#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""GATE-025 (and part of GATE-023): the modules a catalogue would offer are the ones this repository tests.

    python3 scripts/rust/catalogue-check.py                    generates the list from each module's own manifest
    python3 scripts/rust/catalogue-check.py --from id=FOLDER   reads that module's manifest from a local checkout
    python3 scripts/rust/catalogue-check.py --out FILE         also writes the generated list
    python3 scripts/rust/catalogue-check.py --catalog FILE     checks a catalogue file instead
    python3 scripts/rust/catalogue-check.py --published        checks the catalogue at the server's built-in address

The Rust server has no list of modules built into it, only the catalogue's address (OFFICIAL_URL in
crates/wms-modules/src/stores.rs), so there is no copy to drift. By default the list is generated from the witty.json
on the `testing` branch of every repository pinned in scripts/e2e/modules.json (network): a module that couldn't be
listed (no manifest, another id, a field a catalogue needs missing) fails. `--published` is for a release: nothing
published at the address or an unsigned catalogue fails, and so do a published module with no pin (so never built or
installed against this server) and a pinned module that was never published. For a workflow, never for a build.
"""
import argparse
import json
import pathlib
import re
import subprocess
import sys
import tempfile
import time
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parents[2]
BRANCH = "testing"
# What a catalogue entry is made from.
NEEDED = ("id", "name", "version", "publisher", "api", "server")


def fetch(address: str) -> bytes:
    last = None
    for attempt in range(3):
        time.sleep(attempt * 5)
        try:
            request = urllib.request.Request(address, headers={"User-Agent": "wms-ci"})
            with urllib.request.urlopen(request, timeout=60) as answer:
                return answer.read(16 << 20)
        except OSError as e:
            last = e
    raise SystemExit(f"{address}: {last}")


def git(folder: str, *args: str) -> str:
    done = subprocess.run(["git", "-C", folder, *args], capture_output=True, text=True, timeout=300)
    if done.returncode != 0:
        raise OSError((done.stderr.strip().splitlines() or ["git failed"])[-1])
    return done.stdout


def manifest(pin: dict, local: str | None) -> str:
    """The module's witty.json: from a local checkout, else from its testing branch."""
    path = "witty.json" if pin.get("dir", ".") == "." else f"{pin['dir']}/witty.json"
    if local:
        return (pathlib.Path(local) / path).read_text(encoding="utf-8")
    with tempfile.TemporaryDirectory() as folder:
        git(folder, "init", "-q")
        git(folder, "fetch", "-q", "--depth", "1", f"https://github.com/{pin['repo']}", BRANCH)
        return git(folder, "show", f"FETCH_HEAD:{path}")


def generate(pins: dict, local: dict) -> tuple[dict, list[str]]:
    modules, problems = [], []
    for mid, pin in sorted(pins.items()):
        try:
            said = json.loads(manifest(pin, local.get(mid)))
        except (OSError, ValueError, subprocess.TimeoutExpired) as e:
            problems.append(f"{mid}: no manifest could be read from {pin['repo']} ({BRANCH}): {e}")
            continue
        missing = [k for k in NEEDED if not said.get(k)]
        if missing:
            problems.append(f"{mid}: its witty.json has no {', '.join(missing)}")
        elif said["id"] != mid:
            problems.append(f"{mid}: pinned under that id, but its witty.json says {said['id']}")
        else:
            modules.append({k: said[k] for k in NEEDED} | {"repo": pin["repo"]})
    return {"modules": modules}, problems


def against_pins(catalog: dict, pins: dict) -> list[str]:
    listed = {m["id"] for m in catalog["modules"]}
    return ([f"{i}: in the catalogue, but not pinned in scripts/e2e/modules.json, so never built against this server"
             for i in sorted(listed - set(pins))]
            + [f"{i}: pinned in scripts/e2e/modules.json, but not in the catalogue"
               for i in sorted(set(pins) - listed) if not pins[i].get("pending")])


def published() -> bytes:
    stores = (ROOT / "crates/wms-modules/src/stores.rs").read_text(encoding="utf-8")
    url = re.search(r'const OFFICIAL_URL: &str = "(https://[^"]+)";', stores)
    if not url:
        sys.exit("crates/wms-modules/src/stores.rs has no OFFICIAL_URL")
    raw = fetch(url[1])
    if not fetch(url[1] + ".sig").strip():
        sys.exit(f"{url[1]}.sig is empty: the server refuses an unsigned catalogue")
    return raw


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    which = p.add_mutually_exclusive_group()
    which.add_argument("--catalog", help="check this catalogue file")
    which.add_argument("--published", action="store_true", help="check the published catalogue (a release)")
    p.add_argument("--from", action="append", default=[], dest="local", metavar="ID=FOLDER",
                   help="read a module's manifest from a local checkout")
    p.add_argument("--out", help="write the generated list here")
    a = p.parse_args()
    pins = {m["id"]: m for m in json.loads((ROOT / "scripts/e2e/modules.json").read_text())["modules"]}
    problems: list[str] = []
    if a.catalog:
        catalog = json.loads(pathlib.Path(a.catalog).read_bytes())
    elif a.published:
        catalog = json.loads(published())
    else:
        catalog, problems = generate(pins, dict(x.split("=", 1) for x in a.local))
        if a.out:
            pathlib.Path(a.out).write_text(json.dumps(catalog, indent=2) + "\n", encoding="utf-8")
    # A module with a problem above is not listed: it isn't named a second time.
    named = {line.split(":", 1)[0] for line in problems}
    problems += [line for line in against_pins(catalog, pins) if line.split(":", 1)[0] not in named]
    for line in problems:
        print(line)
    if problems:
        return 1
    print(f"ok: {len(catalog['modules'])} modules, each one pinned for the end-to-end run")
    return 0


if __name__ == "__main__":
    sys.exit(main())
