// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's media player as the player host holds it: what PlayRoute registers on the player's own page, and what a
// module's view registers to play in the corner (play with mini) while the person stays on the view.

import { lazy, Suspense } from 'react'
import type { Http } from '../api/http'
import { Spinner } from '../ui/parts'
import { playPath, playRoute } from './media'
import type { PlayerSpec } from './PlayerHost'

const MediaPlayer = lazy(() => import('./MediaPlayer'))

/**
 * The player of one item. `atMs` is where to start: undefined for where the person got to, 0 for the start. `to` is
 * where Expand goes: the player's own page, starting as this one did.
 */
export function mediaSpec(http: Http, item: string, atMs: number | undefined, to?: string): PlayerSpec {
  return {
    kind: 'media', id: item, route: playRoute(item),
    to: to ?? playPath(item, atMs === undefined ? {} : { at: atMs / 1000 }),
    render: (view) => <Suspense fallback={view.docked ? null : <Spinner />}><MediaPlayer http={http} itemId={item} atMs={atMs} view={view} /></Suspense>,
  }
}
