// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// This sign-in's play queue, as the server keeps it. A change made from an old version is made again once, from the
// queue as it is now.
import { useCallback, useMemo, useRef, useState } from 'react'
import { getQueue, type Queue } from '../api/client.generated'
import { Failed, type Http } from '../api/http'

export type QueueStore = {
  queue: Queue | null
  failed: unknown
  /** The newest queue known, for what runs outside a draw. */
  now: () => Queue | null
  take: (q: Queue) => Queue
  reload: () => Promise<Queue>
  /** Runs a change with the queue it is based on. */
  change: <T>(run: (version: number, q: Queue) => Promise<T>) => Promise<T>
}

export function useQueue(http: Http): QueueStore {
  const [queue, setQueue] = useState<Queue | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const kept = useRef<Queue | null>(null)
  const take = useCallback((q: Queue) => {
    // An answer that was overtaken by a later one says nothing new.
    if (kept.current && q.version < kept.current.version) return kept.current
    kept.current = q
    setQueue(q)
    setFailed(null)
    return q
  }, [])
  const reload = useCallback(async () => {
    try { return take(await getQueue(http)) } catch (e) { setFailed(e); throw e }
  }, [http, take])
  const change = useCallback(async <T,>(run: (version: number, q: Queue) => Promise<T>): Promise<T> => {
    const base = kept.current ?? await reload()
    try {
      return await run(base.version, base)
    } catch (e) {
      if (!(e instanceof Failed) || e.status !== 412) throw e
      // The server's queue moved on: its version is taken whatever ours said, and the change is made once more.
      kept.current = null
      const fresh = await reload()
      return run(fresh.version, fresh)
    }
  }, [reload])
  const now = useCallback(() => kept.current, [])
  return useMemo(() => ({ queue, failed, now, take, reload, change }), [queue, failed, now, take, reload, change])
}
