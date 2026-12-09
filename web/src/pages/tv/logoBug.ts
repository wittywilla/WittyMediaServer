// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The channel's logo over the picture, the way a broadcaster's sits in a corner (a "bug").
// The server says where it goes and which stretches of the schedule it shows over
// (docs/CLIENT-API.md, Logo over the picture); the player follows the moment its own
// picture is at, so the logo leaves for the commercials even behind live or started over.
// No imports, so the unit tests can load it on their own.

export type Screen = 'programme' | 'commercial' | 'bumper' | 'slate'
export type Corner = 'top-left' | 'top-right' | 'bottom-left' | 'bottom-right'
// always: up whenever no commercial or bumper plays (over is then not used), as the server's Bug.Always.
export type LogoBug = { on: boolean; corner: Corner; opacity: number; size: number; over: Screen[]; always?: boolean }
export type ScreenPart = { start: number; end: number; screen: Screen }

export const SCREENS: Screen[] = ['programme', 'commercial', 'bumper', 'slate']
export const CORNERS: Corner[] = ['top-left', 'top-right', 'bottom-left', 'bottom-right']
export const OPACITY = { min: 10, max: 100, step: 5 }
export const SIZE = { min: 4, max: 20, step: 1 }

// What a server starts with, as the server's own DefaultBug.
export const DEFAULT_BUG: LogoBug = { on: true, corner: 'bottom-right', opacity: 60, size: 8, over: ['programme'] }

// The stretch of the schedule at moment t (Unix seconds), or null outside them all.
export function screenAt(parts: ScreenPart[] | undefined, t: number | null): Screen | null {
  if (!parts || t == null) return null
  for (const p of parts) if (t >= p.start && t < p.end) return p.screen
  return null
}

// What is on when the stretches don't reach t: what the tune answer says is playing.
type Fallback = { kind?: string; role?: string } | null | undefined
export function screenOf(p: Fallback): Screen | null {
  if (!p?.kind) return null
  if (p.kind === 'slate') return 'slate'
  if (p.kind !== 'filler') return 'programme'
  return p.role === 'ad' || p.role === 'pad' ? 'commercial' : 'bumper'
}

// Whether the logo shows over a screen; null is not knowing what's on, which only "always" shows over.
export function bugOver(bug: LogoBug | undefined, s: Screen | null): boolean {
  if (!bug?.on) return false
  if (bug.always) return s !== 'commercial' && s !== 'bumper'
  return !!s && bug.over.includes(s)
}

// Whether the logo shows at moment t.
export function bugShows(bug: LogoBug | undefined, parts: ScreenPart[] | undefined, t: number | null, fallback?: Fallback): boolean {
  return bugOver(bug, screenAt(parts, t) ?? screenOf(fallback))
}

// Puts what someone chose into the server's bounds and order, so a draft always saves.
export function cleanBug(b: Partial<LogoBug> | undefined): LogoBug {
  const x = { ...DEFAULT_BUG, ...(b || {}) }
  const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, Math.round(Number.isFinite(n) ? n : lo)))
  return {
    on: !!x.on,
    corner: CORNERS.includes(x.corner) ? x.corner : DEFAULT_BUG.corner,
    opacity: clamp(x.opacity, OPACITY.min, OPACITY.max),
    size: clamp(x.size, SIZE.min, SIZE.max),
    over: SCREENS.filter((s) => (x.over || []).includes(s)),
    ...(x.always ? { always: true } : {}),
  }
}
