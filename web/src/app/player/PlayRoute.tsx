// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// /play/:item: a film, an episode, a video or music, full screen. A server page's play action comes here
// (`?from=start` to start over); the player stays with the host when someone goes elsewhere, as the bar in the corner.

import { lazy, Suspense, useEffect } from 'react'
import { useLocation, useParams } from 'react-router-dom'
import { useSession } from '../session'
import { Spinner } from '../ui/parts'
import { usePlayerHostActions } from './PlayerHost'

const MediaPlayer = lazy(() => import('./MediaPlayer'))

export default function PlayRoute() {
  const { item = '' } = useParams()
  const { pathname, search } = useLocation()
  const { http } = useSession()
  const host = usePlayerHostActions()
  const resume = new URLSearchParams(search).get('from') !== 'start'
  // Registered on every render: the host keeps the same player when it is the same title.
  useEffect(() => {
    if (!item) return
    host.register({
      kind: 'media', id: item, route: pathname, to: pathname + search,
      render: (view) => <Suspense fallback={view.docked ? null : <Spinner />}><MediaPlayer http={http} itemId={item} resume={resume} view={view} /></Suspense>,
    })
  })
  return null
}
