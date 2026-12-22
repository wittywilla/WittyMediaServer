#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""GATE-021: the remote access guide uses the words the server says.

    python3 scripts/rust/guide-words.py

Two checks of docs/REMOTE.md. Every standing the server can give (the SUBJECT_ constants of
crates/wms-remote/src/words.rs) is in it. And every control it names, in a **Settings → … → …** path or after words such
as "press" and "choose", is a text of the server (web/src/i18n/server-keys.json) or of the web app (the English texts its
sources translate). Needs no build.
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

def plain(text: str) -> str:
    """One apostrophe for both kinds, so that the guide may type either."""
    return text.replace("\u2019", "'")


guide = (ROOT / GUIDE).read_text(encoding="utf-8")
said = {plain(k) for k in json.loads((ROOT / "web/src/i18n/server-keys.json").read_text(encoding="utf-8"))}
# The web app's own words are read from its sources: the language catalogues can be behind them, or keep a text that
# no screen says any more. A text is the first argument of t() or tk(), or the two forms given to tn().
QUOTED = r"""('(?:[^'\\\n]|\\.)*'|"(?:[^"\\\n]|\\.)*")"""
for source in (ROOT / "web/src").rglob("*.ts*"):
    body = source.read_text(encoding="utf-8")
    for call in re.finditer(rf"\b(?:t|tk|tn)\(\s*{QUOTED}(?:\s*,\s*{QUOTED})?", body):
        said |= {plain(q[1:-1].replace("\\'", "'")) for q in call.groups() if q}

subjects = re.findall(r'pub const SUBJECT_\w+: &str = "([^"]+)";',
                      (ROOT / "crates/wms-remote/src/words.rs").read_text(encoding="utf-8"))
if not subjects:
    sys.exit("crates/wms-remote/src/words.rs has no SUBJECT_ constants: this check reads them")
problems = [f'{GUIDE} never says "{s}", which the server does' for s in subjects if s not in guide]

named: dict[str, int] = {}


def name(word: str, at: int) -> None:
    word = plain(word).strip().rstrip(".,:")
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
