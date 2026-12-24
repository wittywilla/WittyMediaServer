// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which cards of a long grid are near the window (longGrid.ts). Plain numbers in and out, so it is tested here.

/** Cards from one up to another, or `gap` pixels where cards are left out. */
export type Part = { from: number; to: number; gap?: number }

type Grid = {
  count: number
  /** Cards in a block of whole rows. */
  per: number
  /** Between two rows. */
  gap: number
  /** Where the grid starts, from the window's top. */
  top: number
  /** The window's height. */
  room: number
  /** The blocks that have been measured. */
  heights: Map<number, number>
  /** Blocks that stay whatever is seen: the one focus is in, one about to be gone to. */
  keep: number[]
}

/** How far beyond the window cards are ready, in windows. */
const AHEAD = 1.25

export function near({ count, per, gap, top, room, heights, keep }: Grid): Part[] {
  const blocks = Math.ceil(count / per)
  // The last block may be short, so it says nothing of the others.
  const full = [...heights].filter(([b]) => (b + 1) * per <= count).map(([, h]) => h)
  const usual = full.length ? full.reduce((a, h) => a + h, 0) / full.length : room
  const parts: Part[] = []
  let y = top
  for (let b = 0; b < blocks; b++) {
    const h = heights.get(b) ?? usual
    const seen = (y + h > -room * AHEAD && y < room * (1 + AHEAD)) || keep.includes(b)
    const from = b * per, to = Math.min(count, from + per), last = parts[parts.length - 1]
    if (seen) { if (last && last.gap === undefined) last.to = to; else parts.push({ from, to }) }
    else if (last && last.gap !== undefined) { last.to = to; last.gap += gap + h }
    else parts.push({ from, to, gap: h })
    y += h + gap
  }
  return parts.map((p) => (p.gap === undefined ? p : { ...p, gap: Math.round(p.gap) }))
}
