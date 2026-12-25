// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Pieces the Appearance pages share: a small piece of the app drawn in a theme's colours, the server's name drawn in
// them, the words for colours, and saving a theme's package as a file.

import type { CSSProperties } from 'react'
import { nameWarnings, partsFromCells, markShown, type BrandColor, type Mark, type StyledPart } from '../../brandStyle.ts'
import { t, tk, tx } from '../../i18n'
import { tokenVar } from '../../themeOverrides.ts'
import { downloadTheme, type NameColour, type ThemeSummary } from '../api/client.generated'
import type { Http } from '../api/http'
import { Brand, BrandMark, type NameShown } from '../ui/parts'
import { paletteOf, paletteVars, type Palette } from './model.ts'

export const colorsOf = (th: ThemeSummary | undefined): Palette => paletteOf(th?.design.colors)
export const radiusOf = (th: ThemeSummary | undefined): number | undefined => (typeof th?.design.radius === 'number' ? th.design.radius : undefined)

export const themeStyle = (colors: Palette, radius?: number): CSSProperties =>
  ({ ...paletteVars(colors, tokenVar), ...(radius === undefined ? {} : { '--radius': radius + 'px' }) }) as CSSProperties

/** A small piece of the app in a theme's colours, drawn with the real classes. Decoration: what holds it names it. */
export function ThemeScene({ colors, radius, big }: { colors: Palette; radius?: number; big?: boolean }) {
  return (
    <span className={'theme-scene' + (big ? ' big' : '')} style={themeStyle(colors, radius)} aria-hidden="true">
      <span className="ts-bar"><i className="ts-dot" /><span className="ts-link on">{t('Home')}</span><span className="ts-link">{t('Libraries')}</span></span>
      <span className="ts-body">
        <span className="ts-posters"><i /><i /><i />{big && <><i /><i /><i /></>}</span>
        <span className="ts-text"><b>{t('Title')}</b><small>{t('A line of detail')}</small><span className="btn primary sm">{t('Play')}</span></span>
      </span>
    </span>
  )
}

const NAMES: Record<string, string> = {
  bg: tk('Page'), bg2: tk('Menus and panels'), bg3: tk('Cards and fields'), bg4: tk('Pressed things'),
  fg: tk('Main text'), fg2: tk('Secondary text'), fg3: tk('Hints'), accent: tk('Accent'), accentHover: tk('Accent, pointed at'),
  accentFg: tk('Words on the accent'), accentText: tk('Accent as text'), controlLine: tk('Field outlines'),
  danger: tk('Errors'), ok: tk('Success'), warn: tk('Warnings'),
}
export const colourName = (token: string) => (NAMES[token] ? tx(NAMES[token]) : token)

/** The server's name as it would be saved, to draw it in any theme. */
export type NameDraft = { name: string; cells: BrandColor[]; mark: Mark; picture?: string }

export function shownName(d: NameDraft): NameShown {
  const parts = partsFromCells(d.name, d.cells)
  return {
    name: d.name,
    nameParts: parts.map((p) => ({ text: p.text, color: (p.color ?? { kind: 'fg' }) as NameColour, bold: !!p.bold })),
    mark: { kind: d.mark.kind, shown: d.mark.kind === 'image' ? '' : markShown(d.name, d.mark), ...(d.picture ? { picture: d.picture } : {}) },
  }
}

/** Which parts of the name are under 4.5 to 1 on this theme's menu and top bar, with the measured contrast. */
export function faintName(parts: StyledPart[], colors: Palette) {
  if (!colors.bg) return []
  return nameWarnings(parts,
    [{ name: t('the side menu'), colour: colors.bg2 ?? colors.bg }, { name: t('the top bar'), colour: colors.bg }],
    (token) => colors[token === 'brandAccent' ? 'accentText' : token] ?? '')
}

export const nameFaint = (d: NameDraft, colors: Palette) => faintName(partsFromCells(d.name, d.cells), colors)

export function NameInTheme({ draft, colors, label }: { draft: NameDraft; colors: Palette; label: string }) {
  const faint = nameFaint(draft, colors)
  const server = shownName(draft)
  return (
    <li className="ap-name-card">
      <div className="ap-name-shot" style={themeStyle(colors)}><BrandMark server={server} /><Brand server={server} asChosen /></div>
      <b>{label}</b>
      {faint.length
        ? <span className="ap-faint">{faint.map((w) => t('“{text}” is {ratio} to 1 on {surface}.', { text: w.text, ratio: w.ratio, surface: w.surface })).join(' ')} {t('Too faint: words need 4.5 to 1.')}</span>
        : <span className="muted">{t('Readable')}</span>}
    </li>
  )
}

/** A theme's package as a file on this computer. */
export async function saveThemeFile(http: Http, th: { id: string }) {
  const blob = await (await downloadTheme(http, th.id)).blob()
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = th.id + '.zip'
  a.click()
  window.setTimeout(() => URL.revokeObjectURL(url), 10_000)
}
