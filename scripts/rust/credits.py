#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Credits every third-party component in the server, with its licence text.

  python3 scripts/rust/credits.py           writes crates/wms-credits/credits.json and CREDITS.md
  python3 scripts/rust/credits.py --check   fails if either would change, or a licence is missing or not allowed

Components: the crates of wms-server and the tray (every target we ship), the npm packages the web app bundles
(web/package-lock.json, texts from web/node_modules: run `npm ci --ignore-scripts` first), the fonts and the
other things under web/public that carry their own licence, and the separate programs in the release archives.
"""
import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
JSON_OUT = ROOT / "crates/wms-credits/credits.json"
MD_OUT = ROOT / "CREDITS.md"
TARGETS = [
    "x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl", "x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc",
    "x86_64-apple-darwin", "aarch64-apple-darwin", "x86_64-unknown-freebsd",
]
PACKAGES = ["wms-server", "wittymediaserver-tray"]
OWN_GIT = "wittywilla/WittyModule"

ALLOWED = {
    "MIT", "MIT-0", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "Unicode-3.0", "Unicode-DFS-2016",
    "MPL-2.0", "CC0-1.0", "OFL-1.1", "BSL-1.0", "GPL-2.0-or-later", "0BSD", "Unlicense", "CDLA-Permissive-2.0",
    "LicenseRef-Public-Domain",
}
ALLOWED_PREFIX = ("LGPL-", "GPL-3.0", "AGPL-3.0")
TEXT_NAME = re.compile(r"^(licen[sc]e|copying|notice|unlicense)", re.I)

# Things we ship that are not packages. A text of None means the licence text is not in this repository.
FONT_DIR = "web/public/fonts"
FONTS = [
    ("Inter", "4.1", "Inter-OFL.txt", "https://github.com/rsms/inter"),
    ("Nunito", "", "Nunito-OFL.txt", "https://github.com/googlefonts/nunito"),
    ("Source Sans 3", "", "SourceSans3-OFL.txt", "https://github.com/adobe-fonts/source-sans"),
    ("Source Serif 4", "", "SourceSerif4-OFL.txt", "https://github.com/adobe-fonts/source-serif"),
    ("JetBrains Mono", "", "JetBrainsMono-OFL.txt", "https://github.com/JetBrains/JetBrainsMono"),
]
NATURAL_EARTH = (
    "Natural Earth: free vector and raster map data, naturalearthdata.com. Natural Earth is in the public domain: "
    "no permission is needed to use, copy, modify or sell the data."
)
PDFJS_WASM = "web/node_modules/pdfjs-dist/wasm/"
CC0_NOTE = (
    "Dedicated to the public domain under CC0 1.0 Universal: https://creativecommons.org/publicdomain/zero/1.0/legalcode"
)
# (name, licence, link, licence files under the repository or a text of its own; None means the standard text)
OTHERS = [
    ("Material Icons (some shapes in web/src/icons.tsx)", "Apache-2.0", "https://github.com/google/material-design-icons", None, "icons"),
    ("Natural Earth 1:110m land (web/public/world-land.txt)", "LicenseRef-Public-Domain", "https://www.naturalearthdata.com", NATURAL_EARTH, "icons"),
    ("OpenJPEG (inside pdf.js)", "BSD-2-Clause", "https://github.com/uclouvain/openjpeg", [PDFJS_WASM + "LICENSE_OPENJPEG"], "native"),
    ("PDFium JBIG2 (inside pdf.js)", "BSD-3-Clause", "https://pdfium.googlesource.com/pdfium", [PDFJS_WASM + "LICENSE_JBIG2"], "native"),
    ("qcms (inside pdf.js)", "MIT", "https://github.com/FirefoxGraphics/qcms", [PDFJS_WASM + "LICENSE_QCMS"], "native"),
    ("CGATS001Compat ICC profile (inside pdf.js)", "CC0-1.0", "https://github.com/mozilla/pdf.js", CC0_NOTE, "native"),
]
# Separate programs in the release archives: the licence text ships with each program, the source is offered here.
X264 = "b35605ace3ddf7c1a5d67a2eb553f034aef41d55"
PROGRAMS = [
    ("FFmpeg", "9.0.2", "GPL-2.0-or-later", "https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz",
     "Run as a separate program; versions as pinned in scripts/ffmpeg.lock and scripts/build-ffmpeg-static.sh. The 32-bit Linux builds (johnvansickle.com) are the same FFmpeg line.", "GPL-2.0-or-later.txt"),
    ("libx264 (inside FFmpeg)", "stable " + X264[:8], "GPL-2.0-or-later",
     f"https://code.videolan.org/videolan/x264/-/archive/{X264}/x264-{X264}.tar.gz", "", "GPL-2.0-or-later.txt"),
    ("LAME (inside FFmpeg)", "3.100", "LGPL-2.1-or-later",
     "https://downloads.sourceforge.net/project/lame/lame/3.100/lame-3.100.tar.gz", "", "LGPL-2.1-or-later.txt"),
    ("Opus (inside FFmpeg)", "1.5.2", "BSD-3-Clause", "https://downloads.xiph.org/releases/opus/opus-1.5.2.tar.gz", "", None),
]


OFFER = (
    "The source of this program, as built into the release, is available from {link}. If you cannot get it there, "
    "ask at https://github.com/wittywilla/WittyMediaServer/issues and it will be sent to you."
)


def run(cmd, cwd=ROOT):
    done = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    if done.returncode:
        sys.exit(f"credits: {' '.join(cmd)} failed:\n{done.stderr}")
    return done.stdout


def clean(text):
    return "\n".join(line.rstrip() for line in text.replace("\r\n", "\n").replace("\r", "\n").split("\n")).strip() + "\n"


def read_text(path):
    return clean(Path(path).read_bytes().decode("utf-8", "replace"))


def licence_files(folder, stop):
    """The licence files in folder, or in the nearest parent up to stop (a repository's root)."""
    folder = Path(folder)
    while True:
        found = sorted(p for p in folder.iterdir() if p.is_file() and TEXT_NAME.match(p.name) and p.stat().st_size < 400_000)
        if found or folder == stop or folder.parent == folder:
            return found
        folder = folder.parent


def spdx(expr):
    expr = expr.replace("/", " OR ").replace(" or ", " OR ").replace(" and ", " AND ")
    return re.sub(r"\s+", " ", expr).strip()


def atoms(expr):
    out, skip = set(), False
    for t in re.findall(r"[^\s()]+", expr):
        if skip:
            skip = False
        elif t == "WITH":
            skip = True
        elif t not in ("OR", "AND"):
            out.add(t)
    return sorted(out)


def allowed(expr):
    """True when the SPDX expression may be shipped in an AGPL-3.0 program: an OR needs one branch, an AND all."""
    tokens = re.findall(r"\(|\)|[^\s()]+", expr)
    pos = 0

    def ok(licence):
        licence = licence.rstrip("+") if licence.endswith("+") and licence[:-1] in ("GPL-2.0", "LGPL-2.1", "LGPL-3.0") else licence
        if licence == "GPL-2.0":
            return False
        return licence in ALLOWED or licence.startswith(ALLOWED_PREFIX)

    def parse_or():
        nonlocal pos
        result = parse_and()
        while pos < len(tokens) and tokens[pos] == "OR":
            pos += 1
            right = parse_and()
            result = result or right
        return result

    def parse_and():
        nonlocal pos
        result = parse_atom()
        while pos < len(tokens) and tokens[pos] == "AND":
            pos += 1
            right = parse_atom()
            result = result and right
        return result

    def parse_atom():
        nonlocal pos
        if pos >= len(tokens):
            return False
        token = tokens[pos]
        pos += 1
        if token == "(":
            result = parse_or()
            pos += 1  # the closing bracket
            return result
        if pos < len(tokens) and tokens[pos] == "WITH":
            pos += 2
        return ok(token)

    try:
        return parse_or() and pos == len(tokens)
    except IndexError:
        return False


def cargo_components(problems):
    meta = json.loads(run(["cargo", "metadata", "--format-version", "1", "--locked"]))
    by_id = {(p["name"], p["version"]): p for p in meta["packages"]}
    wanted = set()
    for package in PACKAGES:
        for target in TARGETS:
            out = run(["cargo", "tree", "--locked", "-p", package, "-e", "normal", "--target", target, "--prefix", "none", "--format", "{p}"])
            for line in out.splitlines():
                parts = line.split()
                if len(parts) >= 2 and parts[1].startswith("v"):
                    wanted.add((parts[0], parts[1][1:]))
    result = []
    own_sdk = None
    for key in sorted(wanted):
        pkg = by_id.get(key)
        if pkg is None:
            problems.append(f"crate {key[0]} {key[1]} is not in cargo metadata")
            continue
        source = pkg.get("source")
        if not source:
            continue  # ours, in this repository
        folder = Path(pkg["manifest_path"]).parent
        stop = next((p for p in [folder, *folder.parents] if p.parent.parent.name in ("checkouts", "src")), folder)
        if OWN_GIT in source:
            if own_sdk is None:
                files = licence_files(folder, stop)
                own_sdk = {
                    "kind": "crate", "name": "WittyModule SDK", "version": source.rsplit("#", 1)[-1][:8], "license": "AGPL-3.0-or-later",
                    "source": "https://github.com/wittywilla/WittyModule", "files": files,
                }
            continue
        licence = pkg.get("license")
        files = licence_files(folder, stop)
        if not licence:
            problems.append(f"crate {key[0]} {key[1]} declares no licence")
            licence = "UNKNOWN"
        result.append({
            "kind": "crate", "name": pkg["name"], "version": pkg["version"], "license": spdx(licence),
            "source": pkg.get("repository") or pkg.get("homepage") or f"https://crates.io/crates/{pkg['name']}", "files": files,
        })
    if own_sdk:
        result.append(own_sdk)
    return result


def repo_url(meta, name):
    repo = meta.get("repository")
    url = repo.get("url") if isinstance(repo, dict) else repo
    if url:
        url = re.sub(r"^git\+", "", url)
        url = re.sub(r"^(git|ssh)://(git@)?", "https://", url)
        url = re.sub(r"^github:", "https://github.com/", url)
        url = re.sub(r"\.git$", "", url)
        if re.match(r"^[\w.-]+/[\w.-]+$", url):
            url = "https://github.com/" + url
        if url.startswith("https://"):
            return url
    return meta.get("homepage") or f"https://www.npmjs.com/package/{name}"


def npm_components(problems):
    web = ROOT / "web"
    lock = json.loads((web / "package-lock.json").read_text())
    if not (web / "node_modules").is_dir():
        problems.append("web/node_modules is missing: run `cd web && npm ci --ignore-scripts` first")
        return []
    result = []
    for key, entry in sorted(lock["packages"].items()):
        # Dev tools and optional platform extras are not in the bundle.
        if not key or entry.get("link") or entry.get("dev") or entry.get("devOptional") or entry.get("optional"):
            continue
        folder = web / key
        name = key.rsplit("node_modules/", 1)[-1]
        try:
            meta = json.loads((folder / "package.json").read_text())
        except OSError:
            problems.append(f"npm package {name} is in the lock but not installed")
            continue
        licence = meta.get("license") or entry.get("license")
        if isinstance(licence, dict):
            licence = licence.get("type")
        if not licence:
            problems.append(f"npm package {name} declares no licence")
            licence = "UNKNOWN"
        result.append({
            "kind": "npm", "name": name, "version": entry.get("version") or meta.get("version", ""), "license": spdx(licence),
            "source": repo_url(meta, name), "files": licence_files(folder, folder),
        })
    return result


def build(problems):
    comps = cargo_components(problems) + npm_components(problems)
    for name, version, text, source in FONTS:
        path = ROOT / FONT_DIR / text
        comps.append({"kind": "font", "name": name, "version": version, "license": "OFL-1.1", "source": source, "files": [path]})
    for name, licence, source, own, kind in OTHERS:
        files = [ROOT / f for f in own] if isinstance(own, list) else []
        if files and not files[0].exists():
            problems.append(f"{files[0]} is missing: run `cd web && npm ci --ignore-scripts` first")
            files = []
        comps.append({"kind": kind, "name": name, "version": "", "license": licence, "source": source, "files": files,
                      "standard": own is None, "inline": own if isinstance(own, str) else None})
    for name, version, licence, source, note, text in PROGRAMS:
        files = [ROOT / "scripts/rust/licences" / text] if text else []
        comps.append({"kind": "native", "name": name, "version": version, "license": licence, "source": source, "files": files,
                      "note": note, "standard": not text})

    texts = {}  # id -> text

    def add(text):
        tid = hashlib.sha256(text.encode()).hexdigest()[:10]
        texts[tid] = text
        return tid

    # The text each plain licence id has in the packages that ship one, for those that ship none.
    pool = {}
    for c in comps:
        if c["files"] and c["license"] and " " not in c["license"]:
            names = [f for f in c["files"] if not re.match(r"^notice", f.name, re.I)]
            if names:
                pool.setdefault(c["license"], sorted(names, key=lambda f: (len(f.name), f.name))[0])
    out = []
    for c in sorted(comps, key=lambda c: (c["name"].lower(), c["version"])):
        ids = [add(read_text(f)) for f in c.pop("files")]
        inline = c.pop("inline", None)
        if inline:
            ids.append(add(clean(inline)))
        standard, external = c.pop("standard", False), c.pop("external", False)
        note = c.pop("note", "")
        if not ids and not external:
            found = [pool[a] for a in atoms(c["license"]) if a in pool]
            if found:
                ids = [add(read_text(found[0]))] if " OR " in c["license"] else [add(read_text(pool[a])) for a in atoms(c["license"]) if a in pool]
                note = (note + " " if note else "") + "The package ships no licence text: this is the standard text of its licence."
            elif not standard:
                problems.append(f"{c['name']} {c['version']}: no licence text found ({c['license']})")
            else:
                problems.append(f"{c['name']}: no standard text for {c['license']}")
        if not allowed(c["license"]):
            problems.append(f"{c['name']} {c['version']}: licence {c['license']} is not one we may ship in an AGPL-3.0 program")
        text = "\n\n".join(texts[i] for i in dict.fromkeys(ids))
        if not text:
            text = f"Licensed under {c['license']}. {note}\n"
        entry = {"name": c["name"], "version": c["version"], "license": c["license"], "source": c["source"], "kind": c["kind"], "text": text}
        if re.search(r"(?<!A)L?GPL", c["license"]):
            entry["offer"] = OFFER.format(link=c["source"])
        if note and not note.startswith("The package ships"):
            entry["note"] = note
        out.append(entry)
    out.sort(key=lambda e: (e["kind"], e["name"].lower(), e["version"]))
    return {"credits": 1, "entries": out}


def dumps(data):
    rows = ",\n".join(json.dumps(e, sort_keys=True, ensure_ascii=False) for e in data["entries"])
    return '{"credits":1,"entries":[\n' + rows + "\n]}\n"


def markdown(data):
    lines = [
        "# Credits", "",
        "WittyMediaServer is AGPL-3.0-or-later (see LICENSE). It includes the open-source components below, each with its",
        "licence. The same list is in Settings, About. Made by scripts/rust/credits.py: do not edit by hand.", "",
        f"{len(data['entries'])} components.", "",
    ]
    kind = None
    for e in data["entries"]:
        if e["kind"] != kind:
            kind = e["kind"]
            lines += [f"## {kind}", ""]
        version = f" {e['version']}" if e["version"] else ""
        lines += [f"### {e['name']}{version}", "", f"Licence: {e['license']}. Source: <{e['source']}>", ""]
        if e.get("offer"):
            lines += [e["offer"], ""]
        if e.get("note"):
            lines += [e["note"], ""]
        lines += ["```text", e["text"].rstrip("\n").replace("```", "~~~"), "```", ""]
    return "\n".join(lines)


def main():
    check = "--check" in sys.argv[1:]
    os.chdir(ROOT)
    problems = []
    data = build(problems)
    new_json, new_md = dumps(data), markdown(data)
    for p in problems:
        print("credits:", p, file=sys.stderr)
    if check:
        for path, new in ((JSON_OUT, new_json), (MD_OUT, new_md)):
            if not path.exists() or path.read_text() != new:
                problems.append(f"{path.relative_to(ROOT)} is out of date: run python3 scripts/rust/credits.py and commit it")
                print("credits:", problems[-1], file=sys.stderr)
    else:
        JSON_OUT.write_text(new_json)
        MD_OUT.write_text(new_md)
        kinds = {}
        for c in data["entries"]:
            kinds[c["kind"]] = kinds.get(c["kind"], 0) + 1
        print(f"{len(data['entries'])} components {kinds}, {len(new_json)} bytes of JSON")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
