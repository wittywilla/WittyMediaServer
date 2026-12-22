// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Makes a module's game or live TV view what a remote steers, while it is open. The view says which it is with its
// entry in extends.players (media kind game or livetv), and it is steered by the title it was opened for.

import { useState, type MutableRefObject } from 'react'
import type { ModuleViews } from '../api/client.generated'
import { t } from '../../i18n'
import { toast } from '../../ui/Toast'
import { usePageTarget } from '../remote/RemoteProvider'
import type { ControlParams } from '../views/bridge'
import type { ViewControl } from '../views/ViewFrame'

/** `leave` closes the view's page. Any other view, or one opened for no title, is not steered. */
export function useViewTarget(
  module: ModuleViews | undefined, view: string, params: Record<string, unknown> | undefined,
  control: MutableRefObject<ViewControl | null>, leave: () => void,
) {
  const kinds = module?.players.find((p) => p.view === view)?.mediaKinds ?? []
  const game = kinds.includes('game')
  // A reader view turns its pages for a remote, as the built-in readers do.
  const book = !!module?.readers.some((r) => r.view === view)
  const item = (game || book || kinds.includes('livetv')) && typeof params?.item === 'string' && params.item ? params.item : null
  const [playing, setPlaying] = useState(true)
  const ask = (action: ControlParams['action']) => control.current?.control({ action }) ?? Promise.resolve(false)
  usePageTarget(game ? 'game' : book ? 'book' : 'tv', item, {
    // Closed once the view has stopped; one that can't yet stays open, and says so here.
    stop: () => {
      const view = control.current
      if (!view) { leave(); return }
      void view.stop().then((stopped) => {
        if (control.current !== view) return
        if (stopped) leave()
        else toast(t('This view can’t stop yet.'), { tone: 'warn' })
      })
    },
    // A game has the keys and the controller to itself: a remote only stops it.
    ...(game ? {} : { next: () => void ask('next'), previous: () => void ask('previous') }),
    ...(game || book ? {} : {
      playing,
      setPlaying: (on: boolean) => void ask(on ? 'play' : 'pause').then((did) => { if (did === true) setPlaying(on) }),
    }),
  })
}
