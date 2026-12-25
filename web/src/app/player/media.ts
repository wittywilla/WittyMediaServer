// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The player's rules, apart from the page: what an answer of startPlayback is, and what to keep of where someone got to.

import type { ItemKind, Playback, Track } from '../api/client.generated'

/** HLS needs hls.js where the browser doesn't play it itself. */
export const isHls = (p: Pick<Playback, 'mimeType'>) => /mpegurl/i.test(p.mimeType)

/**
 * Whether the browser's own HLS can be given a list that still grows. Apple's can (told by AirPlay, which only its
 * player has). The one in Chromium says it plays HLS, but on a growing list it names nowhere to seek to and stops with
 * DEMUXER_ERROR_COULD_NOT_PARSE as soon as playbackRate changes: there hls.js plays it.
 */
export const ownHlsWhole = () => typeof window !== 'undefined' && 'WebKitPlaybackTargetAvailabilityEvent' in window

/**
 * A title a module plays (a disc, with its menus) is answered with that module's page in place of an address to play:
 * the server has started nothing. `page` is the page when it is one of this app's; null is a route this app can't open.
 * undefined: an ordinary answer. A route beside an address is only information.
 */
export function playedElsewhere(p: Pick<Playback, 'url'> & { route?: string; positionMs?: number }): string | null | undefined {
  if (p.url || !p.route) return undefined
  if (!/^\/play\/disc\/[\w.-]+\/[^/?#\\]+(\?[^#]*)?$/.test(p.route)) return null
  // Where the person got to goes along as t=, for the disc's page to resume its film there. A route that names a title
  // of its own starts as it says.
  const at = Math.floor((p.positionMs ?? 0) / 1000)
  const q = new URLSearchParams(p.route.split('?')[1])
  if (at <= 0 || q.has('t') || q.has('ttn')) return p.route
  return `${p.route}${p.route.includes('?') ? '&' : '?'}t=${at}`
}

/** Kinds with no picture to show: the player shows the title and its cover. The contract has `track` (music) today;
 * kinds the server adds later for sound (audiobooks, podcasts, radio) are matched by name until it says so itself. */
export const soundOnly = (kind: ItemKind | undefined) => !!kind && (kind === 'track' || /audio|song|podcast|radio/i.test(kind))

export type TrackWords = { track: (n: number) => string; forced: string; sdh?: string; commentary?: string }
/** A track's name for a person: its title, else its language, else its number, with what sort of track it is. */
export function trackName(t: Track, n: number, words: TrackWords): string {
  const name = t.title || (t.language ? languageName(t.language) : '') || words.track(n + 1)
  const tags = [t.forced && words.forced, t.sdh && words.sdh, t.commentary && words.commentary].filter(Boolean)
  return tags.length ? `${name} (${tags.join(', ')})` : name
}

/** The sound to show as playing where the server names none: never a commentary while there is another. */
export const plainAudio = (tracks: Track[]): number | undefined =>
  (tracks.find((x) => x.default && !x.commentary) ?? tracks.find((x) => !x.commentary) ?? tracks[0])?.index
/** The subtitles to show by themselves where the server chose none: the file's default, unless it is a commentary. */
export const plainSubtitle = (tracks: Track[]): number | undefined => tracks.find((s) => s.default && s.url && !s.commentary)?.index
function languageName(tag: string): string {
  try { return new Intl.DisplayNames([navigator.language || 'en'], { type: 'language' }).of(tag) || tag } catch { return tag }
}

/** Where to keep someone's place: every so often while playing, on pause, and when it ends (then as watched). */
export const SAVE_EVERY_MS = 15000
export function progressOf(seconds: number, duration: number): { positionMs: number; watched?: boolean } {
  const positionMs = Math.max(0, Math.round(seconds * 1000))
  // From 95% it counts as the end: credits aren't watched. By share alone, so a short film isn't done halfway through.
  const ended = Number.isFinite(duration) && duration > 0 && seconds / duration >= 0.95
  return ended ? { positionMs, watched: true } : { positionMs }
}

/**
 * The length of a title in seconds, the one figure every part of the player counts with. A growing HLS list says
 * Infinity (a browser's own HLS) or only what is listed so far (hls.js): then it is the item's runtime from the server.
 * Once the list is complete, or for a file played as it is, the element's own finite length is the truth. 0: not known.
 */
export const LENGTH_SLACK_S = 5
export function titleLength(elementDuration: number, runtimeMs: number | undefined, complete: boolean): number {
  const runtime = runtimeMs && Number.isFinite(runtimeMs) && runtimeMs > 0 ? runtimeMs / 1000 : 0
  if (!Number.isFinite(elementDuration) || elementDuration <= 0) return runtime
  if (!complete && elementDuration < runtime - LENGTH_SLACK_S) return runtime
  return elementDuration
}

/** h:mm:ss or m:ss. */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(Number.isFinite(seconds) ? seconds : 0))
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), r = s % 60
  return (h ? `${h}:${String(m).padStart(2, '0')}` : String(m)) + ':' + String(r).padStart(2, '0')
}

/** Where playing starts: where the person got to (resume), the start, or a time in seconds. */
export type PlayFrom = { resume?: boolean; at?: number; version?: string }

/** The player's own page for an item, without what the address says about where to start. */
export const playRoute = (item: string) => `/play/${encodeURIComponent(item)}`

/**
 * Where a play action goes in the app: /play/:item, from where the person got to; `?from=start` to start over (resume
 * false, or at 0); `?at=` seconds to start at a time. `?mini=1` opens it in the corner, over the page it came from.
 */
export function playPath(item: string, from: PlayFrom = {}, mini = false): string {
  const q = new URLSearchParams()
  const at = from.at !== undefined && Number.isFinite(from.at) && from.at > 0 ? Math.round(from.at * 1000) / 1000 : undefined
  if (at !== undefined) q.set('at', String(at))
  else if (from.resume === false || from.at === 0) q.set('from', 'start')
  if (from.version) q.set('version', from.version)
  if (mini) q.set('mini', '1')
  const s = q.toString()
  return playRoute(item) + (s ? `?${s}` : '')
}

/** The short side of the screen in real pixels, which the server chooses among a title's copies by. */
export function screenLines(): number | undefined {
  if (typeof screen === 'undefined') return undefined
  const lines = Math.round(Math.min(screen.width, screen.height) * (window.devicePixelRatio || 1))
  return lines > 0 ? lines : undefined
}

/**
 * What the player's address asks for: the place to start in milliseconds (undefined: where the person got to), which
 * copy of a title with several (left out: the server chooses), and the corner.
 */
export function playFromSearch(search: string): { atMs: number | undefined; mini: boolean; version?: string } {
  const q = new URLSearchParams(search)
  const at = Number(q.get('at'))
  const atMs = q.get('at') !== null && Number.isFinite(at) && at >= 0 ? Math.round(at * 1000) : q.get('from') === 'start' ? 0 : undefined
  const version = q.get('version')
  return { atMs, mini: q.get('mini') === '1', ...(version ? { version } : {}) }
}

/** A stream's own page: its address (a path of this server, serverStream) in the route, so each stream is a page. */
export const streamRoute = (url: string) => `/stream/${encodeURIComponent(url)}`

/** Where a stream plays in the app: its page, with its title, muted when asked, and `?mini=1` for the corner. */
export function streamPath(url: string, o: { title?: string; muted?: boolean } = {}, mini = false): string {
  const q = new URLSearchParams()
  if (o.title) q.set('title', o.title)
  if (o.muted) q.set('muted', '1')
  if (mini) q.set('mini', '1')
  const s = q.toString()
  return streamRoute(url) + (s ? `?${s}` : '')
}

/** What a stream page's address asks for. */
export function streamFromSearch(search: string): { title?: string; muted: boolean; mini: boolean } {
  const q = new URLSearchParams(search)
  const title = q.get('title')?.trim().slice(0, 200)
  return { ...(title ? { title } : {}), muted: q.get('muted') === '1', mini: q.get('mini') === '1' }
}

/**
 * The ticket of a stream from outside: the signed address the server puts in a play action in place of the outside one.
 * It has no file ending, so what it is has to be asked (the answer's Content-Type).
 */
export const outsideTicket = (url: string): string | null => /^\/api\/v2\/streams\/outside\/([\w-]+)$/.exec(url.split('?')[0])?.[1] ?? null

/**
 * A stream played as it is, in the shape the player plays an answer from the server: no session to tell, no place to
 * keep, no tracks to choose. HLS when its address says .m3u8 (hls.js where the browser doesn't play HLS itself).
 */
export function streamPlayback(url: string, sent = ''): Playback {
  const hls = /mpegurl/i.test(sent) || /\.m3u8$/i.test(url.split('?')[0])
  return { id: '', kind: 'other', hasVideo: true, method: 'direct', reasons: [], segments: [], chapters: [], url, mimeType: hls ? 'application/vnd.apple.mpegurl' : '', positionMs: 0, audioTracks: [], subtitleTracks: [] }
}
