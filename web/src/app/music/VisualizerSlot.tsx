// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where the visualizer module draws, in the cover's place (its docs/EMBEDDING.md, "web app"). Everything it shows,
// its notice about moving lights and its flash guard included, is its own: this only mounts it and takes it away.
// The code that draws is the module's web part, pinned in web/visualizer.json and loaded only when the visualizer is
// opened.
// Its data files are those of the installed module's view `visualizer`, read at a signed address and never run as
// code. It stops by itself while the page is hidden or out of sight, and after the music was paused.
import type { Mounted, Saved } from '@wittywilla/wittyvisualizer'
import { useEffect, useRef, useState } from 'react'
import { t } from '../../i18n'
import { setPadTaker } from '../../ui/gamepad'
import { toast } from '../../ui/Toast'
import { getModuleSettings, getMyUi, saveModuleSettings, setMyUi, signViewAddress } from '../api/client.generated'
import type { Http } from '../api/http'
import { wholeAddress } from '../views/bridge'
import { loadViews } from '../views/catalog'
import type { Engine } from './useEngine'

// The module's web part, in a chunk of its own.
const load = () => import('@wittywilla/wittyvisualizer')

const MODULE = 'wittyvisualizer'
const VIEW = 'visualizer'

/** Whether there is a visualizer to offer: in this build, and the module on with its view. Asked once a song is up. */
export function useVisualizer(http: Http, wanted: boolean) {
  const [has, setHas] = useState(false)
  useEffect(() => {
    if (!wanted) return
    let gone = false
    loadViews(http).then(
      (list) => { if (!gone) setHas(list.modules.some((m) => m.module === MODULE && m.views.some((v) => v.name === VIEW))) },
      () => { if (!gone) setHas(false) },
    )
    return () => { gone = true }
  }, [http, wanted])
  return has
}

/** Turns it on with the full player for someone who chose that in the visualizer's own settings. */
export function useVisualizerWithPlayer(http: Http, open: boolean, turnOn: () => void) {
  const turn = useRef(turnOn)
  turn.current = turnOn
  useEffect(() => {
    if (!open) return
    let gone = false
    getMyUi(http).then((ui) => { if (!gone && (ui.document.visualizerPlayer as Partial<Saved['player']> | undefined)?.on) turn.current() }, () => {})
    return () => { gone = true }
  }, [http, open])
}

/** What of the visualizer's own stands before the light show: `front` is its notice about flashing lights, or its settings
 * and list of effects, and nothing of the player's may lie over those or take their presses; `card` is a message in the
 * picture's place (why it can't draw here), which the player's title makes room for; `waits` is nothing to see yet, as the
 * song is paused. */
export type VizShows = 'show' | 'front' | 'card' | 'waits'

export function VisualizerSlot({ http, engine, person, off, shows }: { http: Http; engine: Engine; person: string; off: () => void; shows: (what: VizShows) => void }) {
  const tell = useRef(shows)
  tell.current = shows
  const place = useRef<HTMLDivElement>(null)
  const shown = useRef<Mounted | null>(null)
  const look = useRef(() => {})
  const paused = useRef(engine.time.paused)
  paused.current = engine.time.paused
  useEffect(() => {
    let gone = false, wait = 0
    let last: Saved | null = null
    let watch: MutationObserver | null = null
    const keep = () => {
      window.clearTimeout(wait)
      const s = last
      if (!s) return
      last = null
      void saveModuleSettings(http, MODULE, { values: s.module }, { scope: 'person' }).catch(() => {})
      void getMyUi(http).then((ui) => setMyUi(http, { document: { ...ui.document, visualizerPlayer: s.player } })).catch(() => {})
    }
    void (async () => {
      const [v, kept, ui] = await Promise.all([load(), getModuleSettings(http, MODULE, { scope: 'person' }), getMyUi(http)])
      if (gone || !place.current) return
      const graph = engine.graph.current
      // The installed module's data, at one signed address: all of it is read while it mounts, and it needs no cookie.
      const signed = signViewAddress(http, MODULE, VIEW, { kind: 'files' }).then((a) => wholeAddress(a.url, window.location.href, false))
      const mounted = await v.mount(place.current, {
        files: async (path: string) => {
          const r = await fetch(new URL(path, await signed), { credentials: 'omit' })
          if (!r.ok) throw new Error(`${path}: ${r.status}`)
          return r.text()
        },
        media: () => engine.media.current,
        ...(graph ? { node: () => graph.output } : {}),
        mayRoute: !/iP(hone|ad|od)/.test(navigator.userAgent),
        settings: { ...kept.values, ...(ui.document.visualizerPlayer as object | undefined) },
        // A slider being dragged says every step: sent once it rests.
        save: (s: Saved) => { last = s; window.clearTimeout(wait); wait = window.setTimeout(keep, 800) },
        own: v.deviceStore(person),
        translate: (key: string, args?: Record<string, string | number>) => t(key, args),
        showKeys: !document.documentElement.classList.contains('tv-mode'),
        keys: () => !document.querySelector('[aria-modal="true"]:not(.mu-full)'),
        onClosed: off,
      })
      if (gone) { mounted.unmount(); return }
      shown.current = mounted
      // A controller's buttons are the visualizer's first; what it doesn't take goes on as the app's own.
      setPadTaker(mounted.pad)
      mounted.turnOn()
      // It draws its own controls and says nothing when they change, so they are watched.
      const inside = mounted.element.shadowRoot
      look.current = () => {
        const phase = mounted.phase()
        const sheet = !!inside?.querySelector('[role="dialog"]:not([hidden])')
        const front = phase === 'notice' || sheet
        tell.current(front ? 'front' : phase === 'noGuard' || phase === 'checking' ? 'card' : paused.current && inside?.querySelector('canvas')?.hidden ? 'waits' : 'show')
        // The button that was pressed to get here is hidden now: the keyboard goes on in what is in front.
        if (front && !mounted.element.matches(':focus-within') && !mounted.element.contains(document.activeElement)) inside?.querySelector<HTMLElement>('[role="dialog"]:not([hidden]) button, .over button')?.focus({ preventScroll: true })
      }
      if (inside) { watch = new MutationObserver(() => look.current()); watch.observe(inside, { subtree: true, childList: true, attributes: true, attributeFilter: ['hidden'] }) }
      look.current()
      mounted.setPlayback(paused.current ? 'paused' : 'playing')
    })().catch(() => { if (!gone) { toast(t('The visualizer couldn’t be loaded.'), { tone: 'danger' }); off() } })
    return () => { gone = true; watch?.disconnect(); keep(); setPadTaker(null); shown.current?.unmount(); shown.current = null }
  }, [http, person]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { shown.current?.setPlayback(engine.time.paused ? 'paused' : 'playing'); look.current() }, [engine.time.paused])
  return <div ref={place} className="mu-viz" />
}
