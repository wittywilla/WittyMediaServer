// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// After a reload: a song left in the middle brings the music bar back, paused. One that was finished, or never begun,
// brings nothing back. Mounted once, inside the player host.
import { useEffect, useRef } from 'react'
import { useLocation } from 'react-router-dom'
import { getItem, getQueue } from '../api/client.generated'
import { usePlayerHost } from '../player/PlayerHost'
import { useSession } from '../session'
import { currentEntry, midway } from './model'
import { musicSpec } from './spec'

export function RestoreMusic() {
  const { http } = useSession()
  const host = usePlayerHost()
  const path = useLocation().pathname
  const now = useRef({ host, path })
  now.current = { host, path }
  useEffect(() => {
    let on = true
    getQueue(http).then(async (q) => {
      const e = currentEntry(q)
      if (!e || e.hasVideo) return
      const { progress } = await getItem(http, e.itemId)
      const { host, path } = now.current
      // A player that is already there, or about to be, is left alone.
      if (on && midway(progress?.positionMs, e.runtimeMs) && !host.playing && !/^\/(play|stream|listen)\//.test(path)) host.register(musicSpec(http))
    }).catch(() => {})
    return () => { on = false }
  }, [http])
  return null
}
