// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// When the pages turn in a book read aloud.

export type Turn = { atMs: number; positionMs: number }

/** The page to show at this time of the sound: the last turn at or before it. None before the first. */
export function pageAt(turns: Turn[], atMs: number): number | undefined {
  let found: number | undefined
  for (const turn of turns) { if (turn.atMs > atMs) break; found = turn.positionMs }
  return found
}

/** A turn added while recording. Pages flipped past within a second are one turn; the same page again is none. */
export function addTurn(turns: Turn[], atMs: number, positionMs: number): Turn[] {
  const last = turns[turns.length - 1]
  if (last?.positionMs === positionMs) return turns
  if (last && atMs - last.atMs < 1000 && turns.length > 1) return [...turns.slice(0, -1), { atMs: last.atMs, positionMs }]
  return [...turns, { atMs, positionMs }]
}
