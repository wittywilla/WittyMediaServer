#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Keeps the guides in docs/ and the in-app Help honest: every link leads somewhere, every guide is in the app, nobody
is sent to GitHub, or to a file in the repository, for help.

    python3 scripts/docs-check.py

Run from anywhere; it reads the repository this file is in. It lists every problem it finds and fails when there is
one. It reads text only: no server, no build.
"""
import hashlib
import pathlib
import re
import sys
import unicodedata

ROOT = pathlib.Path(__file__).resolve().parent.parent
DOCS = ROOT / "docs"

HEADING = re.compile(r"^#{1,6}\s+(.*?)\s*#*\s*$")
HEADING_LINK = re.compile(r"\[([^\]]*)\]\([^)]*\)")
INLINE_CODE = re.compile(r"`[^`]*`")
LINK = re.compile(r"\[[^\]]*\]\(([^)\s]+)[^)]*\)")

problems = []


def problem(text):
    problems.append(text)


def read(path):
    return pathlib.Path(path).read_text(encoding="utf-8", errors="replace")


def prose(text):
    """A guide's lines, without its fenced code."""
    out, fence = [], ""
    for line in text.replace("\r\n", "\n").split("\n"):
        t = line.strip()
        if fence:
            if t.startswith(fence):
                fence = ""
            continue
        if t.startswith("```") or t.startswith("~~~"):
            fence = t[:3]
            continue
        out.append(line)
    return out


def slug(heading):
    """The address GitHub gives a heading. The web app's slug() in web/src/help/markdown.ts is the same."""
    h = HEADING_LINK.sub(r"\1", heading)
    for part in ("`", "**", "\\"):
        h = h.replace(part, "")
    out = []
    for ch in h.strip().lower():
        kind = unicodedata.category(ch)
        if kind[0] in "LN" or ch in "_-":
            out.append(ch)
        elif ch.isspace():
            out.append("-")
    return "".join(out)


def anchors(text):
    seen, out = {}, set()
    for line in prose(text):
        m = HEADING.match(line)
        if not m:
            continue
        s = slug(m.group(1))
        out.add(f"{s}-{seen[s]}" if seen.get(s) else s)
        seen[s] = seen.get(s, 0) + 1
    return out


def docs_files():
    files = sorted(DOCS.glob("*.md"))
    if not files:
        problem("no guides in docs/")
    return files


def plan_files():
    """The plans in docs/plans, in folders of their own. They aren't guides, and aren't in Help."""
    return sorted((DOCS / "plans").rglob("*.md"))


def web_sources():
    out = {}
    for p in sorted((ROOT / "web/src").rglob("*")):
        if p.suffix in (".ts", ".tsx") and not p.name.endswith(".d.ts") and p.is_file():
            out[p] = read(p)
    return out


def guide_text(guide_slug):
    files = docs_files() + [ROOT / "CHANGELOG.md", ROOT / "SECURITY.md"]
    for f in files:
        if f.stem.lower().replace("_", "-") == guide_slug:
            return read(f)
    return None


def rel(path):
    return path.relative_to(ROOT).as_posix()


def links_lead_somewhere():
    """Every link between the documents leads to a file and a heading that are there."""
    files = docs_files() + plan_files() + [ROOT / n for n in ("README.md", "CHANGELOG.md", "CONTRIBUTING.md", "SECURITY.md")]
    for file in files:
        text = read(file)
        for line in prose(text):
            for href in LINK.findall(INLINE_CODE.sub("", line)):
                if "://" in href or href.startswith("mailto:"):
                    continue
                path, _, frag = href.partition("#")
                other = text
                if path:
                    target = (file.parent / path).resolve()
                    if not target.is_file():
                        problem(f"{rel(file)} links to {href}, which isn't there")
                        continue
                    other = read(target)
                if frag and (not path or path.lower().endswith(".md")) and frag not in anchors(other):
                    problem(f"{rel(file)} links to {href}: no such heading")


def every_guide_is_listed_in_help():
    """A guide is either in the app's list or said to be left out, and what's left out isn't bundled."""
    src = read(ROOT / "web/src/help/guides.ts")
    listed = set()
    for name in re.findall(r"file: '([^']+)'", src):
        if name in listed:
            problem(f"{name} is in the help list twice")
        listed.add(name)
    left = re.search(r"notInHelp = \[([^\]]*)\]", src)
    if not left:
        problem("guides.ts has no notInHelp")
        return
    out = set()
    for name in re.findall(r"'([^']+)'", left.group(1)):
        out.add(name)
        if f"'!../../../docs/{name}.md'" not in src:
            problem(f"{name} is in notInHelp but would still be built into the app")
    for f in docs_files():
        name = f.stem
        if name not in listed and name not in out:
            problem(f"docs/{name}.md isn't in web/src/help/guides.ts: add it to GROUPS or notInHelp")
        if name in listed and name in out:
            problem(f"docs/{name}.md is both listed and left out")
    for name in sorted(listed):
        if not (DOCS / f"{name}.md").exists() and not (ROOT / f"{name}.md").exists():
            problem(f"guides.ts lists {name}, and there's no such file")


def app_links_to_help_lead_somewhere():
    """A link from a page to a guide leads to that guide and that heading."""
    link = re.compile(r"[^.\w/]/help/([a-z0-9-]+)(?:#([a-z0-9_-]+))?")
    short = re.compile(r'<HelpLink to="([a-z0-9-]+)(?:#([a-z0-9_-]+))?"')
    for p, src in web_sources().items():
        for guide, frag in link.findall(src) + short.findall(src):
            text = guide_text(guide)
            if text is None:
                problem(f"{rel(p)} links to help guide {guide!r}, and there's none")
            elif frag and frag not in anchors(text):
                problem(f"{rel(p)} links to {guide}#{frag}: no such heading")
    block = re.search(r"settingsHelp: Record<string, string> = \{(.*?)\n\}", read(ROOT / "web/src/help/settingsHelp.ts"), re.S)
    if not block:
        problem("settingsHelp.ts has no settingsHelp")
        return
    for guide, frag in re.findall(r": '([a-z0-9-]+)(?:#([a-z0-9_-]+))?'", block.group(1)):
        text = guide_text(guide)
        if text is None:
            problem(f"settingsHelp names guide {guide!r}, and there's none")
        elif frag and frag not in anchors(text):
            problem(f"settingsHelp names {guide}#{frag}: no such heading")


def settings_pages_have_help():
    """Every settings page has help, and a guide's "Settings -> Repair" knows where that is."""
    src = read(ROOT / "web/src/app/settings/pages.tsx")
    guides = read(ROOT / "web/src/help/guides.ts") + read(ROOT / "web/src/help/settingsHelp.ts")
    for name, label in re.findall(r"\{ slug: '([a-z-]+)', title: \(\) => t\('([^']+)'\)", src):
        if not re.search(r"\n\s*'?" + re.escape(name) + r"'?: '[a-z0-9#_-]+',", guides):
            problem(f"settings page {name} has no entry in settingsHelp")
        if f"'{label}': '{name}'" not in guides and f"{label}: '{name}'" not in guides:
            problem(f"settingsPages doesn't say that {label!r} is {name}")


def help_is_not_on_github():
    """Nobody is sent to GitHub, or to a file in the repository, to find out how something works."""
    blob = re.compile(r"wittywilla/WittyMediaServer/(blob|tree|wiki)")
    shown = re.compile(r"<code>docs/|[^/ ]*\bdocs/[A-Z_-]+\.md")
    for p, src in web_sources().items():
        if blob.search(src):
            problem(f"{rel(p)} links to GitHub for help: use /help/<guide>")
        if p.name == "guides.ts":
            continue  # the list of what's bundled
        for line in src.split("\n"):
            t = line.strip()
            if t.startswith(("//", "*", "/*")):
                continue
            if "//" in line and line.find("docs/") > line.rfind("//"):
                continue
            if shown.search(line):
                problem(f"{rel(p)} shows a repository path: {t}")
    messages = re.compile(r"[\"`][^\"`]*\bdocs/[A-Z_-]+\.md")
    for p in sorted((ROOT / "crates").rglob("*.rs")):
        parts = p.relative_to(ROOT).parts
        if "tests" in parts or "target" in parts or p.name in ("tests.rs",) or "mediatypes" in rel(p):
            continue
        for line in read(p).split("\n"):
            if line.strip().startswith("//"):
                continue
            if messages.search(line):
                problem(f"{rel(p)} tells people to read a repository file: {line.strip()}")


def guide_pictures_are_complete():
    """A picture in a guide is one of ours, says what it shows, has a small copy for Help that comes with the app, and
    a credit under it if it shows someone's work."""
    image = re.compile(r"^\s*!\[([^\]]*)\]\(([^)\s]+)\)\s*$")
    credits = read(DOCS / "images/CREDITS.md")
    used = set()
    for file in docs_files():
        lines = prose(read(file))
        for i, line in enumerate(lines):
            if "![" not in line:
                continue
            m = image.match(line)
            if not m:
                problem(f"{file.name}: a picture has to be a line of its own, or the app won't show it: {line.strip()}")
                continue
            alt, target = m.groups()
            pic = target[len("images/"):] if target.startswith("images/") else None
            if pic is None or "/" in pic or "\\" in pic or not pic.endswith(".webp"):
                problem(f"{file.name}: {target} isn't a WebP picture in docs/images")
                continue
            used.add(pic)
            if not alt.strip():
                problem(f"{file.name}: {pic} doesn't say what it shows")
            if not (DOCS / "images" / pic).exists():
                problem(f"{file.name}: {pic} isn't in docs/images")
            if not (ROOT / "web/public/help-images" / pic).exists():
                problem(f"{file.name}: {pic} has no small copy for Help: run scripts/docs-images.py --help-copies")
            if f"`{pic}`" not in credits:
                problem(f"{file.name}: {pic} isn't in docs/images/CREDITS.md")
            if i + 1 >= len(lines) or not lines[i + 1].strip().startswith("*"):
                problem(f"{file.name}: {pic} has no caption line under it")
    for copy in sorted((ROOT / "web/public/help-images").iterdir()):
        if copy.name not in used:
            problem(f"web/public/help-images/{copy.name} isn't used by any guide, and adds to the download")


def guides_are_tidy():
    """One footer, with no version in it to go stale, and no HTML for the app to drop."""
    footer = "<sub>WittyMediaServer documentation</sub>"
    html = re.compile(r"^\s*</?[a-zA-Z][^>]*>")
    for file in docs_files():
        text = read(file).replace("\r\n", "\n").rstrip("\n ")
        if not text.endswith("---\n\n" + footer):
            problem(f"{file.name} doesn't end with the footer")
        if not text.startswith("# "):
            problem(f"{file.name} doesn't start with its title")
        for line in prose(text):
            if html.match(line) and line.strip() != footer:
                problem(f"{file.name} has HTML, which the app won't show: {line.strip()}")


def program_names_are_current():
    """Commands are wittymediaserver's. "wms" lives on only in file names and variables."""
    old = re.compile(
        r"(^|[^\w./-])(\./)?wms(\.exe)? (serve|doctor|config|backup|logs|metadata|dvd|bluray|cd|version|update|hash|uninstall)\b"
        r"|cmd/wms\b|wms-tray|wms-setup",
        re.M,
    )
    allowed = {"CHANGELOG.md", "INSTALL.md", "UNINSTALL.md"}
    for file in docs_files() + plan_files():
        if file.name in allowed:
            continue
        m = old.search(read(file))
        if m:
            problem(f"{file.name} uses an old program name: {m.group(0)!r}")


# The SHA-256 of each lowercase name the documents must not use, so the check doesn't write them out.
OTHER_SERVERS = {
    "cf6dd0b6bcff0572500cdd087008918592ada20f16f5d17c527c153bb4f63e78",
    "28d81f2e7f99e2f862924d4748a4b71c4fd94e3ec26e0c6da17ce1252992af68",
    "bb7b6e6a71481cc50663b3339cc71e07402012a002d13e09f73330b27a508bff",
    "972e92b2ee3757ece2112bc17f21879ec2df77e7996338d07372beed0280f0ec",
    "db6900cfa129905df4efb0332e5dbcc7c6322eee57fd4afd39425353f7d33b2a",
}


def no_other_server_is_named():
    files = docs_files() + plan_files()
    files += [ROOT / n for n in ("README.md", "CHANGELOG.md", "CONTRIBUTING.md", "SECURITY.md", "docs/openapi.json",
                                 "internal/legal/notices.json", "crates/wms-diag/data/legal.json")]
    for file in files:
        if not file.is_file():
            continue
        for word in sorted(set(re.findall(r"[A-Za-z]+", read(file)))):
            if hashlib.sha256(word.lower().encode()).hexdigest() in OTHER_SERVERS:
                problem(f"{rel(file)} names another media server: {word!r}")


def main():
    for check in (
        links_lead_somewhere,
        every_guide_is_listed_in_help,
        app_links_to_help_lead_somewhere,
        settings_pages_have_help,
        help_is_not_on_github,
        guide_pictures_are_complete,
        guides_are_tidy,
        program_names_are_current,
        no_other_server_is_named,
    ):
        check()
    for p in problems:
        print(p)
    if problems:
        print(f"\n{len(problems)} problem(s) in the guides and Help.", file=sys.stderr)
        return 1
    print("The guides and Help agree.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
