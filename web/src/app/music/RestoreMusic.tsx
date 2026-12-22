// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// After a reload: a queue with a song in it brings the music bar back, paused. Mounted once, inside the player host.
import { useEffect, useRef } from 'react'
import { useLocation } from 'react-router-dom'
import { getQueue } from '../api/client.generated'
import { usePlayerHost } from '../player/PlayerHost'
import { useSession } from '../session'
import { currentEntry } from './model'
import { musicSpec } from './spec'

export function RestoreMusic() {
  const { http } = useSession()
  const host = usePlayerHost()
  const path = useLocation().pathname
  const now = useRef({ host, path })
  now.current = { host, path }
  useEffect(() => {
    let on = true
    getQueue(http).then((q) => {
      const e = currentEntry(q)
      const { host, path } = now.current
      // A player that is already there, or about to be, is left alone.
      if (on && e && !e.hasVideo && !host.playing && !/^\/(play|stream|listen)\//.test(path)) host.register(musicSpec(http))
    }, () => {})
    return () => { on = false }
  }, [http])
  return null
}
