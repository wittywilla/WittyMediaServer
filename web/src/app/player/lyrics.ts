// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import type { Lyrics, LyricsLine } from '../api/client.generated'

// What the lyrics beside the player work out, with nothing drawn: tested on its own (lyrics.test.mjs).

/** One press of Sooner or Later, and how far from where they start the words may be moved, which the server holds to as well. */
export const NUDGE_MS = 250
const FURTHEST_MS = 120_000

/** The line being sung at `ms`, or -1 before the first. */
export function lineAt(lines: readonly LyricsLine[], ms: number): number {
  let low = 0, high = lines.length - 1, at = -1
  while (low <= high) {
    const middle = (low + high) >> 1
    if (lines[middle].atMs <= ms) { at = middle; low = middle + 1 } else high = middle - 1
  }
  return at
}

/** The offset after a press, never further than it may go. */
export const nudged = (offsetMs: number, startMs: number, by: number) => Math.max(startMs - FURTHEST_MS, Math.min(startMs + FURTHEST_MS, offsetMs + by))

/** Where in the video, in seconds, a line is sung. */
export const placeOf = (line: LyricsLine, offsetMs: number) => Math.max(0, (line.atMs + offsetMs) / 1000)

/** Another song was being looked up, or this one is being listened to: worth asking again in a moment. */
export const unsettled = (l: Lyrics) => l.retry || l.timing === 'working'
