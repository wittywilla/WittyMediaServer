// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A person's own colours and size over the channel player, from the same settings the guide reads (guideColour*,
// guideDensity). A colour that would leave words unreadable is moved until they can be read.

export const ROLES = [['guideColourBg', 'Background'], ['guideColourCell', 'Buttons'], ['guideColourLive', 'On now'], ['guideColourHi', 'Highlight'], ['guideColourAccent', 'Accent'], ['guideColourText', 'Text']] as const
export type Role = typeof ROLES[number][0]
export type Colors = Partial<Record<Role, string>>

export const PALETTE = [['#000000', 'Black'], ['#22252e', 'Charcoal'], ['#0b2472', 'Navy'], ['#1b4fc4', 'Blue'], ['#0f5c4a', 'Green'], ['#5b1e63', 'Purple'], ['#8a1c1c', 'Red'], ['#ffffff', 'White'], ['#f6f1e5', 'Cream'], ['#ffd60a', 'Yellow'], ['#ff8c1a', 'Orange'], ['#4fd1ff', 'Sky blue'], ['#6ee06e', 'Lime'], ['#ff8fc0', 'Pink']] as const

export const SIZES = [['compact', 'Compact'], ['normal', 'Normal'], ['large', 'Large']] as const

/** Each look's own ground and words, as cable-looks.css draws them. */
const GROUNDS: Record<string, [string, string]> = {
  modern: ['#0c0e14', '#ffffff'], classic: ['#0b2472', '#ffffff'], satellite: ['#0c0e13', '#f4f1ea'], teletext: ['#000000', '#ffffff'],
  newspaper: ['#f6f1e5', '#1a1712'], daytime: ['#ffffff', '#14293a'], latenight: ['#130e1c', '#f0e4d6'], bigpicture: ['#000000', '#ffffff'],
}

type Rgb = [number, number, number]
const rgb = (v: string): Rgb | null => {
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(v.trim())
  if (!m) return null
  const hex = m[1].length === 3 ? [...m[1]].map((c) => c + c).join('') : m[1]
  return [0, 2, 4].map((i) => parseInt(hex.slice(i, i + 2), 16)) as Rgb
}
const hex = (c: Rgb) => '#' + c.map((n) => Math.round(n).toString(16).padStart(2, '0')).join('')
const light = (c: Rgb) => {
  const [r, g, b] = c.map((n) => { const v = n / 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4 })
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}
export const contrast = (a: string, b: string) => {
  const [x, y] = [light(rgb(a)!), light(rgb(b)!)].sort((m, n) => n - m)
  return (x + 0.05) / (y + 0.05)
}
const mix = (a: string, b: string, part: number) => { const p = rgb(a)!, q = rgb(b)!; return hex(p.map((n, i) => n + (q[i] - n) * part) as Rgb) }
const inkOn = (ground: string) => (contrast(ground, '#000000') >= contrast(ground, '#ffffff') ? '#000000' : '#ffffff')
/** `colour`, moved towards `to` only as far as it takes to stand off `against` by `least`. */
const toward = (colour: string, to: string, against: string, least: number) => {
  for (let part = 0; part < 1; part += 0.1) { const c = mix(colour, to, part); if (contrast(c, against) >= least) return c }
  return to
}

/** The theme variables a person's colours change over a look; null when they have chosen none. */
export function ownVars(look: string, colors: Colors): Record<string, string> | null {
  const of = (role: Role) => (colors[role] && rgb(colors[role]!) ? hex(rgb(colors[role]!)!) : undefined)
  if (!ROLES.some(([role]) => of(role))) return null
  const [ground, ink] = GROUNDS[look] ?? GROUNDS.modern
  const bg = of('guideColourBg'), panel = bg ?? ground
  const wanted = of('guideColourText') ?? ink
  const text = contrast(wanted, panel) >= 4.5 ? wanted : inkOn(panel)
  const under = inkOn(text) // the far side from the words
  const out: Record<string, string> = {}
  if (bg) { out['--tv-panel'] = panel; out['--tv-head'] = panel; out['--tv-second'] = toward(mix(panel, text, 0.14), under, text, 4.5); out['--tv-line'] = mix(panel, text, 0.45) }
  if (bg || of('guideColourText')) { out['--tv-text'] = text; out['--tv-soft'] = toward(mix(text, panel, 0.3), text, panel, 4.5) }
  const cell = of('guideColourCell')
  if (cell) out['--tv-second'] = toward(cell, under, text, 4.5)
  const live = of('guideColourLive')
  if (live) out['--tv-live'] = toward(live, under, text, 4.5)
  const hi = of('guideColourHi')
  if (hi) { const seen = toward(hi, text, panel, 3); out['--tv-highlight'] = seen; out['--tv-on-highlight'] = inkOn(seen) }
  const accent = of('guideColourAccent')
  if (accent) out['--tv-accent'] = toward(accent, text, panel, 3)
  return out
}
