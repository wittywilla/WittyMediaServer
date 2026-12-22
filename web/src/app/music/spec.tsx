// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The music player as the player host holds it: one for the whole queue, so going on to the next title never
// draws it anew.
import { lazy, Suspense } from 'react'
import type { Http } from '../api/http'
import type { PlayerSpec } from '../player/PlayerHost'

const MusicPlayer = lazy(() => import('./MusicPlayer'))

/** The Now playing page: the player's own address. */
export const NOW_PLAYING = '/play/now'

export function musicSpec(http: Http): PlayerSpec {
  return {
    kind: 'music', id: 'queue', route: NOW_PLAYING, to: NOW_PLAYING,
    render: (view) => <Suspense fallback={null}><MusicPlayer http={http} view={view} /></Suspense>,
  }
}
