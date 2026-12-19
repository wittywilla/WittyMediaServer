// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// /play/:item: a film, an episode, a video or music, full screen. A server page's play action comes here (`?from=start`
// to start over, `?at=` seconds to start at a time); the player stays with the host when someone goes elsewhere, as
// the bar in the corner. `?mini=1` starts it there at once: the player is held, and the app goes back to the page it
// came from.

import { useEffect, useRef } from 'react'
import { useLocation, useParams } from 'react-router-dom'
import { useSession } from '../session'
import { playFromSearch } from './media'
import { mediaSpec } from './mediaSpec'
import { usePlayerHost } from './PlayerHost'

export default function PlayRoute() {
  const { item = '' } = useParams()
  const { search } = useLocation()
  const { http } = useSession()
  const host = usePlayerHost()
  const { atMs, mini } = playFromSearch(search)
  // Registered on every render: the host keeps the same player when it is the same title.
  useEffect(() => {
    if (!item) return
    host.register(mediaSpec(http, item, atMs))
  })
  // In the corner from the start: once the host holds it, back to where the person was, with it playing.
  const docked = useRef(false)
  useEffect(() => {
    if (!mini || docked.current || host.playing?.id !== item || host.playing.docked) return
    docked.current = true
    host.dock()
  }, [mini, item, host])
  return null
}
