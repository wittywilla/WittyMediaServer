// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The rules behind a channel in the app's mini player (TvMini.tsx, live.ts). No imports, so they
// can be tested on their own.

// A place that wants the TV section's one picture (live.ts). `mini` marks the mini player's.
export type SlotLike = { key: string; mini?: boolean }

// Which place gets the picture: the mini player while it has a channel, as it plays on over
// every page, the guide's preview included; otherwise the newest place that wants one.
export function pickSlot<S extends SlotLike>(slots: readonly S[]): S | undefined {
  for (let i = slots.length - 1; i >= 0; i--) if (slots[i].mini && slots[i].key) return slots[i]
  for (let i = slots.length - 1; i >= 0; i--) if (slots[i].key) return slots[i]
  return undefined
}

// The channel one step up (1) or down (-1) from `key`, round the ends, past the ones that can't
// be watched here. Null when there's none to go to.
export function nextChannel<C extends { key: string; encrypted?: unknown }>(list: readonly C[], key: string, dir: 1 | -1): C | null {
  const usable = list.filter((c) => !c.encrypted)
  if (!usable.length) return null
  const i = usable.findIndex((c) => c.key === key)
  if (i < 0) return usable[dir > 0 ? 0 : usable.length - 1]
  const next = usable[(i + dir + usable.length) % usable.length]
  return next.key === key ? null : next
}

// How far through its programme a channel is at `now` (seconds), 0 to 1, for the mini player's
// line. Null with no programme, or one without a length.
export function programmeShare(p: { start: number; end: number } | null | undefined, now: number): number | null {
  if (!p || !(p.end > p.start)) return null
  return Math.max(0, Math.min(1, (now - p.start) / (p.end - p.start)))
}
