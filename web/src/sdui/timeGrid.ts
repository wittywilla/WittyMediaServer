// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A TimeGrid's rules (docs/SDUI.md; WittyModule docs/screens/reference/components.md, TimeGrid), apart from drawing
// it: where a slot stands in the window of time, how it reads, and what moving past an edge asks for. The same as
// witty-screens' own (stage.rs, normalise.rs), so every app draws a guide alike.

import type { Action, TimeGridProps, TimeSlotProps } from './screens.ts'

/** The part of the timeline in view, in seconds since 1970. */
export type Window = { start: number; end: number }

/** The window a grid shows, or null when the page says none that makes sense (nothing is drawn then). */
export const windowOf = (p: Pick<TimeGridProps, 'start' | 'end'> | undefined): Window | null =>
  p && typeof p.start === 'number' && typeof p.end === 'number' && p.end > p.start ? { start: p.start, end: p.end } : null

/** Whether a slot is on at `now`. Time with nothing known is never "on". */
export const isOn = (p: TimeSlotProps, now: number): boolean => p.kind !== 'gap' && (p.start ?? 0) <= now && now < (p.end ?? 0)

/** How much of a slot has gone by at `now`, 0 to 1. */
export function gone(p: TimeSlotProps, now: number): number {
  const start = p.start ?? 0, long = (p.end ?? 0) - start
  return long > 0 ? Math.min(1, Math.max(0, (now - start) / long)) : 0
}

/** Where a time is across the window, 0 to 1. */
export const across = (at: number, w: Window): number => (Math.min(w.end, Math.max(w.start, at)) - w.start) / (w.end - w.start)

/** A slot's place in the window: where it starts and how wide it is, 0 to 1. null: none of it is in view. */
export function place(p: TimeSlotProps, w: Window): { at: number; wide: number } | null {
  const at = across(p.start ?? 0, w), to = across(p.end ?? 0, w)
  return to > at ? { at, wide: to - at } : null
}

/** Where the sliver ends at a narrow grid's left edge: what began before the window and has under `least` of it left
 *  is too thin for a word. null: there is none. The cell is left out and the next one takes its room. */
export function sliverEnd(slots: TimeSlotProps[], w: Window, least = 0.16): number | null {
  const s = slots.find((p) => (p.start ?? 0) < w.start && (p.end ?? 0) > w.start && (p.end ?? 0) - w.start < (w.end - w.start) * least)
  return s && slots.some((p) => p.start === s.end) ? s.end ?? null : null
}

/** The marks a slot can carry: the icon each is drawn as. A mark this app doesn't know is not drawn. */
export const MARKS: Record<string, string> = { new: 'sparkles', live: 'live', recording: 'record', reminder: 'clock', favourite: 'star', encrypted: 'warning' }

/** Where moving past an edge goes: half the window earlier or later, on a half hour. */
export function shiftTo(w: Window, dir: 'earlier' | 'later'): number {
  const half = Math.max(1800, Math.round((w.end - w.start) / 2 / 1800) * 1800)
  return w.start + (dir === 'later' ? half : -half)
}

/** The grid's `shift` action with the new left edge put in: params.at, and in the address of a place to go. */
export function shiftAction(a: Action, at: number | 'now'): Action {
  const value = String(at)
  if (a.type !== 'navigate' || !a.to) return { ...a, params: { ...a.params, at: value } }
  const [path, query] = a.to.split('?')
  const q = new URLSearchParams(query)
  q.set('at', value)
  return { ...a, to: `${path}?${q}` }
}

/** Whether going there is this same page at another time, so that it takes the page's place rather than going on from it. */
export const samePage = (a: Action, route: string | undefined): boolean => a.type === 'navigate' && !!a.to && !!route && a.to.split('?')[0] === route.split('?')[0]
