// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's media player as the player host holds it: what PlayRoute registers on the player's own page, and what a
// module's view registers to play in the corner (play with mini) while the person stays on the view.

import { Suspense } from 'react'
import type { Http } from '../api/http'
import { Spinner } from '../ui/parts'
import { playPath, playRoute, streamPath, streamRoute } from './media'
import type { PlayerSpec } from './PlayerHost'
import { MediaPlayer } from './ready'

/**
 * The player of one item. `atMs` is where to start: undefined for where the person got to, 0 for the start. `to` is
 * where Expand goes: the player's own page, starting as this one did. `version` is the copy asked for, of a title
 * with several.
 */
export function mediaSpec(http: Http, item: string, atMs: number | undefined, to?: string, version?: string): PlayerSpec {
  return {
    kind: 'media', id: item, route: playRoute(item),
    to: to ?? playPath(item, { ...(atMs === undefined ? {} : { at: atMs / 1000 }), ...(version ? { version } : {}) }),
    render: (view) => <Suspense fallback={view.docked ? null : <Spinner />}><MediaPlayer http={http} source={{ item, atMs, ...(version ? { version } : {}) }} view={view} /></Suspense>,
  }
}

/** The player of a stream this server gives by address (serverStream): its own page, its title, muted when asked. */
export function streamSpec(http: Http, url: string, o: { title?: string; muted?: boolean } = {}): PlayerSpec {
  return {
    kind: 'media', id: url, route: streamRoute(url), to: streamPath(url, o),
    render: (view) => <Suspense fallback={view.docked ? null : <Spinner />}><MediaPlayer http={http} source={{ stream: url, ...o }} view={view} /></Suspense>,
  }
}
