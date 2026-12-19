#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Sums a Rust binary's text and rodata symbols into areas, and fails when one is over its limit ("areas" in budgets.json).

  CARGO_PROFILE_RELEASE_STRIP=none cargo build --release -p wms-server
  python3 scripts/rust/areas.py target/release/wittymediaserver

The binary must not be stripped. Each named symbol (from nm) goes to the crate its name starts with. Anything
that is not a Rust symbol, and every crate not listed below, counts as core.
"""
import collections
import json
import pathlib
import re
import subprocess
import sys

LIBRARY = {"wms_library", "wms_scan", "wms_play", "wms_metadata", "wms_pictures", "wms_media", "zune_jpeg", "zune_core",
           "image", "image_webp", "png", "gif", "ttf_parser", "ab_glyph", "ab_glyph_rasterizer", "encoding_rs"}
SYSTEM = {"wms_backup", "wms_diag", "wms_update", "wms_remote", "wms_net", "wms_notify", "wms_together", "wms_guard",
          "wms_instance", "wms_log", "wms_config", "wms_p2p", "sysinfo", "reqwest", "hyper_rustls",
          # Only remote access uses these: certificates from a certificate authority, self-signed ones, and the
          # network addresses it offers.
          "instant_acme", "rcgen", "yasna", "pem", "time", "time_core", "deranged", "num_conv", "powerfmt", "if_addrs"}


def area_of(crate):
    if crate in LIBRARY:
        return "library"
    if crate in SYSTEM:
        return "system"
    if crate in ("wms_modules", "wms_screens") or (crate.startswith("witty_") and crate != "witty_client_api"):
        return "modules"
    return "web" if crate == "wms_web" else "core"


def main():
    out = subprocess.run(["nm", "-S", "--size-sort", "-C", sys.argv[1]], capture_output=True, text=True, check=True).stdout
    sizes = collections.Counter()
    for line in out.splitlines():
        parts = line.split(" ", 3)
        if len(parts) < 4:
            continue
        name = re.sub(r"^impl\s+", "", re.sub(r"^(<|_<)+", "", parts[3]))
        m = re.match(r"([A-Za-z_][A-Za-z0-9_]*)::", name)
        sizes[area_of(m.group(1) if m else "")] += int(parts[1], 16)
    limits = json.loads((pathlib.Path(__file__).parent / "budgets.json").read_text())["areas"]
    failed = False
    # The areas share the binary budget: about 1.5 MB of the file (headers, unwind tables) is no area's, so the
    # limits add up to binaryMB less that, and one area's room is another's.
    print(f"areas    {sum(sizes[a] for a in limits) / 1e6:6.2f} MB  of {sum(limits.values()):.1f} shared")
    for area, limit in limits.items():
        mb = sizes[area] / 1e6
        over = mb > limit
        failed |= over
        print(f"{area:8} {mb:6.2f} MB  limit {limit}  {'OVER' if over else 'ok'}")
    sys.exit(1 if failed else 0)


main()
