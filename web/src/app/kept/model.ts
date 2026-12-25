// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The rules of what is kept on this device to watch without a network, apart from the browser: what may still be played,
// what fits, how a file that broke off goes on, and whose place in a film is the later one. Pure (model.test.mjs).

export type KeptState = 'waiting' | 'making' | 'getting' | 'paused' | 'failed' | 'ready'
/** Why one failed, for words of the app's own (words.ts). `said` is the server's own answer. */
export type KeptFault = 'full' | 'gone' | 'made' | 'unsupported' | 'said' | 'unknown'

/** A title kept, or on its way, for one account. The film itself is a file (store.ts), its pictures and words apart. */
export type Kept = {
  key: string
  account: string
  item: string
  kind: string
  title: string
  /** An episode's show, and where in it: "S1 E4". */
  show?: string
  at?: string
  season?: number
  number?: number
  year?: number
  runtimeMs?: number
  quality: string
  label: string
  /** The size of the file: an estimate until the server has made it (`sure`). */
  bytes: number
  sure: boolean
  got: number
  state: KeptState
  /** While the server makes the copy: how far, 0 to 1, or its place in the queue. */
  progress?: number
  position?: number
  /** Nothing comes in at the moment: it goes on by itself once the server can be reached. */
  stalled?: boolean
  fault?: KeptFault
  said?: string
  url?: string
  /** When the copy stops being valid unless renewed. */
  endsAt?: string
  addedAt: number
  /** Where the person got to in the copy, and what the server's place was when the two last met. */
  positionMs: number
  watched?: boolean
  knownMs: number
  unsent?: boolean
}

export const keyOf = (account: string, item: string) => `${account}:${item}`

/** The kinds a title's page offers it for. */
export const KEEPS = ['movie', 'episode', 'video']

/** Past its end a copy isn't played until the server has renewed it. One with no end told is not trusted either. */
export const expired = (k: Pick<Kept, 'endsAt'>, now: number): boolean => !(Date.parse(k.endsAt ?? '') > now)
export const playable = (k: Kept, now: number): boolean => k.state === 'ready' && !expired(k, now)

/** A clock set back doesn't make a copy last longer: the latest time ever seen here counts. */
export const honestNow = (now: number, seen: number): number => Math.max(now, seen)

// Left free for the browser and the app itself.
const SPARE = 100e6
/** How much more may be kept: what the browser gives, less what is still on its way. null: the browser doesn't say. */
export function room(estimate: { quota?: number; usage?: number }, all: Pick<Kept, 'state' | 'bytes' | 'got'>[]): number | null {
  if (!estimate.quota) return null
  const coming = all.reduce((n, k) => n + (k.state === 'ready' || k.state === 'failed' ? 0 : Math.max(0, k.bytes - k.got)), 0)
  return Math.max(0, estimate.quota - (estimate.usage ?? 0) - coming - SPARE)
}
export const fits = (bytes: number, left: number | null): boolean => left === null || bytes <= left

type Size = { quality: string; bytes: number; ready: boolean }
/** The size to offer first: 720p or the nearest under it that fits, else the largest that does. */
export function firstPick<T extends Size>(sizes: T[], left: number | null): T | undefined {
  const ok = sizes.filter((s) => fits(s.bytes, left))
  const lines = (s: Size) => Number(/^(\d+)p$/.exec(s.quality)?.[1] ?? 0)
  return ok.filter((s) => lines(s) > 0 && lines(s) <= 720).sort((a, b) => lines(b) - lines(a))[0] ?? [...ok].sort((a, b) => a.bytes - b.bytes)[0]
}

/**
 * How an answer to "the file from byte `from`" is taken: go on writing there, begin again at 0, or not at all. A copy the
 * server made anew has another size, and its end doesn't fit the beginning kept here.
 */
export function goOn(from: number, bytes: number, answer: { status: number; range: string | null; length: string | null }): { at: number; total: number } | null {
  const said = /^bytes (\d+)-\d+\/(\d+)$/.exec(answer.range ?? '')
  if (answer.status === 206 && said) return Number(said[1]) === from && Number(said[2]) === bytes ? { at: from, total: bytes } : null
  if (answer.status !== 200) return null
  const total = Number(answer.length) || bytes
  return { at: 0, total }
}

/** The server began the copy again: what it was making stopped, and asking for it only starts it anew. */
export const beganAgain = (was: { progress?: number; making: boolean }, now: { progress?: number; making: boolean }): boolean =>
  was.making && (!now.making || (now.progress ?? 0) < (was.progress ?? 0) - 0.05)

/**
 * The place to tell the server once it can be reached, or null for none. Someone who went on watching on another device
 * meanwhile keeps that place when it is the later one.
 */
export function placeToSend(k: Pick<Kept, 'positionMs' | 'watched' | 'knownMs' | 'unsent'>, server: { positionMs: number; watched: boolean } | undefined): { positionMs: number; watched?: boolean } | null {
  if (!k.unsent) return null
  const theirs = server?.positionMs ?? 0
  const moved = Math.abs(theirs - k.knownMs) > 1000 || server?.watched === true
  if (moved && !k.watched && (server?.watched || theirs >= k.positionMs)) return null
  return { positionMs: k.positionMs, ...(k.watched ? { watched: true } : {}) }
}

/** Whole days until a copy ends, for "Watch by": under 1 is today. */
export const daysLeft = (endsAt: string | undefined, now: number): number => Math.max(0, Math.floor((Date.parse(endsAt ?? '') - now) / 86400e3)) || 0

/** How far one is, 0 to 100; undefined while nobody can tell. */
export function percent(k: Pick<Kept, 'state' | 'got' | 'bytes' | 'progress'>): number | undefined {
  if (k.state === 'making') return k.progress === undefined ? undefined : Math.round(k.progress * 100)
  if (k.state === 'waiting') return undefined
  return k.bytes > 0 ? Math.min(100, Math.floor((k.got / k.bytes) * 100)) : undefined
}

/** The episode of the same show that comes after it, of those that are here to play. */
export const nextKept = (k: Kept, all: Kept[], now: number): Kept | undefined => {
  const place = (x: Kept) => (x.season ?? 0) * 1e5 + (x.number ?? 0)
  return k.show === undefined ? undefined : all.filter((x) => x.show === k.show && playable(x, now) && place(x) > place(k)).sort((a, b) => place(a) - place(b))[0]
}
