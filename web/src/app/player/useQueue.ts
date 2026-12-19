// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The play queue of this sign-in session, as the server keeps it: read when the player opens and again when the server
// says it changed (on another screen of this session). A change is sent against the version shown; when another
// screen changed it first (412), the queue is read again and nothing is done twice.

import { useCallback, useEffect, useRef, useState } from 'react'
import { getQueue, type Queue } from '../api/client.generated'
import { Failed, type Http } from '../api/http'
import { useChanges } from '../events'

export function useQueue(http: Http) {
  const [queue, setQueue] = useState<Queue | null>(null)
  const latest = useRef<Queue | null>(null)
  // A queue older than the one shown is never put back.
  const take = useCallback((q: Queue) => {
    if (latest.current && q.version < latest.current.version) return
    latest.current = q
    setQueue(q)
  }, [])
  const load = useCallback(() => getQueue(http).then(take, () => {}), [http, take])
  useEffect(() => { void load() }, [load])
  useChanges(['queue'], () => { void load() })
  const change = useCallback(async (send: (version: number) => Promise<Queue>) => {
    const q = latest.current
    if (!q) return
    try { take(await send(q.version)) } catch (e) {
      if (e instanceof Failed && e.status === 412) await load()
      else throw e
    }
  }, [take, load])
  return { queue, take, change, latest }
}
