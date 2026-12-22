// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A station or an episode's stream as the player host holds it.
import { lazy, Suspense } from 'react'
import type { Http } from '../api/http'
import { streamPath, streamRoute } from '../player/media'
import type { PlayerSpec } from '../player/PlayerHost'
import { listened } from './model'

const StreamPlayer = lazy(() => import('./StreamPlayer'))

/** The player for a stream that is only sound, or null when the address is the video player's. */
export function listenSpec(http: Http, url: string, title?: string): PlayerSpec | null {
  const what = listened(url)
  if (!what) return null
  return {
    kind: 'listen', id: url, route: streamRoute(url), to: streamPath(url, title ? { title } : {}),
    render: (view) => <Suspense fallback={null}><StreamPlayer http={http} url={url} what={what} title={title} view={view} /></Suspense>,
  }
}
