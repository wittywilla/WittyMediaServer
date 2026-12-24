// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A module's view that keeps playing in a corner after its page is left (FrameState.corner): live TV in the mini
// player, today. The view says it is there (setCorner); the frame lays out its card, draws its name and its Expand and
// Close, and says where the view goes (Frame::corner_at, cornerPlace). Closing it from the frame calls the view's stop.

import { useSyncExternalStore } from 'react'

export type Corner = { label: string; to: string; stop: () => void }
// `free`: how far the card goes across and down from the start of its room to the end (across is negative where the
// language is read from the right), so a drag or a key press can be turned into a place.
export type CornerPlace = { card: Rect; view: Rect; free: { x: number; y: number } }
// Where this person put it on this device (FrameCorner.place: each 0 to 1), and whether its Move button is on.
export type CornerKept = { place: [number, number] | null; moving: boolean }
type Rect = { x: number; y: number; w: number; h: number }

function store<T>(first: T) {
  let v = first
  const subs = new Set<() => void>()
  return {
    get: () => v,
    set: (next: T) => { if (next === v) return; v = next; subs.forEach((f) => f()) },
    use: () => useSyncExternalStore((f) => { subs.add(f); return () => { subs.delete(f) } }, () => v, () => first),
  }
}

const PLACE = 'wms.cornerPlace'
function keptPlace(): [number, number] | null {
  try { const v = JSON.parse(localStorage.getItem(PLACE) || 'null'); return Array.isArray(v) && v.length === 2 && v.every((n) => typeof n === 'number' && n >= 0 && n <= 1) ? [v[0], v[1]] : null } catch { return null }
}

const kept = store<CornerKept>({ place: keptPlace(), moving: false })
const corner = store<Corner | null>(null)
const place = store<CornerPlace | null>(null)

export const setCorner = (c: Corner | null) => { if (!c) setCornerMoving(false); corner.set(c) }
export const useCornerKept = kept.use
export const cornerKept = kept.get
export const setCornerMoving = (moving: boolean) => { if (moving !== kept.get().moving) kept.set({ ...kept.get(), moving }) }
// Moves it by so many points on the screen, staying in its room, and keeps the place.
export function moveCorner(dx: number, dy: number) {
  const free = place.get()?.free
  if (!free) return
  const [x, y] = kept.get().place ?? [1, 1]
  const to = (share: number, by: number, all: number) => (all ? Math.min(1, Math.max(0, share + by / all)) : share)
  const next: [number, number] = [to(x, dx, free.x), to(y, dy, free.y)]
  kept.set({ ...kept.get(), place: next })
  try { localStorage.setItem(PLACE, JSON.stringify(next)) } catch { /* for this visit only */ }
}
export const currentCorner = corner.get
export const useCorner = corner.use
// Where the frame put the view: null while the frame isn't drawn (the view then places itself).
export const setCornerPlace = (p: CornerPlace | null) => place.set(p && JSON.stringify(p) === JSON.stringify(place.get()) ? place.get() : p)
export const useCornerPlace = place.use
export const currentPlace = place.get

// The frame's state for the corner: what the view said, without its stop.
export const cornerState = (c: Corner | null, k: CornerKept = kept.get()) => (c ? { label: c.label, to: c.to, ...(k.place ? { place: k.place } : {}), ...(k.moving ? { moving: true } : {}) } : null)

// What picking a stop did to the corner: Close cleared it with no action, so the view stops.
export function cornerClosed(before: { corner: unknown }, after: { corner: unknown }, action: unknown): boolean {
  return !!before.corner && !after.corner && !action
}
