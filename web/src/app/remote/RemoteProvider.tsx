// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Playing on other devices, for the whole signed-in app: this browser as a device others can play on (device.ts), the
// one "Play on" dialog, and what a player uses to be steered from elsewhere and to hand over what it plays.
import { createContext, lazy, Suspense, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { press } from '../../tv'
import { getRemoteControl } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { playPath } from '../player/media'
import { useSession } from '../session'
import { Device, type Player } from './device'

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
}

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

const ID = 'witty.remote.device', OFF = 'witty.remote.off'
const read = (s: () => Storage, key: string) => { try { return s().getItem(key) ?? '' } catch { return '' } }
const write = (s: () => Storage, key: string, value: string) => { try { if (value) s().setItem(key, value); else s().removeItem(key) } catch { /* kept for this visit only */ } }
const tab = () => sessionStorage, browser = () => localStorage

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
    // From one title to the next, the player's page is replaced: Back leaves the player, not the queue.
    open: (item, at) => go.current(playPath(item, at === undefined ? {} : { at }), { replace: window.location.pathname.startsWith('/play/') }),
    home: () => go.current('/'),
    press: (key) => press(key),
    keep: { get: () => read(tab, ID), set: (id) => write(tab, ID, id) },
    hidden: () => document.visibilityState === 'hidden',
    words: {
      nothing: t('Nothing is playing there.'), cant: t('This device can’t do that.'), end: t('That is the last one.'),
      start: t('That is the first one.'), late: t('It didn’t open in time.'),
    },
  }))
  const [target, setTargetNow] = useState(() => read(browser, OFF) !== '1')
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
    setTarget: (yes) => { write(browser, OFF, yes ? '' : '1'); setTargetNow(yes) },
  }), [device, info?.canControl, info?.limits.queueItems, target])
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
    if (!device || !kind || !item) return
    return device.register({
      kind, item,
      state: () => now.current?.state() ?? { status: 'idle' },
      command: (c) => now.current?.command(c),
      ...(film ? { toFilm: () => now.current?.toFilm?.() } : {}),
    })
  }, [device, kind, item, film])
  useEffect(() => { if (item) device?.changed() }, changes) // eslint-disable-line react-hooks/exhaustive-deps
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
