// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where the visualizer module draws, in the cover's place (its docs/EMBEDDING.md, "web app"). Everything it shows,
// its notice about moving lights and its flash guard included, is its own: this only mounts it and takes it away.
// Its data files are those of the module's view `visualizer` (root dist/), read at a signed address; no code of the
// module's package runs in the app.
import { useEffect, useRef, useState } from 'react'
import { t } from '../../i18n'
import { toast } from '../../ui/Toast'
import { getModuleSettings, getMyUi, saveModuleSettings, setMyUi, signViewAddress } from '../api/client.generated'
import type { Http } from '../api/http'
import { loadViews } from '../views/catalog'
import type { Engine } from './useEngine'

type Saved = { module: Record<string, unknown>; player: { notice: boolean; on: boolean; favourites: string[] } }
type Mounted = { setPlayback: (s: 'playing' | 'paused' | 'stopped') => void; turnOn: () => void; unmount: () => void }
type Package = {
  mount: (place: HTMLElement, options: Record<string, unknown>) => Promise<Mounted>
  deviceStore: (person: string) => unknown
}

// The module's web part, when this build of the app has it. A glob, so that a build without it is still a build.
const found = import.meta.glob<Package>('/node_modules/@wittywilla/wittyvisualizer/dist/index.js')
const load = Object.values(found)[0]

const MODULE = 'wittyvisualizer'
const VIEW = 'visualizer'

/** Whether there is a visualizer to offer: in this build, and the module on with its view. Asked once a song is up. */
export function useVisualizer(http: Http, wanted: boolean) {
  const [has, setHas] = useState(false)
  useEffect(() => {
    if (!load || !wanted) return
    let gone = false
    loadViews(http).then(
      (list) => { if (!gone) setHas(list.modules.some((m) => m.module === MODULE && m.views.some((v) => v.name === VIEW))) },
      () => { if (!gone) setHas(false) },
    )
    return () => { gone = true }
  }, [http, wanted])
  return has
}

export function VisualizerSlot({ http, engine, person, off }: { http: Http; engine: Engine; person: string; off: () => void }) {
  const place = useRef<HTMLDivElement>(null)
  const shown = useRef<Mounted | null>(null)
  const [hidden, setHidden] = useState(document.hidden)
  const paused = useRef(engine.time.paused)
  paused.current = engine.time.paused
  useEffect(() => {
    const see = () => setHidden(document.hidden)
    document.addEventListener('visibilitychange', see)
    return () => document.removeEventListener('visibilitychange', see)
  }, [])
  useEffect(() => {
    if (hidden || !load) return
    let gone = false, wait = 0
    let last: Saved | null = null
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
      // All of them are read while it mounts, and it mounts again each time the page is seen: one address is enough.
      const signed = signViewAddress(http, MODULE, VIEW, { kind: 'files' })
      const mounted = await v.mount(place.current, {
        files: async (path: string) => {
          const r = await fetch((await signed).url + path)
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
      mounted.turnOn()
      mounted.setPlayback(paused.current ? 'paused' : 'playing')
    })().catch(() => { if (!gone) { toast(t('The visualizer couldn’t be loaded.'), { tone: 'danger' }); off() } })
    return () => { gone = true; keep(); shown.current?.unmount(); shown.current = null }
  }, [hidden, http, person]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => shown.current?.setPlayback(engine.time.paused ? 'paused' : 'playing'), [engine.time.paused])
  return <div ref={place} className="mu-viz" />
}
