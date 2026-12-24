// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The music player's rules, with nothing drawn.
import type { KaraokeState, Queue, QueueEntry, RepeatMode } from '../api/client.generated'

/** What plays after the current entry, or undefined at the end. */
export function nextEntry(q: Queue | null, repeat: RepeatMode | undefined = q?.repeat): QueueEntry | undefined {
  if (!q) return undefined
  const at = q.items.findIndex((x) => x.entryId === q.current)
  if (at < 0) return undefined
  if (repeat === 'one') return q.items[at]
  return q.items[at + 1] ?? (repeat === 'all' ? q.items[0] : undefined)
}

export const currentEntry = (q: Queue | null): QueueEntry | undefined => q?.items.find((x) => x.entryId === q.current)

export const nextRepeat = (r: RepeatMode): RepeatMode => (r === 'off' ? 'all' : r === 'all' ? 'one' : 'off')

/** A song, as against something spoken, which keeps its place and may be played faster. */
export const isSong = (e: Pick<QueueEntry, 'kind'> | undefined) => e?.kind === 'track'

/** Where an entry dragged or stepped to `to` lands, or null when it stays where it is. */
export function movedTo(q: Queue, entryId: string, to: number): number | null {
  const at = q.items.findIndex((x) => x.entryId === entryId)
  const index = Math.max(0, Math.min(q.items.length - 1, to))
  return at < 0 || index === at ? null : index
}

/** Where "play next" puts an entry: right after the one playing, counted with the entry taken out. */
export function afterCurrent(q: Queue, entryId: string): number {
  const rest = q.items.filter((x) => x.entryId !== entryId)
  return rest.findIndex((x) => x.entryId === q.current) + 1
}

// Why nothing can be played yet, where asking for it to be made may help. Every other reason hides karaoke.
const MAKEABLE = ['not-made', 'busy', 'failed']
export const karaokeOffered = (k: KaraokeState | null) => !!k && (k.state === 'ready' || k.state === 'preparing' || MAKEABLE.includes(k.reason))

/** How loud a part is for a vocals level from 0 to 1. In a blend the whole song is crossed with the instrumental. */
export function partLevel(mix: string, role: string, vocals: number): number {
  if (role === 'vocals') return vocals
  if (role === 'full') return vocals
  return mix === 'blend' ? 1 - vocals : 1
}

/** Whether a title was left in the middle: begun, and short of the last twentieth, from which it counts as finished
    (player/media.ts progressOf). */
export const midway = (positionMs: number | undefined, runtimeMs: number): boolean => !!positionMs && positionMs > 0 && positionMs < runtimeMs * 0.95
