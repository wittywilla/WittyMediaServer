// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The play queue's rules, apart from the page (queue.test.mjs). The queue is the server's, one per sign-in session, kept
// in step by version: these say what the player shows of it and what Previous does, the same in every Witty app.

import type { Queue, QueueEntry } from '../api/client.generated'

/** Within the first 3 seconds, Previous goes back an entry; after that it starts this one again. */
export const PREVIOUS_WITHIN_S = 3
export const previousOrRestart = (seconds: number): 'previous' | 'restart' => (seconds <= PREVIOUS_WITHIN_S ? 'previous' : 'restart')

/** Where the current entry is, or -1. */
export const currentIndex = (q: Queue | null): number => (q?.current ? q.items.findIndex((e) => e.entryId === q.current) : -1)

/** The entries still to come, in order: after the current one, or all of them with nothing current. */
export function upNext(q: Queue | null): QueueEntry[] {
  if (!q) return []
  const at = currentIndex(q)
  return q.items.slice(at + 1)
}

/** Whether Next and Previous have anywhere to go: past either end only when the queue repeats. */
export function canStep(q: Queue | null): { previous: boolean; next: boolean } {
  const at = currentIndex(q)
  if (!q || at < 0) return { previous: false, next: false }
  const around = q.repeat === 'all' && q.items.length > 1
  return { previous: at > 0 || around, next: at < q.items.length - 1 || around }
}

/** Whether this queue is about the title playing (its current entry is that title). */
export const isPlaying = (q: Queue | null, itemId: string): boolean => {
  const at = currentIndex(q)
  return at >= 0 && q!.items[at].itemId === itemId
}

/** An entry as one line for a person: its title, and what it is from. */
export const entryLine = (e: Pick<QueueEntry, 'title' | 'subtitle'>): string => (e.subtitle ? `${e.title}, ${e.subtitle}` : e.title)

/** Where an entry can move, by one place: the index to send, or null at an end. */
export function moveTo(q: Queue, entryId: string, by: -1 | 1): number | null {
  const at = q.items.findIndex((e) => e.entryId === entryId)
  const to = at + by
  return at < 0 || to < 0 || to >= q.items.length ? null : to
}

/** Repeat goes round: off, then all, then one, then off. */
export const nextRepeat = (mode: string): 'off' | 'one' | 'all' => (mode === 'off' ? 'all' : mode === 'all' ? 'one' : 'off')
