// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A watch party's rules, apart from the page (party.test.mjs): what a profile may do with parties, where a player should
// be, how it catches up, and how the queue is edited.
import type { SyncLimits, SyncplayInfo, SyncRoom, SyncRoomState } from '../api/client.generated'

/** What this profile may do. Not known is no. */
export const allowed = (info: Pick<SyncplayInfo, 'enabled' | 'canStart' | 'canJoin'> | null | undefined) => ({
  on: info?.enabled === true,
  start: info?.enabled === true && info.canStart === true,
  join: info?.enabled === true && info.canJoin === true,
})

/** Whether this member's player may play anything at all now. Anything unsure is no. */
export const mayPlay = (room: Pick<SyncRoom, 'blocked' | 'timeUp' | 'state'>): boolean => room.blocked === false && room.timeUp === false && !!room.state.itemId

/** Whether this member may play, pause and seek for everyone. Only what the server says outright, and only while they
 * may see what plays. */
export const mayControl = (room: Pick<SyncRoom, 'canControl' | 'blocked' | 'timeUp' | 'state'>): boolean => room.canControl === true && mayPlay(room)

/** Where the room is, in seconds, at a server time, and whether it runs: before atMs it holds at positionSec. */
export function roomPlace(s: SyncRoomState, serverMs: number): { at: number; running: boolean; startsInMs: number } {
  const wants = !s.paused && !s.waiting
  const running = wants && serverMs >= s.atMs
  return {
    at: running ? s.positionSec + (serverMs - s.atMs) / 1000 * (s.rate > 0 ? s.rate : 1) : s.positionSec,
    running, startsInMs: wants && !running ? s.atMs - serverMs : 0,
  }
}

/** While the room holds, a player this far off is put right: on the frame where seeking is cheap (a file sent as it
 * is), within half a second where a seek starts a converted stream again. */
const HOLD_EXACT_S = 0.08, HOLD_NEAR_S = 0.5
/** "Ready" is loaded and this close to the room. */
export const READY_WITHIN_S = 2

export type Correction = { seek?: number; rate: number; nudging: boolean }

/** Brings a player at `at` to the room at `want`: left alone when close, made a little faster or slower when off, moved when far off. */
export function correct(
  at: number, want: number, running: boolean, rate: number, nudging: boolean,
  limits: Pick<SyncLimits, 'driftStillSec' | 'driftSettledSec' | 'driftSeekSec' | 'driftRate'>,
  cheap = true,
): Correction {
  const off = at - want
  if (!running) return { rate, nudging: false, ...(Math.abs(off) > (cheap ? HOLD_EXACT_S : HOLD_NEAR_S) ? { seek: want } : {}) }
  if (Math.abs(off) >= limits.driftSeekSec) return { seek: want, rate, nudging: false }
  if (Math.abs(off) <= (nudging ? limits.driftSettledSec : limits.driftStillSec)) return { rate, nudging: false }
  return { rate: rate * (off > 0 ? 1 - limits.driftRate : 1 + limits.driftRate), nudging: true }
}

/** The server's clock less this one's, from a ping's times; and the round trip. */
export function pingSample(p: { t0: number; t1: number; t2: number }, t3: number): { offset: number; rtt: number } {
  return { offset: ((p.t1 - p.t0) + (p.t2 - t3)) / 2, rtt: Math.max(0, (t3 - p.t0) - (p.t2 - p.t1)) }
}
/** The offset of the quickest of the latest round trips: the one with the least room to be wrong. */
export const bestOffset = (samples: readonly { offset: number; rtt: number }[], otherwise: number): number =>
  samples.reduce<{ offset: number; rtt: number } | null>((best, s) => (!best || s.rtt < best.rtt ? s : best), null)?.offset ?? otherwise

/** Whether a party can keep this kind of title in step: films and music can; a book, picture, game, station or disc has no
 * place in time a room could agree on. Not known is no. */
export const keptInStep = (kind: string | undefined): boolean => !!kind && !/^(book|comic|photo|game|radio|disc)/.test(kind)

/** A room code as typed: capitals and no spaces or dashes. The server is as forgiving; this is what is shown. */
export const tidyCode = (typed: string, length = 6): string => typed.toUpperCase().replace(/[^A-Z0-9]/g, '').slice(0, length)

/** An invitation link's secret, from the address's fragment, which never reaches a server's log. */
export const inviteIn = (hash: string): string => new URLSearchParams(hash.replace(/^#/, '')).get('invite') ?? ''

/** At most `max` entries of a queue, the one at `at` among them, and where it is in those. */
export function queueWindow(ids: readonly string[], at: number, max: number): { queue: string[]; index: number } {
  const from = Math.max(0, Math.min(at, ids.length - max))
  return { queue: ids.slice(from, from + max), index: at - from }
}

export type Edit = { queue: string[]; index: number }
/** The queue with one entry moved by one place; what plays stays what plays. Null when it can't. */
export function moved(queue: readonly string[], index: number, entry: number, by: 1 | -1): Edit | null {
  const to = entry + by
  if (entry < 0 || entry >= queue.length || to < 0 || to >= queue.length) return null
  const next = [...queue]
  ;[next[entry], next[to]] = [next[to], next[entry]]
  return { queue: next, index: index === entry ? to : index === to ? entry : index }
}
/** The queue without an entry. The one playing is not taken out this way. */
export function removed(queue: readonly string[], index: number, entry: number): Edit | null {
  if (entry === index || entry < 0 || entry >= queue.length) return null
  return { queue: queue.filter((_, i) => i !== entry), index: entry < index ? index - 1 : index }
}
/** The queue with a title put in: to play now, next, or at the end. Null when there is no room for it. */
export function added(queue: readonly string[], index: number, item: string, at: 'now' | 'next' | 'end', max: number): Edit | null {
  if (queue.length >= max) return null
  const to = at === 'end' ? queue.length : Math.min(index + 1, queue.length)
  const next = [...queue.slice(0, to), item, ...queue.slice(to)]
  return { queue: next, index: at === 'now' ? to : index }
}
/** Only a queue this member sees whole can be sent back: a title they may not see comes as "". */
export const whole = (queue: readonly string[]): boolean => queue.every(Boolean)

// Seeks take time. On a file one lands at once; on a stream the server is converting it asks for that place anew, which
// can take seconds. Asked again before it lands it would start over and never arrive: so one seek is given its time, and
// how long it took is aimed ahead by next time.

/** `at`: when the seek in flight was asked for (0: none). `lag`: how long the last one took, in seconds. */
export type SeekMemo = { at: number; to: number; tries: number; lag: number }
export const newSeekMemo = (): SeekMemo => ({ at: 0, to: -1, tries: 0, lag: 0 })

const SETTLE_MS = 400, CHEAP_SEEK_MS = 5_000, RESTART_SEEK_MS = 25_000, MAX_LAG_S = 12, HOLD_TRIES = 2
export type Loaded = { seeking: boolean; canPlay: boolean }

/** Whether the seek in flight has arrived, or there was none. */
export function seekLanded(m: SeekMemo, nowMs: number, p: Loaded): boolean {
  if (!m.at) return true
  if (nowMs - m.at < SETTLE_MS || p.seeking || !p.canPlay) return false
  m.lag = Math.min(MAX_LAG_S, (nowMs - m.at) / 1000)
  m.at = 0
  return true
}

/** Whether to send the player to `to` now. A held player is sent to one place twice at most. */
export function maySeek(m: SeekMemo, nowMs: number, to: number, running: boolean, p: Loaded, cheap: boolean): boolean {
  if (!seekLanded(m, nowMs, p) && nowMs - m.at < (cheap ? CHEAP_SEEK_MS : RESTART_SEEK_MS)) return false
  if (p.seeking && m.at === 0) return false
  if (!running) {
    if (to === m.to && m.tries >= HOLD_TRIES) return false
    m.tries = to === m.to ? m.tries + 1 : 1
  } else m.tries = 0
  m.to = to
  m.at = nowMs
  return true
}

/** Where to send the player: while the room plays, ahead by what the last seek took, never past the end. */
export function seekAim(m: SeekMemo, to: number, running: boolean, duration: number): number {
  const aim = running ? to + m.lag : to
  return Math.max(0, duration > 0 ? Math.min(aim, Math.max(0, duration - 1)) : aim)
}
