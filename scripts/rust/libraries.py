#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Rewrites the Rust packages in crates/wms-diag/data/libraries.json from Cargo.lock, through `cargo metadata`.

The licence page lists every package the program is built from. Run this after a dependency changes (the test
`every_rust_library_is_listed` says when). The web packages in the file are kept as they are.
"""

import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
FILE = ROOT / "crates" / "wms-diag" / "data" / "libraries.json"


def main() -> int:
    meta = json.loads(
        subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked", "--all-features"],
            cwd=ROOT,
            check=True,
            capture_output=True,
            text=True,
        ).stdout
    )
    server = []
    for p in meta["packages"]:
        if p.get("source") is None:
            continue  # one of ours
        url = p.get("repository") or p.get("homepage") or f"https://crates.io/crates/{p['name']}"
        licence = p.get("license") or "see the package's licence file"
        server.append({"g": "server", "n": p["name"], "v": p["version"], "l": licence, "u": url})
    server.sort(key=lambda e: (e["n"], e["v"]))
    others = [e for e in json.loads(FILE.read_text()) if e["g"] != "server"]
    FILE.write_text(json.dumps(server + others, ensure_ascii=False, separators=(",", ":")) + "\n")
    print(f"{len(server)} Rust packages, {len(others)} others")
    return 0


if __name__ == "__main__":
    sys.exit(main())
