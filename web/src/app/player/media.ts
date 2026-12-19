// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The player's rules, apart from the page: what an answer of startPlayback is, and what to keep of where someone got to.

import type { ItemKind, Playback, Track } from '../api/client.generated'

/** HLS needs hls.js where the browser doesn't play it itself. */
export const isHls = (p: Pick<Playback, 'mimeType'>) => /mpegurl/i.test(p.mimeType)

/** Kinds with no picture to show: the player shows the title and its cover. The contract has `track` (music) today;
 * kinds the server adds later for sound (audiobooks, podcasts, radio) are matched by name until it says so itself. */
export const soundOnly = (kind: ItemKind | undefined) => !!kind && (kind === 'track' || /audio|song|podcast|radio/i.test(kind))

/** A track's name for a person: its title, else its language, else its number. */
export function trackName(t: Track, n: number, words: { track: (n: number) => string; forced: string }): string {
  const name = t.title || (t.language ? languageName(t.language) : '') || words.track(n + 1)
  return t.forced ? `${name} (${words.forced})` : name
}
function languageName(tag: string): string {
  try { return new Intl.DisplayNames([navigator.language || 'en'], { type: 'language' }).of(tag) || tag } catch { return tag }
}

/** Where to keep someone's place: every so often while playing, on pause, and when it ends (then as watched). */
export const SAVE_EVERY_MS = 15000
export function progressOf(seconds: number, duration: number): { positionMs: number; watched?: boolean } {
  const positionMs = Math.max(0, Math.round(seconds * 1000))
  // The last minute or 95% counts as the end: credits aren't watched.
  const ended = Number.isFinite(duration) && duration > 0 && (seconds >= duration - 60 || seconds / duration >= 0.95)
  return ended ? { positionMs, watched: true } : { positionMs }
}

/** h:mm:ss or m:ss. */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(Number.isFinite(seconds) ? seconds : 0))
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), r = s % 60
  return (h ? `${h}:${String(m).padStart(2, '0')}` : String(m)) + ':' + String(r).padStart(2, '0')
}

/** Where a play action goes in the app: /play/:item, from where the person got to unless it starts over. */
export const playPath = (item: string, resume: boolean) => `/play/${encodeURIComponent(item)}${resume ? '' : '?from=start'}`
