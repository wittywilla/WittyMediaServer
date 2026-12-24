// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A live channel in the app's own player, worked like a cable box: which channel is next, what a typed number means,
// the channels seen lately, and what is on. Pure.

export type Channel = { key: string; number: string; name: string; logo?: string; /** The logo the guide draws for a channel without one. */ made?: string; favourite?: boolean; encrypted?: boolean }
export type Programme = { start: number; end: number; title: string; sub?: string; desc?: string; rating?: string; genre?: string; year?: number; kind?: string; itemId?: number; season?: number; episode?: number; /** The profile may not watch it. */ locked?: boolean; picture?: string; /** In a break: the programme it comes back with. */ back?: Programme }
export type Row = Channel & { hd?: boolean; description?: string; notices?: string[]; canRecord?: boolean; programmes: Programme[] }

/** What the player is given to change channel with: the one asked for, and where that has got to. */
export type ChannelLink = {
  module: string
  /** The channel's own key, without the times of a start over. */
  channel: string
  /** Whether what plays is from earlier (start over, catch-up). */
  past: boolean
  /** Play another: a channel's key, or `key@from-to` for what it showed then. */
  tune: (play: string) => void
  /** A change that hasn't got a picture yet. */
  tuning: boolean
  /** Why the last change failed, in words. */
  failed: string
  retry: () => void
}

/** A play of the TV guide's that is a channel: `lib-5` or `tun-12`, perhaps with the times it starts over from. */
export function channelOf(module: string, key: string | undefined): { channel: string; past: boolean } | null {
  const m = module === 'wittytv' ? /^((?:lib|tun)-\d+)(@\d+-\d+)?$/.exec(key ?? '') : null
  return m ? { channel: m[1], past: !!m[2] } : null
}

/**
 * The channel `by` steps from `key` (1 is up, -1 down), round the ends. Channels that can't be watched are passed over,
 * and with `favourites` all but those, unless there are none.
 */
export function stepTo(list: Channel[], key: string, by: 1 | -1, favourites = false): Channel | null {
  const can = (c: Channel) => !c.encrypted
  const only = favourites && list.some((c) => can(c) && c.favourite)
  const at = list.findIndex((c) => c.key === key)
  for (let n = 1; n <= list.length; n++) {
    const c = list[(((at < 0 ? (by > 0 ? -1 : 0) : at) + by * n) % list.length + list.length) % list.length]
    if (can(c) && (!only || c.favourite)) return c.key === key ? null : c
  }
  return null
}

/** The channels a typed number may mean, the exact one first. */
export function numbered(list: Channel[], typed: string): Channel[] {
  if (!typed) return []
  const exact = list.filter((c) => c.number === typed && !c.encrypted)
  const more = list.filter((c) => c.number !== typed && c.number.startsWith(typed) && !c.encrypted)
  return [...exact, ...more].slice(0, 5)
}

const MOST_RECENT = 8
/** The channels watched lately, newest first, with `key` now at the front. */
export const watched = (recent: string[], key: string) => [key, ...recent.filter((k) => k !== key)].slice(0, MOST_RECENT)

/** A gap between programmes (filler or a slate), never named as a programme of its own. */
const isBreak = (p: Programme) => p.kind === 'filler' || p.kind === 'slate'

/** What is on at a time and the two programmes after it. In a break, `now` stands for the programme it comes
 * back with (`back`), and runs until that starts. */
export function onAt(row: Row | undefined, at: number): { now?: Programme; next?: Programme; later?: Programme } {
  const list = row?.programmes ?? []
  const i = list.findIndex((p) => p.end > at)
  if (i < 0) return {}
  const real = list.slice(i).filter((p) => !isBreak(p))
  const current = list[i]
  if (current.start > at) return { next: real[0], later: real[1] }
  if (!isBreak(current)) return { now: current, next: real[1], later: real[2] }
  const back = real[0]
  // Nothing to come back to: the break is all there is to say.
  if (!back) return { now: current }
  return { now: { ...current, end: back.start, sub: undefined, rating: back.rating, locked: back.locked, back }, next: real[1], later: real[2] }
}

/** How far through a programme is, 0 to 1. */
export const through = (p: Programme | undefined, at: number) => (p && p.end > p.start ? Math.max(0, Math.min(1, (at - p.start) / (p.end - p.start))) : 0)

export type Command =
  | { do: 'banner' } | { do: 'step'; by: 1 | -1 } | { do: 'mini' } | { do: 'recent' } | { do: 'info' } | { do: 'options' }
  | { do: 'last' } | { do: 'digit'; digit: string } | { do: 'live' }

/** What a key asks of a channel, or null when it isn't one of its keys. The arrows are mini guide and recent. */
export function channelKey(key: string, rtl = false): Command | null {
  if (/^[0-9.]$/.test(key)) return { do: 'digit', digit: key }
  switch (key) {
    case 'Enter': return { do: 'banner' }
    case 'ArrowUp': case 'PageUp': case 'ChannelUp': return { do: 'step', by: 1 }
    case 'ArrowDown': case 'PageDown': case 'ChannelDown': return { do: 'step', by: -1 }
    case 'ArrowLeft': return { do: rtl ? 'recent' : 'mini' }
    case 'ArrowRight': return { do: rtl ? 'mini' : 'recent' }
    case 'g': case 'G': case 'Guide': return { do: 'mini' }
    case 'h': case 'H': return { do: 'recent' }
    case 'i': case 'I': case 'Info': return { do: 'info' }
    case 'o': case 'O': case 'ContextMenu': return { do: 'options' }
    case 'Backspace': case 'MediaLast': return { do: 'last' }
    case 'l': case 'L': return { do: 'live' }
  }
  return null
}
