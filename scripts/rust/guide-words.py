#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""GATE-021: the remote access guide uses the words the server says.

    python3 scripts/rust/guide-words.py

Two checks of docs/REMOTE.md. Every standing the server can give (the SUBJECT_ constants of
crates/wms-remote/src/words.rs) is in it. And every control it names, in a **Settings → … → …** path or after words such
as "press" and "choose", is a text of the server (web/src/i18n/server-keys.json) or of the web app (its catalogues'
keys, which are its English). Needs no build.
"""
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
GUIDE = "docs/REMOTE.md"

# Controls the guide names that this repository doesn't say, each with whose words they are.
ELSEWHERE = {
    "Add a server": "the apps",
    "Enter a code": "the apps",
    "Paste a link": "the apps",
    "Games & emulators": "WittyPlay's pages",
    "Consoles & cores": "WittyPlay's pages",
    "How games play": "WittyPlay's pages",
    "Reaching browsers away from home": "WittyPlay's pages",
}

guide = (ROOT / GUIDE).read_text(encoding="utf-8")
said = set(json.loads((ROOT / "web/src/i18n/server-keys.json").read_text(encoding="utf-8")))
# Every language's catalogue is keyed by the English text.
for catalogue in (ROOT / "web/src/i18n/locales").glob("*/*.json"):
    said |= set(json.loads(catalogue.read_text(encoding="utf-8")))

subjects = re.findall(r'pub const SUBJECT_\w+: &str = "([^"]+)";',
                      (ROOT / "crates/wms-remote/src/words.rs").read_text(encoding="utf-8"))
if not subjects:
    sys.exit("crates/wms-remote/src/words.rs has no SUBJECT_ constants: this check reads them")
problems = [f'{GUIDE} never says "{s}", which the server does' for s in subjects if s not in guide]

named: dict[str, int] = {}


def name(word: str, at: int) -> None:
    word = word.strip().rstrip(".,:")
    # "port 4001" and the like are things to type, not controls.
    if word and not word[0].islower() and not word[0].isdigit():
        named.setdefault(word, guide.count("\n", 0, at) + 1)


for bold in re.finditer(r"\*\*([^*\n]+)\*\*", guide):
    if "→" in bold[1]:
        for i, part in enumerate(bold[1].split("→")):
            name(re.sub(r"^(Look at|Read|In) ", "", part.strip()) if i == 0 else part, bold.start())
for bold in re.finditer(r"\b(?:[Pp]ress|[Cc]hoose|[Tt]urn on|[Ss]witch on|[Cc]lick|[Ff]ind|[Oo]pen|[Uu]nder|then|use) "
                        r"\*\*([^*\n→\[]+)\*\*", guide):
    name(bold[1], bold.start())

problems += [f'{GUIDE}:{line}: names "{word}", which neither the server nor the web app says'
             for word, line in sorted(named.items(), key=lambda kv: kv[1]) if word not in said and word not in ELSEWHERE]
for p in problems:
    print(p)
if problems:
    print(f"{len(problems)} problem(s): use the words the screens say", file=sys.stderr)
    sys.exit(1)
print(f"ok: {len(subjects)} standings and {len(named)} named controls, as the server and the web app say them")
