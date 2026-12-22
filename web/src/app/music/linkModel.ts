// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The rules of a song and its music video. Pure.

/** Only the server's own yes lets anyone tie or untie: not known is no. */
export const mayTie = (links: { canEdit?: boolean } | null | undefined) => links?.canEdit === true

/** Saying which one video is a song's, or that it has none, replaces its other ties: an administrator's to do. */
export const mayChooseVideo = (links: { canEdit?: boolean } | null | undefined, role: string | undefined) => mayTie(links) && role === 'admin'

/**
 * The same place on the other side, in seconds: `syncMs` is where the song starts in the video. Undefined where the two
 * don't line up, or the place is outside the other one.
 */
export function placeIn(to: 'song' | 'video', atSec: number, syncMs: number | undefined, lengthSec: number): number | undefined {
  if (syncMs === undefined) return undefined
  const there = to === 'video' ? atSec + syncMs / 1000 : atSec - syncMs / 1000
  return there > 0 && (!(lengthSec > 0) || there < lengthSec) ? there : undefined
}
