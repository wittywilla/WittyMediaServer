// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Playing on other devices, as plain rules (rules.test.mjs): what this browser says it can do, which commands each player
// takes, where another device is now, and how the server's event streams are read.

import type { RemoteCapabilities, RemoteDevice, RemoteDeviceState } from '../api/client.generated'

/** The players a remote knows. */
export type PlayerKind = 'video' | 'disc' | 'cd' | 'audio' | 'radio' | 'tv' | 'book' | 'photo' | 'game'

const DISCS = ['dvd-iso', 'dvd-folder', 'bluray-iso', 'bluray-folder']
/** The remote's word for a kind of title, as the server has it: every kind of film is a video, on a disc or not. */
export const mediaKind = (kind: string | undefined): string =>
  kind === 'track' || kind === 'album' || kind === 'artist' ? 'audio' : kind === 'photo' ? 'photo' : kind === 'book' || kind === 'comic' ? 'book' : 'video'

/** The kinds opened by a page that isn't a media player (RemoteProvider's usePageTarget). Named here once that page
 * registers itself: a kind claimed with nothing to take it would leave the remote waiting. */
export const PAGE_KINDS: readonly string[] = ['book', 'photo', 'game', 'livetv']

/** What this browser plays and how it can be steered. Every player here seeks, changes volume and speed and takes keys. */
export const CAPABILITIES: RemoteCapabilities = {
  mediaKinds: ['video', 'audio', ...DISCS, ...PAGE_KINDS],
  features: ['seek', 'volume', 'queue', 'audio', 'subtitles', 'navigate', 'rate', 'type'],
}

/** The most titles a queue sent here may have. */
export const MAX_QUEUE = 200

// What each player answers to, beyond `play` (the device's own). A live channel moves only by a number of seconds, a
// station not at all, and a game has the keys and the controller to itself.
const TAKES: Record<PlayerKind, readonly string[]> = {
  video: ['pause', 'resume', 'stop', 'seek', 'next', 'previous', 'volume', 'mute', 'audio', 'subtitle', 'rate', 'navigate'],
  disc: ['pause', 'resume', 'stop', 'seek', 'next', 'previous', 'volume', 'mute', 'audio', 'subtitle', 'rate', 'navigate'],
  cd: ['pause', 'resume', 'stop', 'seek', 'next', 'previous', 'volume', 'mute', 'navigate'],
  audio: ['pause', 'resume', 'stop', 'seek', 'next', 'previous', 'volume', 'mute', 'rate', 'navigate'],
  radio: ['pause', 'resume', 'stop', 'next', 'previous', 'volume', 'mute', 'navigate'],
  tv: ['pause', 'resume', 'stop', 'seek', 'next', 'previous', 'volume', 'mute', 'audio', 'subtitle', 'navigate'],
  book: ['stop', 'next', 'previous', 'navigate'],
  photo: ['pause', 'resume', 'stop', 'next', 'previous', 'navigate'],
  game: ['stop'],
}
export const takes = (player: PlayerKind, command: string): boolean => TAKES[player].includes(command)

/** The player a title of this kind is in, where the kind alone says it; a film may be a file or a disc. */
export const playerOf = (itemKind: string | undefined): PlayerKind | null =>
  itemKind === 'track' ? 'audio' : itemKind === 'book' || itemKind === 'comic' ? 'book' : itemKind === 'photo' ? 'photo' : itemKind === 'radio' ? 'radio' : itemKind === 'game' ? 'game' : null

/** Where this browser is, in a word, for a remote that shows it when nothing plays. */
export function screenWord(pathname: string): string {
  if (pathname === '/' || pathname === '') return 'home'
  const first = pathname.split('/')[1]
  return ({ play: 'player', read: 'reader', tv: 'guide', search: 'search', settings: 'settings', you: 'you' } as Record<string, string>)[first] ?? 'browse'
}

/** The key of this browser's interface that a remote's key is. Home is a place, and playpause is a command. */
export const KEYS: Record<string, string> = {
  up: 'ArrowUp', down: 'ArrowDown', left: 'ArrowLeft', right: 'ArrowRight', select: 'Enter', back: 'Escape', menu: 'm',
}

/** What a device can be asked to do now, for the buttons shown for it. */
export function controls(d: Pick<RemoteDevice, 'online' | 'hidden' | 'state' | 'capabilities' | 'itemKind'>) {
  const has = (f: string) => d.online && (d.capabilities.features ?? []).includes(f)
  // A live channel that isn't a title is listed as idle, with only its screen.
  const live = d.state.screen === 'tv'
  const busy = d.online && (live || (d.state.status !== 'idle' && !!d.state.status))
  // What the player of this kind of title can't do isn't offered, whatever the device claims as a whole.
  const player = d.hidden ? null : playerOf(d.itemKind)
  const can = (c: string) => !player || takes(player, c)
  const length = d.state.durationSec ?? 0
  return {
    play: busy && can('pause'), stop: busy, seek: busy && !d.hidden && has('seek') && length > 0 && can('seek'), step: busy && has('queue') && can('next'),
    volume: has('volume') && d.state.volume !== undefined && can('volume'), audio: has('audio') && (d.state.audioTracks?.length ?? 0) > 1,
    subtitles: has('subtitles') && (d.state.subtitleTracks?.length ?? 0) > 0, keys: has('navigate') && can('navigate'), rate: busy && has('rate') && can('rate'),
  }
}

/** Whether a device can be sent a title of this kind. */
export const plays = (d: Pick<RemoteDevice, 'online' | 'capabilities'>, kind: string): boolean => d.online && (d.capabilities.mediaKinds ?? []).includes(kind)

/** Where a device is now, in seconds: what it last said, carried on at its speed since then while it plays. */
export function placeNow(state: RemoteDeviceState, stateAt: number, serverNow: number): number {
  let at = Number.isFinite(state.positionSec) ? state.positionSec! : 0
  // A report that seems to come from the future (clocks a little apart) counts as now.
  if (state.status === 'playing' && stateAt > 0) at += Math.max(0, serverNow - stateAt) / 1000 * (state.rate && state.rate > 0 ? state.rate : 1)
  const length = state.durationSec ?? 0
  return Math.max(0, length > 0 ? Math.min(at, length) : at)
}

/** The place a seek asks for, inside what plays. */
export function seekTo(command: { positionSec?: number; bySec?: number }, now: number, length: number): number {
  const to = command.positionSec ?? now + (command.bySec ?? 0)
  return Math.max(0, length > 0 ? Math.min(to, length) : to)
}

/** A server queue to hand to a device with the title it is playing: at most `max` entries, that one among them. */
export function handOver(q: { items: readonly { entryId: string; itemId: string }[]; current?: string }, item: string, max: number): { queue: string[]; queueIndex: number } | undefined {
  const at = q.items.findIndex((x) => x.entryId === q.current)
  if (q.items.length < 2 || q.items[at]?.itemId !== item) return undefined
  const from = Math.max(0, Math.min(at, q.items.length - max))
  return { queue: q.items.slice(from, from + max).map((x) => x.itemId), queueIndex: at - from }
}

/** The rest of a season from one episode, in order: what an episode handed to another device plays through. */
export function seasonRest(episodes: readonly { id: string; kind: string; index?: number }[], from: string, max: number): { queue: string[]; queueIndex: number } | undefined {
  const all = episodes.filter((e) => e.kind === 'episode').sort((a, b) => (a.index ?? Infinity) - (b.index ?? Infinity))
  const at = all.findIndex((e) => e.id === from)
  const queue = at < 0 ? [] : all.slice(at, at + max).map((e) => e.id)
  return queue.length > 1 ? { queue, queueIndex: 0 } : undefined
}

/** The entry a queue goes to, or null at its end. */
export const stepIn = (queue: readonly string[], index: number, by: 1 | -1): number | null => (index + by >= 0 && index + by < queue.length ? index + by : null)

/** Reads server-sent events out of a stream's text as it comes in pieces, and says whether anything at all was heard. */
export function eventReader(got: (event: string, data: unknown) => void): (piece: string) => void {
  let rest = ''
  return (piece) => {
    rest += piece
    // Lines may end in \r\n, and a piece may stop between the two.
    for (let end; (end = /\r?\n\r?\n/.exec(rest)); ) {
      const frame = rest.slice(0, end.index)
      rest = rest.slice(end.index + end[0].length)
      let event = 'message'
      const data: string[] = []
      for (const line of frame.split(/\r?\n/)) {
        const at = line.indexOf(':')
        if (at < 1) continue // a comment, which only shows the connection works
        const value = line.slice(at + 1).replace(/^ /, '')
        if (line.slice(0, at) === 'event') event = value
        else if (line.slice(0, at) === 'data') data.push(value)
      }
      if (!data.length) continue
      try { got(event, JSON.parse(data.join('\n'))) } catch { /* not ours to read */ }
    }
  }
}

/** The list a controller sees after an event of its stream. */
export function withEvent(devices: RemoteDevice[] | null, event: string, data: unknown): RemoteDevice[] | null {
  // A `device` event is the device itself.
  const said = data as { devices?: RemoteDevice[]; id?: string }
  if (event === 'snapshot') return said.devices ?? []
  if (event === 'gone') return devices?.filter((d) => d.id !== said.id) ?? devices
  if (event !== 'device' || !said.id) return devices
  const one = data as RemoteDevice
  return devices?.some((d) => d.id === one.id) ? devices.map((d) => (d.id === one.id ? one : d)) : [...(devices ?? []), one]
}
