// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The plain rules of Appearance: a theme's colours, what is hard to read, which look and theme hold, what may be
// deleted and what a region arrangement becomes. No page and no server here, so node --test can load it.

import { contrast, isHex } from '../../ui/themeMaker.ts'

export type Palette = Record<string, string>

/** The colours a theme is made from, in the order the maker asks for them. */
export const SEEDS = ['bg', 'bg2', 'bg3', 'bg4', 'fg', 'fg2', 'fg3', 'accent', 'danger', 'ok', 'warn'] as const
export type Seed = typeof SEEDS[number]
/** What the server works out, unless a theme sets it itself. */
export const WORKED = ['accentHover', 'accentFg', 'accentText', 'controlLine'] as const
export type Worked = typeof WORKED[number]

export type MadeDraft = { name: string; scheme: 'dark' | 'light'; seeds: Record<Seed, string>; overrides: Partial<Record<Worked, string>>; radius: number; scale: number }

export const MAX_NAME = 40
export const MAX_RADIUS = 24
/** How big a theme's writing may be against the usual size. */
export const MIN_SCALE = 0.8
export const MAX_SCALE = 1.5
export const scaleOf = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) ? Math.max(MIN_SCALE, Math.min(MAX_SCALE, v)) : 1)

const FALLBACK: Record<'dark' | 'light', Record<Seed, string>> = {
  dark: { bg: '#0f1115', bg2: '#171a21', bg3: '#1f232c', bg4: '#2a2f3a', fg: '#e8eaf0', fg2: '#a9afbd', fg3: '#848b99', accent: '#7955ff', danger: '#ff5c6c', ok: '#3ad29f', warn: '#e0a030' },
  light: { bg: '#f4f5f8', bg2: '#ffffff', bg3: '#eaecf1', bg4: '#dde0e8', fg: '#171a21', fg2: '#454b59', fg3: '#5c6270', accent: '#5b3be0', danger: '#c22337', ok: '#0f7449', warn: '#8c5400' },
}

/** A theme's colours as #rrggbb, from what the server sent: anything else is left out, so nothing else reaches CSS. */
export function paletteOf(v: unknown): Palette {
  const out: Palette = {}
  if (!v || typeof v !== 'object') return out
  for (const [k, c] of Object.entries(v as Record<string, unknown>)) {
    if (/^[a-z][A-Za-z0-9]*$/.test(k) && typeof c === 'string' && isHex(c.slice(0, 7)) && (c.length === 7 || /^#[0-9a-f]{8}$/i.test(c))) out[k] = c
  }
  return out
}

export function blankDraft(scheme: 'dark' | 'light', from: Palette = {}, radius = 10, name = ''): MadeDraft {
  const seeds = {} as Record<Seed, string>
  for (const s of SEEDS) seeds[s] = from[s]?.slice(0, 7).toLowerCase() || FALLBACK[scheme][s]
  return { name, scheme, seeds, overrides: {}, radius: Math.max(0, Math.min(MAX_RADIUS, radius)), scale: 1 }
}

/** What makeTheme takes. */
export const madeOf = (d: MadeDraft) => ({ name: d.name.trim(), scheme: d.scheme, seeds: { ...d.seeds }, overrides: { ...d.overrides }, radius: d.radius })

export function draftProblem(d: MadeDraft): 'name' | 'colour' | null {
  const n = Array.from(d.name.trim()).length
  if (n < 1 || n > MAX_NAME) return 'name'
  return [...Object.values(d.seeds), ...Object.values(d.overrides)].every((c) => isHex(c as string)) ? null : 'colour'
}

// A colour moved toward white or black until it reads on all of `on`.
function reach(colour: string, on: string[], lighter: boolean): string {
  const to = lighter ? 255 : 0
  const from = [1, 3, 5].map((i) => parseInt(colour.slice(i, i + 2), 16))
  for (let step = 0; step <= 100; step++) {
    const c = '#' + from.map((v) => Math.round(v + (to - v) * step / 100).toString(16).padStart(2, '0')).join('')
    if (on.every((x) => contrast(c, x) >= 4.5)) return c
  }
  return lighter ? '#ffffff' : '#000000'
}

/** The colours a preview draws: the seeds, what the theme sets itself, and a near guess at what the server works out. */
export function previewPalette(d: MadeDraft): Palette {
  const { seeds, overrides } = d
  if (draftProblem({ ...d, name: 'x' })) return { ...FALLBACK[d.scheme] }
  const accentFg = contrast('#ffffff', seeds.accent) >= contrast('#0e1013', seeds.accent) ? '#ffffff' : '#0e1013'
  return {
    ...seeds,
    accentHover: seeds.accent,
    accentFg,
    accentText: reach(seeds.accent, [seeds.bg, seeds.bg2, seeds.bg3], d.scheme === 'dark'),
    controlLine: seeds.fg3,
    ...overrides,
  }
}

export type Faint = { text: string; surface: string; ratio: number }

/** Text under 4.5 to 1: every kind of text on every surface it is drawn on, and the label on the accent. */
export function faintText(p: Palette): Faint[] {
  const out: Faint[] = []
  const check = (text: string, surface: string) => {
    const a = p[text]?.slice(0, 7), b = p[surface]?.slice(0, 7)
    if (!a || !b || !isHex(a) || !isHex(b)) return
    const ratio = contrast(a, b)
    if (ratio < 4.5) out.push({ text, surface, ratio: Math.floor(ratio * 100) / 100 })
  }
  for (const text of ['fg', 'fg2', 'fg3', 'accentText', 'danger', 'ok', 'warn']) for (const s of ['bg', 'bg2', 'bg3']) check(text, s)
  check('accentFg', 'accent')
  return out
}

/** The CSS variables of a palette, as name and value. */
export function paletteVars(p: Palette, varName: (token: string) => string): Record<string, string> {
  const out: Record<string, string> = {}
  for (const [k, v] of Object.entries(p)) out[varName(k)] = v
  const rgb = (h: string) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16)).join(' ')
  if (p.bg) out['--bg-rgb'] = rgb(p.bg)
  if (p.accent) out['--accent-rgb'] = rgb(p.accent)
  if (p.accentText) out['--brand-accent'] = p.accentText
  return out
}

// ---------------------------------------------------------------- which look and theme hold

export type Scope = 'device' | 'all' | 'everyone'
export type Chosen = { for: string; formFactor?: string; look: string; theme?: string }

export const DEFAULT_LOOK = 'lumen'

export const scopeQuery = (scope: Scope, formFactor: string): { for: 'me' | 'everyone'; formFactor?: string } =>
  scope === 'device' ? { for: 'me', formFactor } : scope === 'all' ? { for: 'me' } : { for: 'everyone' }

export const chosenAt = (chosen: Chosen[], scope: Scope, formFactor: string): Chosen | undefined => {
  const q = scopeQuery(scope, formFactor)
  return chosen.find((c) => c.for === q.for && (c.formFactor || undefined) === q.formFactor)
}

/** The server's order: mine for this device, mine for any, everyone's for this device, everyone's for any. */
export function effectiveChoice(chosen: Chosen[], formFactor: string): Chosen | undefined {
  return chosenAt(chosen, 'device', formFactor) ?? chosenAt(chosen, 'all', formFactor)
    ?? chosen.find((c) => c.for === 'everyone' && c.formFactor === formFactor) ?? chosenAt(chosen, 'everyone', formFactor)
}

/** A built-in theme is never deleted; another only by its owner or an administrator. When unsure, no. */
export const mayDelete = (theme: { builtin?: boolean; own?: boolean }, role: string): boolean =>
  theme.builtin === false && (theme.own === true || role === 'admin')

// ---------------------------------------------------------------- look policy

export type Requirement = { experience?: string; theme?: string; by?: string; at?: string }
/** By kind of person (everyone, kids, and whatever else the server has), and by profile. */
export type Required = { profiles?: Record<string, Requirement>; [kind: string]: Requirement | Record<string, Requirement> | undefined }
export type Policy = {
  default?: Record<string, string>
  allowed?: string[]
  required?: Required
  profileThemes?: boolean
}

const KINDS = ['everyone', 'adults', 'kids', 'guests']

/** The kinds of person to ask about: everyone and kids, and every other kind the server names under `required`. */
export function kindsOf(p: Policy): string[] {
  const at = (k: string) => (KINDS.includes(k) ? KINDS.indexOf(k) : KINDS.length)
  return [...new Set(['everyone', 'kids', ...Object.keys(p.required ?? {})])].filter((k) => k !== 'profiles').sort((a, b) => at(a) - at(b))
}

export const kindRule = (p: Policy, kind: string): Requirement | undefined => (kind === 'profiles' ? undefined : p.required?.[kind] as Requirement | undefined)

/** The policy as it is sent: empty requirements left out, so an empty one never requires anything. */
export function cleanPolicy(p: Policy): Policy {
  const need = (r?: Requirement) => (r && (r.experience || r.theme) ? { ...(r.experience ? { experience: r.experience } : {}), ...(r.theme ? { theme: r.theme } : {}) } : undefined)
  const profiles = Object.fromEntries(Object.entries(p.required?.profiles ?? {}).map(([id, r]) => [id, need(r)] as const).filter(([, r]) => r)) as Record<string, Requirement>
  const kinds = Object.fromEntries(kindsOf(p).map((k) => [k, need(kindRule(p, k))] as const).filter(([, r]) => r)) as Record<string, Requirement>
  return {
    default: Object.fromEntries(Object.entries(p.default ?? {}).filter(([, v]) => v)),
    allowed: p.allowed ?? [],
    required: { ...kinds, ...(Object.keys(profiles).length ? { profiles } : {}) },
    profileThemes: p.profileThemes === true,
  }
}

/** The starting looks that are not among the allowed ones: the server refuses such a policy. */
export const wrongDefaults = (p: Policy): string[] =>
  p.allowed?.length ? Object.entries(p.default ?? {}).filter(([, v]) => v && !p.allowed!.includes(v)).map(([k]) => k) : []

// ---------------------------------------------------------------- the frame's regions

export type Region = { id: string; label: string; positions?: string[]; styles?: string[]; locked?: boolean; off?: boolean }
export type Placement = { position?: string; style?: string; visible?: boolean }
export type Placements = Record<string, Placement>

export function place(regions: Region[], placements: Placements, id: string, set: Placement): Placements {
  const r = regions.find((x) => x.id === id)
  if (!r) return placements
  const next: Placement = { ...(placements[id] || {}) }
  if (set.position !== undefined && r.positions?.includes(set.position)) next.position = set.position
  if (set.style !== undefined && r.styles?.includes(set.style)) next.style = set.style
  if (set.visible !== undefined && !(r.locked && set.visible === false)) next.visible = set.visible
  return { ...placements, [id]: next }
}

/** Whole arrangements. A position a region doesn't have is left alone. */
export const PRESETS: { id: string; set: Placements }[] = [
  { id: 'left', set: { nav: { position: 'start' }, brand: { position: 'start' }, search: { position: 'nav' }, profile: { position: 'nav' } } },
  { id: 'top', set: { nav: { position: 'top' }, brand: { position: 'top' }, search: { position: 'top' }, profile: { position: 'top' } } },
  { id: 'right', set: { nav: { position: 'end' }, brand: { position: 'top' }, search: { position: 'top' }, profile: { position: 'nav' } } },
  { id: 'bottom', set: { nav: { position: 'bottom' }, brand: { position: 'top' }, search: { position: 'top' }, profile: { position: 'top' } } },
  { id: 'calm', set: { clock: { visible: false }, legend: { visible: false } } },
  { id: 'dockbottom', set: { dock: { position: 'bottom' }, clock: { position: 'dock' } } },
]

export const applyPreset = (regions: Region[], placements: Placements, set: Placements): Placements =>
  Object.entries(set).reduce((all, [id, p]) => place(regions, all, id, p), placements)

/**
 * What is kept. For a person: what they had kept and what they changed now, so the server's arrangement still reaches
 * the rest. For everyone: the whole arrangement as shown, since the server can't say what everyone's was.
 */
export function placementsToSave(scope: Scope, shown: Placements, own: Placements, changed: string[]): Placements {
  const ids = scope === 'everyone' ? Object.keys(shown) : [...new Set([...Object.keys(own), ...changed])]
  return Object.fromEntries(ids.filter((id) => shown[id]).map((id) => [id, shown[id]]))
}

// ---------------------------------------------------------------- moving a region

/** The next of a region's places, `by` steps on; round at both ends. A region with none stays. */
export function stepPosition(positions: string[] | undefined, at: string | undefined, by: number): string | undefined {
  if (!positions?.length) return at
  const i = positions.indexOf(at ?? '')
  if (i < 0) return positions[by > 0 ? 0 : positions.length - 1]
  return positions[(((i + by) % positions.length) + positions.length) % positions.length]
}

// ---------------------------------------------------------------- undo and redo

export type History<T> = { past: T[]; now: T; future: T[] }
export const startHistory = <T>(now: T): History<T> => ({ past: [], now, future: [] })
export const pushHistory = <T>(h: History<T>, now: T): History<T> => ({ past: [...h.past.slice(-19), h.now], now, future: [] })
export const undoHistory = <T>(h: History<T>): History<T> => (h.past.length ? { past: h.past.slice(0, -1), now: h.past[h.past.length - 1], future: [h.now, ...h.future] } : h)
export const redoHistory = <T>(h: History<T>): History<T> => (h.future.length ? { past: [...h.past, h.now], now: h.future[0], future: h.future.slice(1) } : h)

// ---------------------------------------------------------------- what a look brings besides colours

export const EFFECTS = ['glass', 'gloss', 'glow', 'texture', 'bevel'] as const
export type Look = {
  type?: string
  effects?: Partial<Record<(typeof EFFECTS)[number], string>>
  motion?: { focus?: string; screen?: string; overshoot?: boolean }
  shape?: { radiusMultiple?: number; cardSet?: string }
}

const WORD = /^[a-z][a-zA-Z-]{0,30}$/
const word = (v: unknown, otherwise: string) => (typeof v === 'string' && WORD.test(v) ? v : otherwise)

/**
 * The data- attributes of <html> a look asks for (finish.css draws them), and its corner multiple. `calm`: modest
 * hardware or less transparency asked for, so every effect is a level lower.
 */
export function lookData(look: Look, calm: boolean): { data: Record<string, string>; shape?: number } {
  const data: Record<string, string> = {
    type: word(look.type, 'system'),
    cardSet: word(look.shape?.cardSet, 'poster'),
    focusStyle: word(look.motion?.focus, 'ring'),
    screen: word(look.motion?.screen, 'fade'),
    // Never on modest hardware.
    overshoot: !calm && look.motion?.overshoot === true ? 'on' : 'off',
  }
  for (const e of EFFECTS) {
    const level = ['none', 'subtle', 'full'].indexOf(look.effects?.[e] ?? 'none')
    data['fx' + e[0].toUpperCase() + e.slice(1)] = ['none', 'subtle', 'full'][Math.max(0, level - (calm ? 1 : 0))]
  }
  const m = look.shape?.radiusMultiple
  return { data, ...(typeof m === 'number' && m >= 0 && m <= 4 ? { shape: m } : {}) }
}

/** A theme's own glass and gloss colours as CSS properties; anything that isn't a colour is left out. */
export function finishVars(finish: { glass?: Record<string, unknown>; gloss?: unknown[] } | undefined): Record<string, string> {
  const colour = (v: unknown): v is string => typeof v === 'string' && /^(#[0-9a-f]{6}([0-9a-f]{2})?|rgba?\([0-9 .,%/]+\))$/i.test(v)
  const out: Record<string, string> = {}
  for (const k of ['hi', 'lo', 'edge', 'shadow']) { const v = finish?.glass?.[k]; if (colour(v)) out['--glass-' + k] = v }
  ;['hi', 'up', 'lo', 'glow', 'edge'].forEach((k, i) => { const v = finish?.gloss?.[i]; if (colour(v)) out['--gloss-' + k] = v })
  return out
}
