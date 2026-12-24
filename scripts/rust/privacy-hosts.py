#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""GATE-019: every address written in the server's code is on the privacy list.

    python3 scripts/rust/privacy-hosts.py

Reads crates/*/src for http(s) addresses and for constants named *HOST* that hold a host name. The list is `services`
in crates/wms-diag/data/legal.json. Addresses that are never contacted (standards' names, the project's own pages) are
`NOT_CONTACTED` in crates/wms-diag/src/legal.rs, so there is one list of them: the Rust test beside it and this script
read the same one. Test code and comments are left out. Needs no build.
"""
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
LEGAL = ROOT / "crates/wms-diag/data/legal.json"
RULES = ROOT / "crates/wms-diag/src/legal.rs"

ADDRESS = re.compile(r"https?://([A-Za-z0-9.-]+)")
HOST_CONSTANT = re.compile(r'\b(?:const|static)\s+\w*HOST\w*\s*:[^=]*=\s*"([a-z0-9-]+(?:\.[a-z0-9-]+)+)"')


def under(host: str, listed: str) -> bool:
    listed = listed.lower().removeprefix("*.")
    return host == listed or host.endswith("." + listed)


def site(host: str) -> str:
    return ".".join(host.removeprefix("*.").split(".")[-2:])


def main() -> int:
    hosts = [h.lower() for s in json.loads(LEGAL.read_text(encoding="utf-8"))["services"] for h in s["hosts"]]
    block = re.search(r"const NOT_CONTACTED[^=]*=\s*&\[(.*?)\];", RULES.read_text(encoding="utf-8"), re.S)
    if not hosts or not block:
        print(f"the privacy list ({LEGAL}) or NOT_CONTACTED ({RULES}) wasn't found", file=sys.stderr)
        return 1
    not_contacted = re.findall(r'"([^"]+)"', block[1])
    bad, seen = [], 0
    for file in sorted(ROOT.glob("crates/*/src/**/*.rs")):
        name = file.relative_to(ROOT).as_posix()
        if file == RULES or "generated" in file.name or file.name == "tests.rs" or "/tests/" in name:
            continue
        # A file's test module is at its end; made-up addresses there are never contacted.
        text = file.read_text(encoding="utf-8").split("#[cfg(test)]")[0]
        for number, line in enumerate(text.splitlines(), 1):
            if line.lstrip().startswith("//"):
                continue
            for found in ADDRESS.findall(line) + HOST_CONSTANT.findall(line):
                host = found.strip(".-").lower()
                # No dot: not an internet name. A number: an address on this computer or the home network.
                if "." not in host or re.fullmatch(r"[0-9.]+", host) or host.endswith((".example", ".test", ".local")):
                    continue
                seen += 1
                if any(under(host, h) for h in hosts + not_contacted) or any(site(h) == site(host) for h in hosts):
                    continue
                bad.append(f"{name}:{number}: {host}")
    for line in bad:
        print(line)
    if bad:
        print(f"{len(bad)} address(es) aren't on the privacy list: add the service to crates/wms-diag/data/legal.json, "
              "or to NOT_CONTACTED in crates/wms-diag/src/legal.rs when nothing is ever contacted", file=sys.stderr)
        return 1
    print(f"ok: {seen} addresses in the code, each on the privacy list or never contacted")
    return 0


if __name__ == "__main__":
    sys.exit(main())
