// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// This browser as something other devices play on and steer. It announces itself, keeps a channel open for commands
// while someone could want it, opens what it is asked to play, hands every other command to the player that is open,
// and says what that player is doing. Everything it needs of the page comes in through Surroundings, so it is tested
// without a browser (device.test.mjs).

import { deviceName } from '../device.ts'
import {
  announceRemoteDevice, answerRemoteCommand, forgetRemoteDevice, openRemoteChannel, reportRemoteState,
  type RemoteCommand, type RemoteDeviceState,
} from '../api/client.generated.ts'
import type { Http } from '../api/http'
import { CAPABILITIES, eventReader, KEYS, MAX_QUEUE, stepIn, takes, type PlayerKind } from './rules.ts'

/** A command as it comes down the channel: with the id it is answered by. */
export type Command = RemoteCommand & { id?: string }

/** What a player that is open gives: which it is, what it is doing, and how it obeys. A command it can't carry out throws, in words for whoever holds the remote. */
export type Player = {
  kind: PlayerKind
  item: string
  state: () => RemoteDeviceState
  command: (command: RemoteCommand) => void | Promise<void>
  /** Which commands it takes, where its kind doesn't say (a module's view). */
  takes?: (command: RemoteCommand) => boolean
  /** A disc goes to its film, from whatever menu it is in. */
  toFilm?: () => void | Promise<void>
}

export type Surroundings = {
  http: Http
  /** web, tv, phone, tablet or desktop. */
  kind: string
  /** Opens the player of an item, from a place in seconds, or from where the person got to. */
  open: (item: string, atSec?: number) => void
  home: () => void
  press: (key: string) => void
  /** Puts text in the box that has the focus; false when none does. */
  type?: (text: string) => boolean
  words: Words
  /** The device's id from before, kept for as long as the tab. */
  keep: { get: () => string; set: (id: string) => void }
  hidden: () => boolean
  /** Where in the app this is, said when nothing plays. */
  screen?: () => string
}

/** What a remote is told when something can't be done here. */
export type Words = { nothing: string; cant: string; end: string; start: string; late: string; noBox: string }

const HEARTBEAT_MS = 25_000
const PLAYING_MS = 5_000
/** How long a title may take to open before the remote is told it didn't. The server waits a little longer. */
const OPEN_MS = 7_000
const MOST_WAIT_MS = 30_000

const pause = (ms: number, signal: AbortSignal) => new Promise<void>((done) => {
  if (signal.aborted) { done(); return }
  const id = setTimeout(done, ms)
  signal.addEventListener('abort', () => { clearTimeout(id); done() }, { once: true })
})

type Queue = { items: string[]; index: number }
/** Tracks and a place asked for with a title, given to its player once it can take them. */
type Wanted = { item: string; positionSec?: number; audio?: string; subtitle?: string; toldFilm?: boolean; level?: number }

export class Device {
  /** This device's id while its channel is open; "" when nothing can reach it. */
  id = ''
  private around: Surroundings
  private players: Player[] = []
  private queue: Queue | null = null
  private wanted: Wanted | null = null
  private waiting = new Set<() => void>()
  private run: AbortController | null = null
  private beat: ReturnType<typeof setTimeout> | undefined
  private soon: ReturnType<typeof setTimeout> | undefined
  private allowed = false

  constructor(around: Surroundings) { this.around = around }

  /** Whether other devices may play here. Off takes this one out of their lists. */
  allow(on: boolean) {
    this.allowed = on
    if (on) this.sync(); else this.stop(true)
  }

  /** The person left: the device goes with them. */
  close() { this.allow(false) }

  /** The channel is open while the page shows, or something plays in it. A tab left behind with nothing playing holds no connection. */
  sync() {
    const want = this.allowed && (!this.around.hidden() || this.players.length > 0)
    if (want && !this.run) {
      const run = this.run = new AbortController()
      void this.connect(run.signal).finally(() => { if (this.run === run) this.stop(false) })
    } else if (!want && this.run) this.stop(false)
  }

  /** A player opened. Gives back what to call when it closes. */
  register(player: Player): () => void {
    this.players.push(player)
    // Another entry of the queue opened here is where the queue now is; anything else ends it.
    if (this.queue && this.queue.items[this.queue.index] !== player.item) {
      const at = this.queue.items.indexOf(player.item)
      if (at < 0) this.queue = null; else this.queue.index = at
    }
    if (this.wanted && this.wanted.item !== player.item) this.wanted = null
    for (const heard of [...this.waiting]) heard()
    this.changed()
    this.sync()
    return () => {
      this.players = this.players.filter((p) => p !== player)
      this.changed()
      this.sync()
    }
  }

  /** Something a remote shows changed: it is said shortly, with whatever else changes in the meantime. */
  changed = () => {
    this.soon ??= setTimeout(() => { this.soon = undefined; void this.settle(); this.report() }, 300)
  }

  /** What was playing came to its end: the queue goes on. */
  ended(item: string) {
    if (this.queue?.items[this.queue.index] === item) this.step(1)
  }

  /** Whether a device of the list is this one, its channel open or not. */
  isMe(id: string) { return id === this.id || id === this.around.keep.get() }

  /** The queue a title plays in here, for a device that takes it over. */
  queueOf(item: string): { queue: string[]; queueIndex: number } | undefined {
    const q = this.queue
    return q && q.items.length > 1 && q.items[q.index] === item ? { queue: q.items, queueIndex: q.index } : undefined
  }

  private active(): Player | undefined { return this.players[this.players.length - 1] }

  private stop(forget: boolean) {
    const id = this.id
    this.run?.abort()
    this.run = null
    clearTimeout(this.beat)
    clearTimeout(this.soon)
    this.soon = undefined
    this.id = ''
    if (!forget) return
    this.around.keep.set('')
    if (id) void forgetRemoteDevice(this.around.http, id).catch(() => {})
  }

  private async connect(signal: AbortSignal) {
    const { http, keep, kind } = this.around
    for (let wait = 2_000; !signal.aborted; wait = Math.min(wait * 2, MOST_WAIT_MS)) {
      let why = ''
      try {
        const device = await announceRemoteDevice(http, { v: 1, kind, name: deviceName(navigator.userAgent, 60), capabilities: CAPABILITIES, ...(keep.get() ? { deviceId: keep.get() } : {}) }, { signal })
        keep.set(device.deviceId)
        const answer = await openRemoteChannel(http, device.deviceId, { signal, headers: { Accept: 'text/event-stream' } })
        const read = eventReader((event, data) => {
          if (event === 'hello') { this.id = device.deviceId; wait = 1_000; this.report() }
          else if (event === 'command') void this.obey(data as Command)
          else if (event === 'bye') why = (data as { reason?: string }).reason ?? ''
        })
        const body = answer.body!.getReader()
        const text = new TextDecoder()
        for (let part = await body.read(); !part.done; part = await body.read()) read(text.decode(part.value, { stream: true }))
      } catch (e) {
        // Turned off, or nobody signed in: nothing to keep trying for.
        const status = (e as { status?: number }).status
        if (status === 401 || status === 403) return
      }
      if (!signal.aborted) this.id = ''
      if (why === 'signed-out' || why === 'disabled') return
      await pause(wait, signal)
    }
  }

  private state(): RemoteDeviceState {
    const player = this.active()
    if (!player) {
      const screen = this.around.screen?.()
      return { v: 1, status: 'idle', ...(screen ? { screen } : {}) }
    }
    const q = this.queue
    return { v: 1, ...(player.item ? { itemId: player.item } : {}), ...player.state(), ...(q && q.items.length > 1 ? { queue: q.items, queueIndex: q.index } : {}) }
  }

  private report() {
    if (!this.id) return
    void reportRemoteState(this.around.http, this.id, this.state()).catch(() => { /* the next one says it */ })
    // The heartbeat is one timer, set again by every report: often while something plays, seldom when nothing does.
    clearTimeout(this.beat)
    this.beat = setTimeout(() => this.report(), this.active() ? PLAYING_MS : HEARTBEAT_MS)
  }

  private async obey(command: Command) {
    let error = ''
    try { await this.carryOut(command) } catch (e) { error = (e as Error).message || this.around.words.cant }
    if (command.id && this.id) void answerRemoteCommand(this.around.http, this.id, { id: command.id, ok: !error, ...(error ? { error } : {}) }).catch(() => { /* whoever asked is told it took too long */ })
    this.changed()
  }

  private async carryOut(command: Command) {
    const { words, press, home } = this.around
    const player = this.active()
    if (command.type === 'play') return this.play(command)
    if (command.type === 'type') {
      if (!this.around.type?.(command.text ?? '')) throw new Error(words.noBox)
      return
    }
    if (command.type === 'navigate') {
      if (command.key === 'home') return home()
      if (command.key === 'playpause') { if (player) return player.command({ type: player.state().status === 'paused' ? 'resume' : 'pause' }); throw new Error(words.nothing) }
      const key = Object.hasOwn(KEYS, command.key ?? '') ? KEYS[command.key!] : undefined
      if (!key) throw new Error(words.cant)
      return press(key)
    }
    if (!player) { if (command.type === 'stop') return; throw new Error(words.nothing) }
    if (!(player.takes ? player.takes(command) : takes(player.kind, command.type))) throw new Error(words.cant)
    // A live channel has no places of its own to go to: only back and forward by some seconds.
    if (!player.takes && player.kind === 'tv' && command.type === 'seek' && command.bySec === undefined) throw new Error(words.cant)
    if (command.type === 'stop') this.queue = null
    // A queue steps before a disc's chapters do. A step back first goes to the start of what plays.
    if (this.queue && (command.type === 'next' || command.type === 'previous')) {
      if (command.type === 'previous' && (player.state().positionSec ?? 0) >= 5) return player.command({ type: 'seek', positionSec: 0 })
      if (!this.step(command.type === 'next' ? 1 : -1)) throw new Error(command.type === 'next' ? words.end : words.start)
      return
    }
    return player.command(command)
  }

  private step(by: 1 | -1): boolean {
    const q = this.queue
    const to = q && stepIn(q.items, q.index, by)
    if (!q || to === null) return false
    q.index = to
    this.wanted = null
    this.around.open(q.items[to], 0)
    return true
  }

  private async play(command: Command) {
    let items = command.queue?.length ? command.queue : command.itemId ? [command.itemId] : []
    let index = command.queue?.length ? command.queueIndex ?? 0 : 0
    if (items.length > MAX_QUEUE) {
      const from = Math.max(0, Math.min(index, items.length - MAX_QUEUE))
      items = items.slice(from, from + MAX_QUEUE)
      index -= from
    }
    const item = items[index]
    if (!item) throw new Error(this.around.words.cant)
    // One title is no queue: next and previous are then the player's own, such as a disc's chapters.
    this.queue = items.length > 1 ? { items, index } : null
    this.wanted = { item, positionSec: command.positionSec, audio: command.audio, subtitle: command.subtitle, level: command.level }
    const open = this.active()
    if (open?.item === item) {
      // Already here: it goes to the place asked for, and plays.
      await open.command({ type: 'resume' })
      return this.settle()
    }
    // The remote is told it plays once its player is here, not when it was asked for.
    const here = new Promise<boolean>((done) => {
      const heard = () => { if (this.active()?.item === item) finish(true) }
      const late = setTimeout(() => finish(false), OPEN_MS)
      const finish = (ok: boolean) => { clearTimeout(late); this.waiting.delete(heard); done(ok) }
      this.waiting.add(heard)
    })
    this.around.open(item, command.positionSec)
    if (!await here) throw new Error(this.around.words.late)
  }

  /** Gives the player what came with its title, as soon as it says it can take it: a place once it has a length, a track once it lists it. */
  private async settle() {
    const want = this.wanted, player = this.active()
    if (!want || !player || player.item !== want.item) return
    // Morning music starts quietly: the loudness goes first, before anything is heard at another.
    if (want.level !== undefined) {
      const level = want.level
      want.level = undefined
      try { await player.command({ type: 'volume', level }) } catch { /* it plays at its own loudness */ }
    }
    const now = player.state()
    if (player.toFilm && want.positionSec && !now.durationSec && !want.toldFilm) {
      if (now.status === 'buffering') return // the disc is still opening
      want.toldFilm = true
      await player.toFilm()
      return
    }
    if (!now.durationSec) return
    // One at a time: a new track may start the stream again, and what comes next waits for that.
    const { audio, subtitle, positionSec } = want
    let next: RemoteCommand | null = null
    if (audio !== undefined) {
      want.audio = undefined
      if (audio !== now.audio && now.audioTracks?.some((x) => x.id === audio)) next = { type: 'audio', audio }
    } else if (subtitle !== undefined) {
      want.subtitle = undefined
      if (subtitle !== now.subtitle && (subtitle === 'off' || now.subtitleTracks?.some((x) => x.id === subtitle))) next = { type: 'subtitle', subtitle }
    } else {
      this.wanted = null
      if (positionSec !== undefined && Math.abs((now.positionSec ?? 0) - positionSec) > 3) next = { type: 'seek', positionSec }
    }
    try { if (next) await player.command(next) } catch { /* it plays, which is what was asked; a disc may forbid the rest here */ }
    if (this.wanted) this.changed()
  }
}
