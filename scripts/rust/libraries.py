#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Rewrites the Rust packages in crates/wms-diag/data/libraries.json from Cargo.lock, through `cargo metadata`.

The licence page lists every package the program is built from. Run this after a dependency changes (the test
`every_rust_library_is_listed` says when). The web packages in the file are kept as they are.

It also writes crates/wms-diag/data/license-texts.json.gz: the licence files each package ships, each text kept once.
The web packages' texts are read from web/node_modules (run `npm ci` in web first); without it, those already in the
file are kept. A Rust package that ships no licence file but may be used under the MIT licence gets that licence's standard
text (crates/wms-diag/data/standard) with its authors named, and so do the programs in written.json.
"""

import gzip
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
FILE = ROOT / "crates" / "wms-diag" / "data" / "libraries.json"


TEXTS = ROOT / "crates" / "wms-diag" / "data" / "license-texts.json.gz"
LICENCE_FILE = re.compile(r"(?i)^(licen[sc]e|copying|copyright|unlicense|notice)([-_.].*)?$")
# Entries of written.json whose texts come with a web package: the name's first word, and where the files are.
# Material's icons are Apache-2.0, whose text pdf.js ships unchanged.
WRITTEN = {"pdf.js's": "pdfjs-dist/wasm", "Material Icons": "pdfjs-dist"}
# Entries of written.json whose texts are files of this repository: the fonts the server serves.
FONTS = {
    "Inter (font)": "Inter-OFL.txt",
    "Nunito (font)": "Nunito-OFL.txt",
    "Source Sans 3 (font)": "SourceSans3-OFL.txt",
    "Source Serif 4 (font)": "SourceSerif4-OFL.txt",
    "JetBrains Mono (font)": "JetBrainsMono-OFL.txt",
    "Witty Narrow, Witty Mono and Witty Serif (fonts)": "Witty-guide-OFL.txt",
}
STANDARD = FILE.parent / "standard"
# Licences whose text is the same for everyone, for a Rust package that ships none, and below
# programs in written.json, by the start of their licence, and the standard text it has.
PUBLIC = {"Unlicense": "Unlicense.txt", "CC0-1.0": "CC0-1.0.txt"}
PROGRAMS = {"GPL-2.0": "GPL-2.0.txt", "GPL-3.0": "GPL-3.0.txt", "MIT": "MIT.txt"}


def licence_files(folder: pathlib.Path) -> list[str]:
    if not folder.is_dir():
        return []
    found = sorted(f for f in folder.iterdir() if f.is_file() and LICENCE_FILE.match(f.name))
    return [f.read_text(errors="replace").replace("\r\n", "\n").strip() for f in found]


def mit_of(holders: str) -> str:
    return (STANDARD / "MIT.txt").read_text().strip().replace("{holders}", holders)


def programs() -> dict[str, list[str]]:
    found = {}
    for entry in json.loads((FILE.parent / "written.json").read_text()):
        name = next((f for start, f in PROGRAMS.items() if entry["license"].startswith(start)), None)
        if entry["group"] == "programs" and name:
            text = (STANDARD / name).read_text().strip().replace("{holders}", "its authors")
            found[f"{entry['group']}/{entry['name']}/"] = [text]
    return found


def write_texts(folders: dict[str, pathlib.Path], mit: dict[str, str], others: list[dict]) -> int:
    old = json.loads(gzip.decompress(TEXTS.read_bytes())) if TEXTS.exists() else {"texts": [], "components": {}}
    found: dict[str, list[str]] = {key: licence_files(folder) for key, folder in folders.items()}
    # Our own packages in another repository carry no file of their own: the project's licence is theirs.
    own = (ROOT / "LICENSE").read_text().strip()
    for key, texts in found.items():
        if not texts and key.startswith("server/witty"):
            found[key] = [own]
        elif not texts and key in mit:
            found[key] = [mit_of(mit[key])]
    found |= programs()
    for e in json.loads(FILE.read_text()):
        key = f"{e['g']}/{e['n']}/{e['v']}"
        if e["g"] == "server" and e["l"] in PUBLIC and not found.get(key):
            found[key] = [(STANDARD / PUBLIC[e["l"]]).read_text().strip()]
    for name, file in FONTS.items():
        text = (ROOT / "web" / "public" / "fonts" / file).read_text().replace("\r\n", "\n").strip()
        found[f"data/{name}/"] = [text]
    modules = ROOT / "web" / "node_modules"
    # The canvas package's builds for each system carry no licence file of their own: it is the package's.
    home = lambda n: re.sub(r"^(@napi-rs/canvas)-.*", r"\1", n)
    web = {f"{e['g']}/{e['n']}/{e['v']}": modules / home(e["n"]) for e in others if e["g"] == "web"}
    for name, folder in WRITTEN.items():
        written = json.loads((TEXTS.parent / "written.json").read_text())
        for entry in written:
            if entry["name"].startswith(name):
                web[f"{entry['group']}/{entry['name']}/"] = modules / folder
    for key, folder in web.items():
        if modules.is_dir():
            found[key] = licence_files(folder)
        elif key in old["components"]:
            found[key] = [old["texts"][i] for i in old["components"][key]]
    texts = sorted({t for parts in found.values() for t in parts if t})
    at = {t: i for i, t in enumerate(texts)}
    components = {key: [at[t] for t in parts if t] for key, parts in sorted(found.items())}
    components = {key: parts for key, parts in components.items() if parts}
    data = json.dumps({"texts": texts, "components": components}, ensure_ascii=False, separators=(",", ":"))
    TEXTS.write_bytes(gzip.compress(data.encode(), 9, mtime=0))
    return len(components)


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
    folders, mit = {}, {}
    for p in meta["packages"]:
        if p.get("source") is None:
            continue  # one of ours
        url = p.get("repository") or p.get("homepage") or f"https://crates.io/crates/{p['name']}"
        licence = p.get("license") or "see the package's licence file"
        server.append({"g": "server", "n": p["name"], "v": p["version"], "l": licence, "u": url})
        key = f"server/{p['name']}/{p['version']}"
        folders[key] = pathlib.Path(p["manifest_path"]).parent
        if "MIT" in re.split(r"\s+OR\s+|/", licence):
            authors = [re.sub(r"\s*<[^>]*>", "", a).strip() for a in p.get("authors") or []]
            mit[key] = ", ".join(a for a in authors if a) or f"the authors of {p['name']}"
    server.sort(key=lambda e: (e["n"], e["v"]))
    others = [e for e in json.loads(FILE.read_text()) if e["g"] != "server"]
    FILE.write_text(json.dumps(server + others, ensure_ascii=False, separators=(",", ":")) + "\n")
    with_text = write_texts(folders, mit, others)
    print(f"{len(server)} Rust packages, {len(others)} others, {with_text} with licence texts")
    return 0


if __name__ == "__main__":
    sys.exit(main())
