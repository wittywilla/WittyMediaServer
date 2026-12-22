// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A module's view that keeps playing in a corner after its page is left (FrameState.corner): live TV in the mini
// player, today. The view says it is there (setCorner); the frame lays out its card, draws its name and its Expand and
// Close, and says where the view goes (Frame::corner_at, cornerPlace). Closing it from the frame calls the view's stop.

import { useSyncExternalStore } from 'react'

export type Corner = { label: string; to: string; stop: () => void }
export type CornerPlace = { card: Rect; view: Rect }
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

const corner = store<Corner | null>(null)
const place = store<CornerPlace | null>(null)

export const setCorner = (c: Corner | null) => corner.set(c)
export const currentCorner = corner.get
export const useCorner = corner.use
// Where the frame put the view: null while the frame isn't drawn (the view then places itself).
export const setCornerPlace = (p: CornerPlace | null) => place.set(p && JSON.stringify(p) === JSON.stringify(place.get()) ? place.get() : p)
export const useCornerPlace = place.use
export const currentPlace = place.get

// The frame's state for the corner: what the view said, without its stop.
export const cornerState = (c: Corner | null) => (c ? { label: c.label, to: c.to } : null)

// What picking a stop did to the corner: Close cleared it with no action, so the view stops.
export function cornerClosed(before: { corner: unknown }, after: { corner: unknown }, action: unknown): boolean {
  return !!before.corner && !after.corner && !action
}
