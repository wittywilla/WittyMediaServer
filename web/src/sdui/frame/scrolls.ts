// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The sums of a part of the frame that is longer than its room (a side menu with more entries than the window is tall).
import type { Rect, Scroller } from './scene'

/** How far it can be scrolled. */
export const furthest = (s: Scroller) => Math.max(0, s.content - (s.down ? s.rect.h : s.rect.w))

/** How much further on screen what is in it stands, once it is scrolled this far: [along, down]. */
export const moved = (s: Scroller, far: number): [number, number] => (s.down ? [0, -far] : [s.from_right ? far : -far, 0])

/** How far it has to be scrolled for this entry to be whole in sight, with half of the one beside it. */
export function scrolledTo(s: Scroller, r: Rect, far: number): number {
  const size = s.down ? r.h : r.w, room = s.down ? s.rect.h : s.rect.w
  const start = s.down ? r.y - s.rect.y : s.from_right ? s.rect.x + s.rect.w - r.x - r.w : r.x - s.rect.x
  const peek = Math.min(size / 2, Math.max(0, (room - size) / 2))
  const to = start - peek < far ? start - peek : start + size + peek > far + room ? start + size + peek - room : far
  return Math.max(0, Math.min(furthest(s), to))
}

/** What of `r` lies in `room`, as a clip-path; undefined when all of it does. */
export function cutTo(room: Rect, r: Rect): string | undefined {
  const top = room.y - r.y, bottom = r.y + r.h - room.y - room.h, left = room.x - r.x, right = r.x + r.w - room.x - room.w
  if (Math.max(top, bottom, left, right) <= 0) return undefined
  return `inset(${[top, right, bottom, left].map((n) => Math.max(0, Math.round(n)) + 'px').join(' ')})`
}
