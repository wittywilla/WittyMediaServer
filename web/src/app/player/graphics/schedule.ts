// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which graphics are up, and when to look again. Pure.

import type { Graphic } from './draw.js'

export type Showing = { id: string; at: number; sec: number; graphic: Graphic }
export type Answer = { v: number; serverTime: number; again?: number; showings: Showing[] }

/** The showings up at `t` (Unix seconds by the server's clock): the first of each kind. */
export function upAt(list: Showing[], t: number): Showing[] {
  const kinds = new Set<string>()
  return list.filter((s) => {
    if (t < s.at || t >= s.at + s.sec || kinds.has(s.graphic.kind)) return false
    kinds.add(s.graphic.kind)
    return true
  })
}

/** Seconds until something starts or ends, at most `most`. */
export function nextChange(list: Showing[], t: number, most = 60): number {
  const marks = list.flatMap((s) => [s.at, s.at + s.sec]).filter((m) => m > t + 0.05)
  return Math.max(0.1, Math.min(most, ...marks.map((m) => m - t)))
}

/** An answer read with care: anything else is no graphics. */
export function read(value: unknown): Answer | null {
  const a = value as Partial<Answer> | null
  if (!a || a.v !== 1 || typeof a.serverTime !== 'number' || !Array.isArray(a.showings)) return null
  return { v: 1, serverTime: a.serverTime, again: a.again, showings: a.showings.filter((s) => s && typeof s.at === 'number' && s.sec > 0 && Array.isArray(s.graphic?.layers)) }
}
