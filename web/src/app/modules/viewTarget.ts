// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Makes an open view what a remote and the media keys steer. A view says what it takes with witty.controls, and that
// is all it is asked. While it has said nothing, a view extends.players names for games or live TV, and a reader view,
// are steered as their kind is, by the title they were opened for.

import { useEffect, useState, type MutableRefObject } from 'react'
import { t } from '../../i18n'
import { toast } from '../../ui/Toast'
import type { ModuleViews } from '../api/client.generated'
import { usePageTarget } from '../remote/RemoteProvider'
import { controlOfKey, type ControlParams } from '../views/bridge'
import { handedBack, type ViewControl } from '../views/ViewFrame'
import { actionOfCommand, type Action } from './controls'

/** `leave` closes the view. `said` is what it takes; null while it has said nothing since it loaded. */
export function useViewTarget(
  module: ModuleViews | undefined, view: string, params: Record<string, unknown> | undefined,
  control: MutableRefObject<ViewControl | null>, leave: () => void, said: readonly Action[] | null,
) {
  const kinds = module?.players.find((p) => p.view === view)?.mediaKinds ?? []
  const game = kinds.includes('game')
  // A reader view turns its pages for a remote, as the built-in readers do.
  const book = !!module?.readers.some((r) => r.view === view)
  const opened = typeof params?.item === 'string' ? params.item : ''
  const byKind = !!opened && (game || book || kinds.includes('livetv'))
  const on = said ? said.length > 0 : byKind
  const [playing, setPlaying] = useState(true)
  const ask = (c: ControlParams) => void (control.current?.control(c) ?? Promise.resolve(false)).then((did) => {
    if (did === true && (c.action === 'play' || c.action === 'pause')) setPlaying(c.action === 'play')
    if (did === 'refused') toast(t('This view can’t do that yet.'), { tone: 'warn' })
  })
  // Closed once the view has stopped; one that can't yet, or doesn't answer, stays open and says so here.
  const stop = () => {
    const asked = control.current
    if (!asked) { leave(); return }
    void asked.stop().then((answer) => {
      if (control.current !== asked) return
      if (answer === 'close') leave()
      else if (answer === 'refused') toast(t('This view can’t stop yet.'), { tone: 'warn' })
      else toast(t('This view isn’t answering.'), { tone: 'warn', action: { label: t('Close anyway'), run: () => { if (control.current === asked) leave() } } })
    })
  }
  usePageTarget(said ? (game ? 'game' : 'tv') : game ? 'game' : book ? 'book' : 'tv', on ? opened : null, said ? {
    stop, playing, setPlaying: () => {},
    only: {
      takes: (c) => { const a = actionOfCommand(c); return !!a && said.includes(a.action) },
      run: (c) => { const a = actionOfCommand(c); if (a) ask(a) },
    },
  } : {
    stop,
    // A game has the keys and the controller to itself: a remote only stops it.
    ...(game ? {} : { next: () => ask({ action: 'next' }), previous: () => ask({ action: 'previous' }) }),
    ...(game || book ? {} : { playing, setPlaying: (to: boolean) => ask({ action: to ? 'play' : 'pause' }) }),
  })
}

/**
 * The player's keys (a remote's or keyboard's play, pause, stop and the rest) go to an open view first, those it takes.
 * When it says it didn't handle one, or says nothing within a second, the key goes on to the app as if it had never
 * been held back. `on` says whether this view has the keys now.
 */
export function useViewKeys(control: MutableRefObject<ViewControl | null>, on: () => boolean) {
  const [live] = useState(() => ({ on }))
  live.on = on
  useEffect(() => {
    // Whether the view is playing, as far as its answers say: it was opened to play.
    let playing = true
    const ours = new WeakSet<Event>()
    const keys = (e: KeyboardEvent) => {
      if (ours.has(e) || handedBack.has(e) || e.defaultPrevented || !live.on()) return
      const asked = controlOfKey(e.key, playing)
      if (!asked || !control.current?.takes(asked.action)) return
      e.preventDefault()
      e.stopPropagation()
      const target: EventTarget = (e.target as Node | null)?.isConnected ? e.target as EventTarget : document
      void control.current.control(asked).then((handled) => {
        if (handled === 'refused') { toast(t('This view can’t do that yet.'), { tone: 'warn' }); return }
        if (handled === 'silent') { toast(t('This view isn’t answering.'), { tone: 'warn' }); return }
        if (handled) {
          if (asked.action === 'play') playing = true
          else if (asked.action === 'pause' || asked.action === 'stop') playing = false
          return
        }
        // Not the view's: the same key again, for the app's own handlers, which this listener lets by.
        const again = new KeyboardEvent('keydown', {
          key: e.key, code: e.code, location: e.location, repeat: e.repeat, bubbles: true, cancelable: true, composed: true,
          altKey: e.altKey, ctrlKey: e.ctrlKey, metaKey: e.metaKey, shiftKey: e.shiftKey,
        })
        ours.add(again)
        target.dispatchEvent(again)
      })
    }
    document.addEventListener('keydown', keys, true)
    return () => document.removeEventListener('keydown', keys, true)
  }, [control, live])
}
