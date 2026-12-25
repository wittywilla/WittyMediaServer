// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Playing on other devices, for the whole signed-in app: this browser as a device others can play on (device.ts), the
// one "Play on" dialog, and what a player uses to be steered from elsewhere and to hand over what it plays.
import { createContext, lazy, Suspense, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { press } from '../../tv'
import { getItem, getRemoteControl, type RemoteCommand } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { playPath } from '../player/media'
import { useSession } from '../session'
import { playFor } from '../views/catalog'
import { Device, type Player } from './device'
import { screenWord, type PlayerKind } from './rules'

const PlayOn = lazy(() => import('./PlayOn'))
const Invites = lazy(() => import('../together/Invites'))

/** What is handed to another device: a title, with what plays it here when something does. */
export type Handed = {
  item: string
  title: string
  /** The remote's word for its kind: video, audio, photo or book. */
  kind: string
  /** Stops it here once it plays there. None: nothing plays it here. */
  stop?: () => void
  /** Where it is and which tracks it has, for a device that takes it over. */
  now?: () => { positionSec?: number; audio?: string; subtitle?: string }
  /** The queue it plays in here, when whoever hands it over knows it. */
  queue?: { queue: string[]; queueIndex: number }
}

// Asked for from anywhere in the app, also from code that doesn't sit under the provider.
const PLAY_ON = 'wms-play-on', PARTY = 'wms-watch-party'
/** Opens "Play on" for a title, or the list of the other devices. */
export const openPlayOn = (handed?: Handed) => { window.dispatchEvent(new CustomEvent(PLAY_ON, { detail: handed })) }
/** Opens the watch party page, with a title to start one on or add to the one you're in. Nothing sounds without a press there. */
export const openWatchParty = (item?: string, atSec?: number) => { window.dispatchEvent(new CustomEvent(PARTY, { detail: { item, atSec } })) }

type Remote = {
  device: Device | null
  /** Whether this profile may play on other devices here. */
  allowed: boolean
  /** The most titles a queue handed to a device may have. */
  queueItems: number
  open: (handed?: Handed) => void
  /** Whether other devices may play on this one: this browser's own choice. */
  target: boolean
  setTarget: (on: boolean) => void
}
const Context = createContext<Remote>({ device: null, allowed: false, queueItems: 200, open: () => {}, target: false, setTarget: () => {} })
export const useRemote = () => useContext(Context)

const ID = 'wms.remote.device', OFF = 'wms.remote.target'
const read = (s: () => Storage, key: string) => { try { return s().getItem(key) ?? '' } catch { return '' } }
const write = (s: () => Storage, key: string, value: string) => { try { if (value) s().setItem(key, value); else s().removeItem(key) } catch { /* kept for this visit only */ } }
const tab = () => sessionStorage, browser = () => localStorage

// What a remote types goes into the text box that has the focus, as if typed here. Never a password's: what signs a
// person in is typed by them.
const TYPED = 'input:not([type]), input[type=text], input[type=search], input[type=email], input[type=url], input[type=tel], input[type=number], textarea'
function typeInto(text: string): boolean {
  const box = document.activeElement
  if (!(box instanceof HTMLInputElement || box instanceof HTMLTextAreaElement) || !box.matches(TYPED) || box.readOnly || box.disabled) return false
  // The element's own setter, so that React hears the change.
  Object.getOwnPropertyDescriptor(Object.getPrototypeOf(box), 'value')!.set!.call(box, text)
  box.dispatchEvent(new Event('input', { bubbles: true }))
  return true
}

const deviceKind = () => {
  const root = document.documentElement
  return root.classList.contains('tv-mode') ? 'tv' : 'web'
}

export function RemoteProvider({ children }: { children: ReactNode }) {
  const { http, me } = useSession()
  const navigate = useNavigate()
  const go = useRef(navigate)
  go.current = navigate
  const [device] = useState(() => new Device({
    http, kind: deviceKind(),
    // Whatever opens this kind of title: the player, the reader, the photo viewer or a module's view. From one title to
    // the next the page is replaced: Back leaves the player, not the queue.
    open: (item, at) => {
      const replace = /^\/(play|read|photo|views)\//.test(window.location.pathname)
      void getItem(http, item).then((i) => playFor(http, item, at === undefined, i.kind)).then((to) => {
        if (to) void go.current(at !== undefined && to.startsWith('/play/') ? playPath(item, { at }) : to, { replace })
      }, () => { /* the remote is told it didn't open in time */ })
    },
    screen: () => screenWord(window.location.pathname),
    home: () => go.current('/'),
    press: (key) => press(key),
    type: typeInto,
    keep: { get: () => read(tab, ID), set: (id) => write(tab, ID, id) },
    hidden: () => document.visibilityState === 'hidden',
    words: {
      nothing: t('Nothing is playing there.'), cant: t('This device can’t do that.'), end: t('That is the last one.'),
      start: t('That is the first one.'), late: t('It didn’t open in time.'), noBox: t('No text box is selected there.'),
    },
  }))
  const [target, setTargetNow] = useState(() => read(browser, OFF) !== '0')
  const { value: info, reload } = useReload(() => getRemoteControl(http))
  useChanges(['server', 'me'], reload)
  const known = !!info
  const on = !!info?.enabled && target && !!me
  useEffect(() => {
    // Not known yet is not off: turning it off would forget which device this was before a reload.
    if (!known) return
    device.allow(on)
    if (!on) return
    const look = () => device.sync()
    document.addEventListener('visibilitychange', look)
    return () => { document.removeEventListener('visibilitychange', look); device.close() }
  }, [device, known, on])

  const [asked, setAsked] = useState<{ handed?: Handed } | null>(null)
  const remote = useMemo<Remote>(() => ({
    device, allowed: !!info?.canControl, queueItems: info?.limits.queueItems ?? 200, target,
    open: (handed) => {
      // A dialog can't show over a player that has the whole screen to itself.
      if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
      setAsked({ handed })
    },
    setTarget: (yes) => { write(browser, OFF, yes ? '' : '0'); setTargetNow(yes) },
  }), [device, info?.canControl, info?.limits.queueItems, target])
  const opens = useRef(remote.open)
  opens.current = remote.open
  useEffect(() => {
    const playOn = (e: Event) => opens.current((e as CustomEvent<Handed | undefined>).detail ?? undefined)
    const party = (e: Event) => {
      const { item, atSec } = (e as CustomEvent<{ item?: string; atSec?: number }>).detail ?? {}
      if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
      const query = new URLSearchParams({ ...(item ? { item } : {}), ...(item && atSec && atSec > 0 ? { at: String(Math.floor(atSec)) } : {}) }).toString()
      void go.current('/party' + (query ? '?' + query : ''))
    }
    window.addEventListener(PLAY_ON, playOn)
    window.addEventListener(PARTY, party)
    return () => { window.removeEventListener(PLAY_ON, playOn); window.removeEventListener(PARTY, party) }
  }, [])

  return (
    <Context.Provider value={remote}>
      {children}
      {me && <Suspense fallback={null}><Invites /></Suspense>}
      {asked && <Suspense fallback={null}><PlayOn handed={asked.handed} onClose={() => setAsked(null)} /></Suspense>}
    </Context.Provider>
  )
}

const HEARD = ['play', 'pause', 'playing', 'waiting', 'seeked', 'ratechange', 'volumechange', 'durationchange', 'ended']

/**
 * Makes a player what a remote steers for as long as it is mounted. `changes` are what a remote shows besides the
 * element's own events: when one is another, the new state is said. None (null) while there is nothing to steer.
 */
export function useSteered(player: Player | null, media: () => HTMLMediaElement | null, changes: readonly unknown[]) {
  const { device } = useRemote()
  const now = useRef(player)
  now.current = player
  const kind = player?.kind, item = player?.item, film = !!player?.toFilm
  useEffect(() => {
    if (!device || !kind || item === undefined) return
    return device.register({
      kind, item,
      state: () => now.current?.state() ?? { status: 'idle' },
      command: (c) => now.current?.command(c),
      ...(now.current?.takes ? { takes: (c: RemoteCommand) => !!now.current?.takes?.(c) } : {}),
      ...(film ? { toFilm: () => now.current?.toFilm?.() } : {}),
    })
  }, [device, kind, item, film, !!player?.takes])
  useEffect(() => { if (item !== undefined) device?.changed() }, changes) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    const m = media()
    if (!m || !device || !item) return
    const heard = () => device.changed()
    const ended = () => device.ended(item)
    HEARD.forEach((e) => m.addEventListener(e, heard))
    // Only a video or music ends its title with its element: a disc has many clips in one.
    if (kind !== 'disc') m.addEventListener('ended', ended)
    return () => { HEARD.forEach((e) => m.removeEventListener(e, heard)); m.removeEventListener('ended', ended) }
  }, [device, item, kind]) // eslint-disable-line react-hooks/exhaustive-deps
}

/** What a page that isn't a media player can be told to do: a book, a picture, a game. */
export type PageDoes = {
  stop: () => void
  next?: () => void
  previous?: () => void
  /** A slideshow: whether it runs, and how to start and hold it. */
  playing?: boolean
  setPlaying?: (on: boolean) => void
  /** A view that says what it takes: these commands and stop, and no others. */
  only?: { takes: (c: RemoteCommand) => boolean; run: (c: RemoteCommand) => void }
}

/** Makes an open book, picture or view what a remote steers, for as long as it is mounted. None (null) until it is there;
 * empty for a view opened for no title. */
export function usePageTarget(kind: PlayerKind, item: string | null, does: PageDoes) {
  const run = (c: RemoteCommand) => {
    if (does.only && c.type !== 'stop') { does.only.run(c); return }
    const what = c.type === 'stop' ? does.stop : c.type === 'next' ? does.next : c.type === 'previous' ? does.previous
      : does.setPlaying && (c.type === 'pause' || c.type === 'resume') ? () => does.setPlaying!(c.type === 'resume') : undefined
    if (!what) throw new Error(t('This device can’t do that.'))
    what()
  }
  const only = does.only
  useSteered(item !== null ? {
    kind, item,
    state: () => ({ status: does.setPlaying && !does.playing ? 'paused' : 'playing' }),
    command: run,
    ...(only ? { takes: (c: RemoteCommand) => c.type === 'stop' || only.takes(c) } : {}),
  } : null, () => null, [does.playing])
}
