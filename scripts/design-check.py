#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Keeps the interface to docs/DESIGN.md. It fails on anything that bypasses the
design system, so a page can't quietly drift away from the rest:

  raw-colour      a colour written as a literal in CSS or a style={}: use a token
  font-size       a font size that isn't a token (--text-*, --page-title, --display)
  radius          a corner radius that isn't a token (--r-*)
  z-index         a stacking number over 9 that isn't a token (--z-*)
  spacing         padding, margin, gap or inset written as pixels that aren't on the grid (--sp-*, --gutter)
  bar-offset      a page offset written as a number of pixels that is really the top or bottom bar's
                  height (top, padding-top, margin-top, scroll-margin-top): use the bar tokens
  spacing         padding, margin, gap or inset in pixels that aren't on the 4px grid: use --sp-* or --gutter
  bar-offset      a top or bottom offset in pixels that is really a bar's height: use the bar tokens
  transition-all  transition: all, which makes every change of anything animate
  blur            backdrop-filter or filter: blur on the page (repaints every frame)
  icon-label      a button holding only an icon, with no name for a screen reader
  input-label     a field with neither a label nor aria-label
  img-alt         an image with no alt (alt="" is right for decoration)
  click-div       a click handler on a div or span, which a remote can never reach
  native-dialog   confirm(), alert() or prompt(): use ask() from web/src/ui
  topbar-h        --topbar-h used outside the top bar (.topbar rules, TopBar.tsx) and TV mode (tvmode.css). It is
                  the bar's nominal height; anything that sits below the bar uses the measured --bar-space, which
                  counts the bar's margins and a floating or taller bar. Never baselined: it always fails
  focus-ring      a focus ring (outline or a box-shadow ring on :focus) drawn in --accent: it can fall under
                  3:1 on panels (Witty, Midnight). Use var(--focus), which every theme keeps at 4.5:1 and
                  TV mode turns into the ten-foot ring

Existing code that hasn't been moved over yet is listed, file by file, in
scripts/design-check-baseline.json. The count may go down, never up, and a file
that isn't listed must be clean. So:

  python scripts/design-check.py            check (CI)
  python scripts/design-check.py --update   after clearing things, lower the baseline
  python scripts/design-check.py --list F   show every problem in one file

A line can opt out, when there is a real reason, by saying why:
  /* design-ok: the disc's own colour */      {/* design-ok: ... */}      // design-ok: ...

In CSS, a drawing of a real object that keeps its own colours in every theme, such as
a remote control, can say so once for the whole stretch. Its colours and corners are then
its own; the other rules still apply:
  /* design-ok-begin: a drawn remote control */   ...   /* design-ok-end */
"""
import json, pathlib, re, sys

ROOT = pathlib.Path('web/src')
BASELINE = pathlib.Path('scripts/design-check-baseline.json')
# Where colours and scales are defined, and code that isn't interface: not checked.
SKIP = {'styles.css'}
# Inside :root and theme blocks of styles.css colours are the definition.
# What a drawing of an object, between design-ok-begin and design-ok-end, may have of its own.
DRAWN_OWN = {'raw-colour', 'radius'}
OK_COLOUR_WORDS = {'transparent', 'currentcolor', 'inherit'}

CSS_COLOUR = re.compile(r'#[0-9a-fA-F]{3,8}\b|\brgba?\(\s*\d|\bhsla?\(\s*\d')
CSS_WHITE = re.compile(r':\s*(?:[^;{}]*\s)?(white|black)\b(?!-)')
FONT_SIZE = re.compile(r'font-size:\s*([^;}]+)')
FONT_SHORT = re.compile(r'\bfont:\s*(\d[\d.]*(?:px|rem|em)\b[^;}]*)')
RADIUS = re.compile(r'border-(?:[a-z]+-)*radius:\s*([^;}]+)')
ZINDEX = re.compile(r'z-index:\s*(\d+)')
# Spacing: a length written out in pixels, on a property that lays things out. The grid is 4px (--sp-1 .. --sp-16):
# 0, 1px, 2px and 3px (hairlines and optical nudges) are fine, and so is anything in a variable, calc() or clamp().
SPACING = re.compile(r'(?<![\w-])(?:padding|margin|gap|row-gap|column-gap|inset)(?:-(?:top|right|bottom|left|block|inline)(?:-(?:start|end))?)?:\s*([^;}]+)')
BAR_OFFSET = re.compile(r'(?<![\w-])(?:top|bottom|padding-top|padding-bottom|margin-top|scroll-margin-top|scroll-padding-top)\s*:\s*([^;}]*\b(?:5[2-9]|6[0-9]|7[0-9]|8[0-9]|9[0-6])px[^;}]*)')
# A ring in the accent on a focused control: outline, outline-color, or a box-shadow ring (a length right before the colour).
FOCUS_ACCENT = re.compile(r'(?:outline(?:-color)?\s*:[^;}]*|box-shadow\s*:[^;}]*\b\d+px\s+)var\(--accent(?:-2)?\)')
TSX_STYLE_COLOUR = re.compile(r'style=\{\{[^}]*(?:#[0-9a-fA-F]{3,8}\b|rgba?\(\d)')
BUTTON = re.compile(r'<button\b((?:\{(?:[^{}]|\{(?:[^{}]|\{[^{}]*\})*\})*\}|[^<>{])*?)>\s*(<Icon\w+[^>]*/>)\s*</button>')
INPUT = re.compile(r'<(input|select|textarea)\b((?:\{(?:[^{}]|\{(?:[^{}]|\{[^{}]*\})*\})*\}|[^<>{])*?)/?>')
IMG = re.compile(r'<img\b((?:\{(?:[^{}]|\{(?:[^{}]|\{[^{}]*\})*\})*\}|[^<>{])*?)/?>')
CLICK_DIV = re.compile(r'<(div|span)\b((?:\{(?:[^{}]|\{(?:[^{}]|\{[^{}]*\})*\})*\}|[^<>{])*?)\bonClick=')
DIALOG = re.compile(r'(?<![\w.])(?:window\.)?(confirm|alert|prompt)\(')


def good_size(v):
    v = v.strip().replace('!important', '').strip()
    return v.startswith('var(--') or v in ('inherit', 'initial', '0', '1em', 'unset') or re.fullmatch(r'[\d.]+em', v) is not None or v.startswith('calc(var(--') or v.startswith('clamp(')


def good_radius(v):
    v = v.strip().replace('!important', '').strip()
    return all(p == '0' or p == 'inherit' or p.endswith('%') or 'var(--' in p for p in v.split()) or 'var(--' in v


def css_problems(text):
    found = []
    text = re.sub(r'/\*(?!\s*design-ok).*?\*/', lambda m: '\n' * m.group(0).count('\n'), text, flags=re.S)
    drawn = False
    for n, line in enumerate(text.split('\n'), 1):
        if 'design-ok-begin' in line or 'design-ok-end' in line:
            drawn = 'design-ok-begin' in line
            continue
        if 'design-ok' in line:
            continue
        start = len(found)
        # A declaration of a variable is a definition, not a use.
        body = re.sub(r'--[\w-]+:\s*[^;{}]+;', '', line)
        for m in CSS_COLOUR.finditer(body):
            found.append((n, 'raw-colour', m.group(0)))
        for m in CSS_WHITE.finditer(body):
            found.append((n, 'raw-colour', m.group(1)))
        for m in FONT_SIZE.finditer(body):
            if not good_size(m.group(1)):
                found.append((n, 'font-size', m.group(1).strip()))
        for m in FONT_SHORT.finditer(body):
            found.append((n, 'font-size', m.group(1).strip()))
        for m in RADIUS.finditer(body):
            if not good_radius(m.group(1)):
                found.append((n, 'radius', m.group(1).strip()))
        for m in ZINDEX.finditer(body):
            if int(m.group(1)) > 9:
                found.append((n, 'z-index', m.group(1)))
        for m in SPACING.finditer(body):
            v = m.group(1)
            if any(w in v for w in ('var(', 'calc(', 'clamp(', 'env(')):
                continue
            if any(float(x) >= 5 and float(x) % 4 for x in re.findall(r'(?<![\w.-])(-?[\d.]+)px', v)):
                found.append((n, 'spacing', v.strip()))
        for m in BAR_OFFSET.finditer(body):
            if 'var(' not in m.group(1):
                found.append((n, 'bar-offset', m.group(1).strip()))
        if ':focus' in body and FOCUS_ACCENT.search(body):
            found.append((n, 'focus-ring', 'var(--accent)'))
        if re.search(r'transition:\s*all\b', body):
            found.append((n, 'transition-all', 'transition: all'))
        if re.search(r'backdrop-filter:(?!\s*none)|[^-]filter:\s*blur', body):
            found.append((n, 'blur', 'blur'))
        if drawn:
            found[start:] = [f for f in found[start:] if f[1] not in DRAWN_OWN]
    return found


def line_of(text, pos):
    return text.count('\n', 0, pos) + 1


def opted_out(text, pos):
    start = text.rfind('\n', 0, pos) + 1
    end = text.find('\n', pos)
    return 'design-ok' in text[start:end if end >= 0 else len(text)]


def tsx_problems(text):
    found = []
    for rx, kind in ((TSX_STYLE_COLOUR, 'raw-colour'),):
        for m in rx.finditer(text):
            if not opted_out(text, m.start()):
                found.append((line_of(text, m.start()), kind, m.group(0)[:50]))
    for m in BUTTON.finditer(text):
        a = m.group(1)
        if 'aria-label' not in a and 'aria-hidden' not in a and not opted_out(text, m.start()):
            found.append((line_of(text, m.start()), 'icon-label', m.group(2)))
    for m in INPUT.finditer(text):
        a = m.group(2)
        if 'type="hidden"' in a or 'type="file"' in a or 'hidden' in a.split() or 'aria-label' in a or 'aria-labelledby' in a or 'id=' in a or '{...' in a or opted_out(text, m.start()):
            continue
        # Inside a <label> or a Field or Row, which names it.
        before = text[max(0, m.start() - 400):m.start()]
        wrapped = max(before.rfind('<label'), before.rfind('<Field'), before.rfind('<Row')) > max(before.rfind('</label>'), before.rfind('</Field>'), before.rfind('</Row>'))
        if not wrapped:
            found.append((line_of(text, m.start()), 'input-label', '<' + m.group(1)))
    for m in IMG.finditer(text):
        if 'alt=' not in m.group(1) and not opted_out(text, m.start()):
            found.append((line_of(text, m.start()), 'img-alt', '<img'))
    for m in CLICK_DIV.finditer(text):
        a = m.group(2)
        if 'stopPropagation' in text[m.end():m.end() + 40] or 'role=' in a or 'modal-backdrop' in a or 'backdrop' in a or opted_out(text, m.start()):
            continue
        found.append((line_of(text, m.start()), 'click-div', '<' + m.group(1) + ' onClick'))
    for m in DIALOG.finditer(text):
        if not opted_out(text, m.start()):
            found.append((line_of(text, m.start()), 'native-dialog', m.group(1) + '()'))
    return found


TOPBAR_USE = re.compile(r'var\(--topbar-h\b')
# Files that may use --topbar-h anywhere: TV mode's own frame and the top bar itself.
TOPBAR_FILES = {'tvmode/tvmode.css', 'components/TopBar.tsx'}


def topbar_problems(rel, text):
    """--topbar-h used anywhere but a rule for the top bar, or a token defined on :root from it."""
    if rel in TOPBAR_FILES:
        return []
    text = re.sub(r'/\*.*?\*/', lambda m: re.sub(r'[^\n]', ' ', m.group(0)), text, flags=re.S)
    found = []
    for m in TOPBAR_USE.finditer(text):
        if opted_out(text, m.start()):
            continue
        if rel.endswith('.css'):
            # The rule the use is in: the text between the last bracket or semicolon before its opening brace.
            depth, i = 0, m.start()
            while i > 0:
                i -= 1
                c = text[i]
                if c == '}':
                    depth += 1
                elif c == '{':
                    if depth == 0:
                        break
                    depth -= 1
            j = max(text.rfind('}', 0, i), text.rfind('{', 0, i), text.rfind(';', 0, i))
            selector = text[j + 1:i].strip()
            decl_start = max(text.rfind(';', 0, m.start()), text.rfind('{', 0, m.start()))
            decl = text[decl_start + 1:m.start()].strip()
            if 'topbar' in selector or (selector.startswith(':root') and decl.startswith('--')):
                continue
        found.append((line_of(text, m.start()), 'topbar-h', 'var(--topbar-h): use var(--bar-space)'))
    return found


def scan():
    results = {}
    for f in sorted(ROOT.rglob('*')):
        rel = f.relative_to(ROOT).as_posix()
        if f.suffix not in ('.css', '.tsx', '.ts'):
            continue
        text = f.read_text(encoding='utf-8').replace('\r\n', '\n')
        # --topbar-h is checked everywhere, styles.css and .ts included.
        found = topbar_problems(rel, text)
        if f.suffix != '.ts' and f.name not in SKIP:
            found += css_problems(text) if f.suffix == '.css' else tsx_problems(text)
        if found:
            results[rel] = found
    return results


def summary(found):
    out = {}
    for _, kind, _ in found:
        out[kind] = out.get(kind, 0) + 1
    return dict(sorted(out.items()))


def main():
    results = scan()
    if '--list' in sys.argv:
        want = sys.argv[sys.argv.index('--list') + 1].replace('\\', '/').removeprefix('web/src/')
        for n, kind, what in results.get(want, []):
            print(f'{want}:{n}: {kind}: {what}')
        return
    if '--update' in sys.argv:
        data = {k: s for k, s in ((k, summary([f for f in v if f[1] != 'topbar-h'])) for k, v in sorted(results.items())) if s}
        BASELINE.write_text(json.dumps(data, indent=1) + '\n', encoding='utf-8', newline='\n')
        total = sum(sum(v.values()) for v in data.values())
        print(f'baseline written: {total} known problems in {len(data)} files')
        return
    base = json.loads(BASELINE.read_text(encoding='utf-8')) if BASELINE.exists() else {}
    failed = False
    for rel, found in results.items():
        # --topbar-h outside the bar is never part of a baseline.
        allowed = {k: n for k, n in base.get(rel, {}).items() if k != 'topbar-h'}
        now = summary(found)
        over = {k: n - allowed.get(k, 0) for k, n in now.items() if n > allowed.get(k, 0)}
        if over:
            failed = True
            print(f'{rel}: new design problems: ' + ', '.join(f'{k} +{n}' for k, n in over.items()))
            for n, kind, what in found:
                if kind in over:
                    print(f'  web/src/{rel}:{n}: {kind}: {what}')
    total = sum(len(v) for v in results.values())
    if failed:
        print('\nUse a token or a shared part (docs/DESIGN.md), or say why on the line with design-ok.')
        sys.exit(1)
    print(f'design check passed: {total} older problems left to clear, none new')


main()
