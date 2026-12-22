#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""GATE-025 (and part of GATE-023): the catalogue the server reads is published, and the modules in it are the ones
this repository tests.

    python3 scripts/rust/catalogue-check.py                    reads the address built into the server (network)
    python3 scripts/rust/catalogue-check.py --catalog FILE     reads a file instead

The Rust server has no list of modules built into it, only the catalogue's address (OFFICIAL_URL in
crates/wms-modules/src/stores.rs), so there is no copy to drift. What can still go wrong is checked: nothing is
published at that address, or it is unsigned; a published module has no pin in scripts/e2e/modules.json and so is never
built or installed against this server; a pinned module was never published. For a workflow, never for a build.
"""
import argparse
import json
import pathlib
import re
import sys
import time
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parents[2]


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


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--catalog", help="a catalogue file instead of the published one")
    a = p.parse_args()
    stores = (ROOT / "crates/wms-modules/src/stores.rs").read_text(encoding="utf-8")
    url = re.search(r'const OFFICIAL_URL: &str = "(https://[^"]+)";', stores)
    if not url:
        sys.exit("crates/wms-modules/src/stores.rs has no OFFICIAL_URL")
    if a.catalog:
        raw = pathlib.Path(a.catalog).read_bytes()
    else:
        raw = fetch(url[1])
        if not fetch(url[1] + ".sig").strip():
            sys.exit(f"{url[1]}.sig is empty: the server refuses an unsigned catalogue")
    published = {m["id"] for m in json.loads(raw)["modules"]}
    pins = {m["id"]: m for m in json.loads((ROOT / "scripts/e2e/modules.json").read_text())["modules"]}
    problems = [f"{i}: published, but not pinned in scripts/e2e/modules.json, so never built against this server"
                for i in sorted(published - set(pins))]
    problems += [f"{i}: pinned in scripts/e2e/modules.json, but not published"
                 for i in sorted(set(pins) - published) if not pins[i].get("pending")]
    for line in problems:
        print(line)
    if problems:
        return 1
    print(f"ok: {len(published)} modules published, each one pinned for the end-to-end run")
    return 0


if __name__ == "__main__":
    sys.exit(main())
