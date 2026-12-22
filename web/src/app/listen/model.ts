// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which streams are sound to listen to (a module's station or episode), and the rules of playing them. Pure.

export type Listened =
  | { kind: 'station'; now: string }
  | { kind: 'episode'; place: string }

const MODULE = /^\/api\/v2(\/modules\/[\w.-]+)(\/stations\/[\w-]+|\/episodes\/[\w-]+\/[\w-]+)\/stream(\?|$)/

/** What a stream's address says it is, or null where it is something else, for the video player. */
export function listened(url: string): Listened | null {
  const m = MODULE.exec(url)
  if (!m) return null
  // A station's now-playing route sits beside its stream. An episode is known without the ticket, which changes.
  return m[2].startsWith('/stations/') ? { kind: 'station', now: m[1] + m[2] + '/now' } : { kind: 'episode', place: m[1] + m[2] }
}

/** How long to wait before each new try at a station that stopped; after the last, it is said. */
export const RETRY_MS = [2000, 5000, 10000]
/** A station silent this long is taken as gone. */
export const STALL_MS = 15000
export const NOW_MS = 20000
