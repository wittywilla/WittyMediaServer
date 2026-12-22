#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Joins the packages.json of each CI module job into one, for e2e.py. A module whose job left nothing behind is
listed as failed, so the report shows it instead of leaving it out.

  python3 scripts/e2e/merge-packages.py pkg --wanted '["wittydvd", ...]' --disc-maker bin/e2e-disc-maker --bluray-maker bin/e2e-bluray-maker
"""
import argparse
import json
import pathlib
import shutil

HERE = pathlib.Path(__file__).resolve().parent


def main():
    p = argparse.ArgumentParser()
    p.add_argument("folder")
    p.add_argument("--wanted", default="[]")
    p.add_argument("--disc-maker")
    p.add_argument("--bluray-maker")
    a = p.parse_args()
    folder = pathlib.Path(a.folder)
    folder.mkdir(parents=True, exist_ok=True)
    pins = json.loads((HERE / "modules.json").read_text())
    by_id = {m["id"]: m for m in pins["modules"]}
    out = {"built": [], "failed": [], "pending": [], "witty": pins["sdk"]["rev"]}
    for f in sorted(folder.glob("packages-*.json")):
        part = json.loads(f.read_text())
        out["built"] += part["built"]
        out["failed"] += part["failed"]
    seen = {m["id"] for m in out["built"] + out["failed"]}
    for mid in json.loads(a.wanted):
        if mid not in seen:
            m = by_id[mid]
            out["failed"].append({"id": mid, "repo": m["repo"], "rev": m["rev"], "owner": m["owner"],
                                  "why": "its CI build job didn't finish; see the module job's log"})
    for m in pins["modules"]:
        if m.get("pending"):
            out["pending"].append({"id": m["id"], "owner": m["owner"], "why": m["pending"], "rows": m.get("rows")})
    for key, made in (("discMaker", a.disc_maker), ("blurayMaker", a.bluray_maker)):
        if made:
            name = pathlib.Path(made).name
            shutil.copy(made, folder / name)
            (folder / name).chmod(0o755)
            out[key] = name
    (folder / "packages.json").write_text(json.dumps(out, indent=2))
    print(f"{len(out['built'])} built, {len(out['failed'])} failed, {len(out['pending'])} pending")


if __name__ == "__main__":
    main()
